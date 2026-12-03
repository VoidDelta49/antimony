//! Work that runs off the UI thread: the download queue, installing/updating yt-dlp, and
//! looking up link titles. Workers send messages back and ask egui to repaint, so the
//! window stays responsive.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use antimony::config::Settings;
use antimony::error::Result;
use antimony::ytdlp::{self, Event, Info};
use eframe::egui::ColorImage;

pub enum Msg {
    /// The queue started downloading this item.
    Started(u64),
    /// yt-dlp reported something about this item.
    Item(u64, Event),
    /// This item is over.
    ItemFinished(u64, Result<()>),
    Bytes(u64, Option<u64>),
    /// The task is over. On success, carries a message to show (may be empty).
    Finished(Result<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Download,
    Install,
    Update,
}

pub struct Task {
    pub kind: Kind,
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Task {
    pub fn spawn<F>(kind: Kind, ctx: &eframe::egui::Context, work: F) -> Self
    where
        F: FnOnce(&dyn Fn(Msg), &AtomicBool) -> Result<String> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let ctx = ctx.clone();
        let handle = thread::spawn(move || {
            let send = |m: Msg| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            let result = work(&send, &flag);
            send(Msg::Finished(result));
        });
        Self {
            kind,
            rx,
            cancel,
            handle: Some(handle),
        }
    }

    pub fn poll(&self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

impl Drop for Task {
    /// Closing the window mid-download stops yt-dlp instead of leaving it running.
    fn drop(&mut self) {
        self.cancel();
        if self.kind == Kind::Download {
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }
}

// --- The download queue -----------------------------------------------------------

/// Shared between the window and a running download: links pasted mid-download join the
/// queue, and removing one takes it out (or stops it, if it's the one downloading).
#[derive(Default)]
pub struct Queue {
    pending: Mutex<VecDeque<(u64, String)>>,
    /// Set with `Task::cancel` to stop only the current item, not the whole queue.
    skip_current: AtomicBool,
}

impl Queue {
    pub fn push(&self, id: u64, url: String) {
        self.pending.lock().unwrap().push_back((id, url));
    }

    pub fn remove(&self, id: u64) {
        self.pending.lock().unwrap().retain(|(i, _)| *i != id);
    }

    /// Stop the item that's downloading and go on with the next one.
    pub fn skip_current(&self, task: &Task) {
        self.skip_current.store(true, Ordering::Relaxed);
        task.cancel();
    }
}

/// Download every queued link, one after another, with the same settings.
pub fn download_queue(
    ctx: &eframe::egui::Context,
    queue: Arc<Queue>,
    bin: PathBuf,
    s: Settings,
    extra: Vec<String>,
) -> Task {
    Task::spawn(Kind::Download, ctx, move |send, cancel| {
        loop {
            let next = queue.pending.lock().unwrap().pop_front();
            let Some((id, url)) = next else { break };
            send(Msg::Started(id));
            let result = ytdlp::run_events(&bin, &s, &[url], &extra, Some(cancel), |e| {
                send(Msg::Item(id, e))
            });
            send(Msg::ItemFinished(id, result));
            if cancel.load(Ordering::Relaxed) {
                if queue.skip_current.swap(false, Ordering::Relaxed) {
                    cancel.store(false, Ordering::Relaxed);
                } else {
                    break; // "Stop" or the window closing
                }
            }
        }
        Ok(String::new())
    })
}

// --- Looking up titles ------------------------------------------------------------

struct Job {
    id: u64,
    url: String,
    bin: PathBuf,
    settings: Settings,
}

pub enum Found {
    Info(u64, Result<Info>),
    Thumbnail(u64, ColorImage),
}

/// Thumbnails are decoded to at most this size (pixels): sharp at 2× scaling in the
/// 96×54 point slot each row has, and small in memory.
const THUMB_SIZE: (u32, u32) = (192, 108);

fn thumbnail(url: &str) -> Option<ColorImage> {
    let bytes = ytdlp::fetch_thumbnail(url).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    // Shrink big images; leave small ones alone (`thumbnail` would scale them up).
    let (w, h) = THUMB_SIZE;
    let img = if img.width() > w || img.height() > h {
        img.thumbnail(w, h)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// A few threads that ask yt-dlp what each pasted link is, then fetch its thumbnail.
/// Pasting 50 links runs 3 lookups at a time, not 50 yt-dlp processes at once.
pub struct Lookups {
    jobs: Sender<Job>,
    results: Receiver<Found>,
}

impl Lookups {
    const WORKERS: usize = 3;

    pub fn new(ctx: &eframe::egui::Context) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (result_tx, results) = mpsc::channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        for _ in 0..Self::WORKERS {
            let (job_rx, result_tx, ctx) = (job_rx.clone(), result_tx.clone(), ctx.clone());
            thread::spawn(move || loop {
                // Ends when the window is gone (the sender is dropped).
                let Ok(job) = job_rx.lock().unwrap().recv() else {
                    break;
                };
                let info = ytdlp::lookup(&job.bin, &job.settings, &job.url);
                // A proxy in extra_args means the user doesn't want direct connections;
                // thumbnails are fetched directly, so skip them then.
                let proxied = job
                    .settings
                    .extra_args
                    .iter()
                    .any(|a| a.starts_with("--proxy"));
                let thumb = info
                    .as_ref()
                    .ok()
                    .and_then(|i| i.thumbnail.clone())
                    .filter(|_| !proxied);
                if result_tx.send(Found::Info(job.id, info)).is_err() {
                    break;
                }
                ctx.request_repaint();
                // Titles first, pictures after: the row is useful before the image lands.
                if let Some(image) = thumb.as_deref().and_then(thumbnail) {
                    if result_tx.send(Found::Thumbnail(job.id, image)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { jobs, results }
    }

    pub fn request(&self, id: u64, url: String, bin: PathBuf, settings: Settings) {
        let _ = self.jobs.send(Job {
            id,
            url,
            bin,
            settings,
        });
    }

    pub fn poll(&self) -> Vec<Found> {
        self.results.try_iter().collect()
    }
}
