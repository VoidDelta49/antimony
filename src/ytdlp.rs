//! Everything that touches the yt-dlp executable: finding/installing it, turning Settings
//! into arguments (`settings_args` is pure — test it without network), and running it with
//! a progress display.

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use console::style;
use dialoguer::{theme::ColorfulTheme, Confirm};
use indicatif::{ProgressBar, ProgressStyle};

use crate::config::{expand, AudioFormat, Mode, Settings, VideoFormat};
use crate::error::{Error, Kind, Result};

// Line prefixes we ask yt-dlp to print so we can parse its output reliably.
const PROGRESS: &str = "antimony-progress:";
const POSTPROCESS: &str = "antimony-pp:";
const DONE: &str = "antimony-done:";
const SEP: char = '\u{1f}'; // ASCII unit separator — can't appear in titles or paths

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Pretty,
    Quiet,
    Verbose,
    Json,
}

// --- Finding / installing -------------------------------------------------------

pub fn managed_path() -> PathBuf {
    let exe = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("antimony")
        .join("bin")
        .join(exe)
}

pub fn which(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ""] } else { &[""] };
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .flat_map(|dir| exts.iter().map(move |ext| dir.join(format!("{name}{ext}"))))
        .find(|p| p.is_file())
}

/// Explicit `ytdlp_path` > antimony's managed copy > yt-dlp on PATH.
pub fn locate(s: &Settings) -> Option<PathBuf> {
    if !s.ytdlp_path.is_empty() {
        return Some(expand(&s.ytdlp_path));
    }
    let managed = managed_path();
    if managed.is_file() {
        return Some(managed);
    }
    which("yt-dlp")
}

/// Find yt-dlp, offering to download it when missing (only if we can ask the user).
pub fn ensure(s: &Settings) -> Result<PathBuf> {
    if let Some(p) = locate(s) {
        if p.is_file() {
            return Ok(p);
        }
        return Err(Error::new(
            Kind::MissingTool,
            format!("yt-dlp not found at {}", p.display()),
            Some("Fix `ytdlp_path` in your config, or clear it to use antimony's own copy."),
        ));
    }
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    if interactive
        && Confirm::with_theme(&ColorfulTheme::default())
            .with_prompt("antimony needs yt-dlp to download. Download it now? (~35 MB, one time)")
            .default(true)
            .interact()?
    {
        return install();
    }
    Err(Error::new(
        Kind::MissingTool,
        "yt-dlp is not installed.",
        Some("Run `antimony --update` to download it, or install yt-dlp yourself."),
    ))
}

fn release_asset() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("macos", _) => Some("yt-dlp_macos"),
        ("windows", "x86_64") => Some("yt-dlp.exe"),
        ("windows", "x86") => Some("yt-dlp_x86.exe"),
        ("windows", "aarch64") => Some("yt-dlp_arm64.exe"),
        _ => None,
    }
}

/// Download yt-dlp's official standalone build (it bundles its own Python) into antimony's
/// data folder, with a terminal progress bar.
pub fn install() -> Result<PathBuf> {
    let pb = ProgressBar::new(0);
    pb.set_style(
        ProgressStyle::with_template("{msg} [{bar:30.magenta/dim}] {bytes}/{total_bytes}")
            .expect("valid template")
            .progress_chars("━━─"),
    );
    pb.set_message("Downloading yt-dlp");
    let dest = install_with(|done, total| {
        if let Some(t) = total {
            pb.set_length(t);
        }
        pb.set_position(done);
    });
    pb.finish_and_clear();
    let dest = dest?;
    eprintln!(
        "{} yt-dlp installed to {}",
        style("✓").green(),
        dest.display()
    );
    Ok(dest)
}

/// Counts bytes as they're read, for download progress.
struct Counting<R, F> {
    inner: R,
    done: u64,
    total: Option<u64>,
    on_progress: F,
}

impl<R: Read, F: FnMut(u64, Option<u64>)> Read for Counting<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done += n as u64;
        (self.on_progress)(self.done, self.total);
        Ok(n)
    }
}

/// Like [`install`], but reports progress as `(bytes so far, total if known)` and prints
/// nothing. For front ends that aren't a terminal.
pub fn install_with(on_progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf> {
    let asset = release_asset().ok_or_else(|| {
        Error::new(
            Kind::MissingTool,
            "There's no ready-made yt-dlp download for this system.",
            Some("Install yt-dlp yourself and make sure it's on your PATH."),
        )
    })?;
    let url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
    let net_err = |e: &dyn std::fmt::Display| {
        Error::new(
            Kind::Download,
            format!("Couldn't download yt-dlp: {e}"),
            Some("Check your internet connection, or install yt-dlp yourself."),
        )
    };
    let resp = ureq::get(&url).call().map_err(|e| net_err(&e))?;
    let total = resp.header("Content-Length").and_then(|v| v.parse().ok());

    let dest = managed_path();
    fs::create_dir_all(dest.parent().expect("managed path has a parent"))?;
    let tmp = dest.with_extension("part");
    let mut file = fs::File::create(&tmp)?;
    let mut reader = Counting {
        inner: resp.into_reader(),
        done: 0,
        total,
        on_progress,
    };
    io::copy(&mut reader, &mut file).map_err(|e| net_err(&e))?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&tmp, &dest)?;
    Ok(dest)
}

/// Install yt-dlp if missing, otherwise ask it to update itself.
pub fn update(s: &Settings) -> Result<()> {
    let Some(bin) = locate(s).filter(|p| p.is_file()) else {
        install()?;
        return Ok(());
    };
    eprintln!("Updating {}", bin.display());
    let status = Command::new(&bin).arg("-U").status()?;
    if !status.success() {
        return Err(Error::new(
            Kind::Generic,
            "yt-dlp couldn't update itself (see above).",
            Some("If you installed yt-dlp with a package manager, update it there instead."),
        ));
    }
    Ok(())
}

/// Like [`update`] for an installed yt-dlp, but captures its output instead of printing
/// it, and returns yt-dlp's last line (e.g. "yt-dlp is up to date (2026.11.02)").
pub fn self_update(bin: &Path) -> Result<String> {
    let out = Command::new(bin).arg("-U").stdin(Stdio::null()).output()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let last = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("")
        .to_string();
    if !out.status.success() {
        return Err(Error::new(
            Kind::Generic,
            format!("yt-dlp couldn't update itself: {last}"),
            Some("If you installed yt-dlp with a package manager, update it there instead."),
        ));
    }
    Ok(last)
}

pub fn ffmpeg_available(s: &Settings) -> bool {
    if s.ffmpeg_path.is_empty() {
        which("ffmpeg").is_some()
    } else {
        expand(&s.ffmpeg_path).exists()
    }
}

pub fn ffmpeg_hint() -> &'static str {
    match env::consts::OS {
        "macos" => "Install it with: brew install ffmpeg",
        "windows" => "Install it with: winget install ffmpeg",
        _ => "Install it with your package manager, e.g. sudo pacman -S ffmpeg / sudo apt install ffmpeg",
    }
}

// --- Building arguments ---------------------------------------------------------

fn strs(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|x| x.to_string()).collect()
}

/// The yt-dlp arguments that express the user's settings.
pub fn settings_args(s: &Settings) -> Vec<String> {
    let mut a = Vec::new();
    let out = s.output_dir().join(&s.output_template);
    a.extend(["-o".to_string(), out.to_string_lossy().into_owned()]);
    a.push(
        if s.playlist {
            "--yes-playlist"
        } else {
            "--no-playlist"
        }
        .into(),
    );
    a.push(
        if s.overwrite {
            "--force-overwrites"
        } else {
            "--no-overwrites"
        }
        .into(),
    );
    if !s.archive_file.is_empty() {
        a.extend([
            "--download-archive".into(),
            expand(&s.archive_file).to_string_lossy().into(),
        ]);
    }
    if !s.ffmpeg_path.is_empty() {
        a.extend([
            "--ffmpeg-location".into(),
            expand(&s.ffmpeg_path).to_string_lossy().into(),
        ]);
    }

    // Compatibility mode: produce the most widely playable files there are, for picky
    // Bluetooth speakers, car stereos and old players. See `compat_*` below.
    let compat = s.compatibility_mode;
    let audio_format = if compat {
        AudioFormat::Mp3
    } else {
        s.audio_format
    };
    let video_format = if compat {
        VideoFormat::Mp4
    } else {
        s.video_format
    };

    match s.mode {
        Mode::Audio => {
            a.extend(strs(&[
                "-f",
                "bestaudio/best",
                "-x",
                "--audio-format",
                audio_format.as_str(),
            ]));
            if compat {
                // Constant bitrate (a bitrate value makes ffmpeg use CBR), 44.1 kHz stereo,
                // and ID3v2.3 tags instead of v2.4 — the three things cheap decoders trip on.
                a.extend(strs(&[
                    "--audio-quality",
                    &compat_bitrate(&s.audio_quality),
                    "--ppa",
                    "ExtractAudio:-ar 44100 -ac 2",
                    "--ppa",
                    "Metadata:-id3v2_version 3",
                ]));
            } else if !matches!(audio_format, AudioFormat::Flac | AudioFormat::Wav) {
                a.extend(strs(&["--audio-quality", &s.audio_quality]));
            }
        }
        Mode::Video => {
            a.extend(strs(&["-f", "bv*+ba/b"]));
            let mut sort = Vec::new();
            if compat {
                sort.push("vcodec:h264".to_string()); // codec beats resolution here
            }
            if s.max_height > 0 {
                sort.push(format!("res:{}", s.max_height));
            }
            if compat {
                sort.push("acodec:aac".into());
            }
            if video_format == VideoFormat::Mp4 {
                sort.push("ext:mp4:m4a".into()); // prefer streams that fit mp4 without re-encoding
            }
            if !sort.is_empty() {
                a.extend(["-S".into(), sort.join(",")]);
            }
            a.extend(strs(&["--merge-output-format", video_format.as_str()]));
            if s.subtitles {
                a.extend(strs(&[
                    "--write-subs",
                    "--sub-langs",
                    &s.sub_langs.join(","),
                    "--embed-subs",
                ]));
            }
        }
    }

    if s.embed_metadata {
        a.push("--embed-metadata".into());
    }
    // Chapter markers in mp3/mp4 confuse some older players.
    a.push(
        if s.embed_chapters && !compat {
            "--embed-chapters"
        } else {
            "--no-embed-chapters"
        }
        .into(),
    );
    let wav = s.mode == Mode::Audio && audio_format == AudioFormat::Wav;
    if s.embed_thumbnail && !wav {
        a.push("--embed-thumbnail".into());
        if compat {
            // Baseline JPEG cover art; for music also a small centred square, since big or
            // non-square art makes some head units skip the file or refuse to show it.
            a.extend(strs(&["--convert-thumbnails", "jpg"]));
            if s.mode == Mode::Audio {
                a.extend(strs(&[
                    "--ppa",
                    r"ThumbnailsConvertor:-vf 'crop=min(iw\,ih):min(iw\,ih),scale=500:500'",
                ]));
            }
        }
    }
    if compat {
        // No characters that FAT32-formatted USB sticks/SD cards can't store.
        a.push("--windows-filenames".into());
    }
    // Tinkerer escape hatch: last, so it overrides everything above.
    a.extend(s.extra_args.iter().cloned());
    a
}

/// Constant bitrate used in compatibility mode: the user's bitrate if it's a real mp3
/// bitrate (e.g. "192"), otherwise 320 kbps. ("0"–"10" are VBR levels, not bitrates.)
pub fn compat_bitrate(quality: &str) -> String {
    match quality.trim_end_matches(['k', 'K']).parse::<u32>() {
        Ok(b) if (32..=320).contains(&b) => b.to_string(),
        _ => "320".into(),
    }
}

/// Arguments that make yt-dlp's output machine-readable for our progress display.
pub fn ui_args() -> Vec<String> {
    vec![
        "--newline".into(),
        "--progress".into(),
        "--ignore-errors".into(), // keep going past broken playlist entries
        "--progress-template".into(),
        format!(
            "download:{PROGRESS}%(progress.status)s|%(progress.downloaded_bytes)s|\
             %(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(info.title)s"
        ),
        "--progress-template".into(),
        format!("postprocess:{POSTPROCESS}%(progress.postprocessor)s"),
        "--print".into(),
        format!("after_move:{DONE}%(id)s{SEP}%(webpage_url)s{SEP}%(filepath)s{SEP}%(title)s"),
    ]
}

/// Shell-style rendering of the command, for `--dry-run`.
pub fn command_line(bin: &str, s: &Settings, urls: &[String], extra: &[String]) -> String {
    std::iter::once(bin.to_string())
        .chain(settings_args(s))
        .chain(extra.iter().cloned())
        .chain(std::iter::once("--".into()))
        .chain(urls.iter().cloned())
        .map(|a| shell_quote(&a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_quote(s: &str) -> String {
    let safe = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=,+@%~".contains(c));
    if safe {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Split extra arguments like a shell would: spaces separate, quotes group.
pub fn split_args(s: &str) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    let mut in_word = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_word = true;
            }
            None if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            None => {
                cur.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("A quote in the extra arguments isn't closed.".into());
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

// --- Finding links and looking them up -----------------------------------------

/// The YouTube links in some pasted text, in order, without duplicates. Accepts links with
/// or without `https://` (e.g. `youtu.be/abc`); anything else is ignored.
pub fn find_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let tokens = text.split(|c: char| c.is_whitespace() || c == ',' || c == '<' || c == '>');
    for token in tokens {
        let token = token.trim_matches(|c: char| "\"'()[]{}".contains(c));
        let (scheme, rest) = match token.split_once("://") {
            Some((s, r)) if s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http") => {
                (s, r)
            }
            Some(_) => continue,
            None => ("https", token),
        };
        let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = rest[..host_end].to_ascii_lowercase();
        let youtube = host == "youtube.com"
            || host.ends_with(".youtube.com")
            || host == "youtu.be"
            || host == "youtube-nocookie.com"
            || host.ends_with(".youtube-nocookie.com");
        // A bare host isn't a video; there must be a path or query after it.
        if !youtube || rest.len() <= host_end + 1 {
            continue;
        }
        let link = format!("{}://{rest}", scheme.to_ascii_lowercase());
        if !out.contains(&link) {
            out.push(link);
        }
    }
    out
}

/// A link as given on the command line, ready for yt-dlp: a YouTube link typed without
/// `https://` (e.g. `youtu.be/abc`) gets it added. Anything else is passed through as it
/// is, since yt-dlp handles other sites too.
pub fn normalize_link(arg: &str) -> String {
    if !arg.contains("://") {
        if let [link] = find_links(arg).as_slice() {
            return link.clone();
        }
    }
    arg.to_string()
}

/// What a link points to, shown before downloading it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Info {
    pub title: String,
    /// Channel name.
    pub uploader: Option<String>,
    /// Like "3:32" or "1:02:03"; videos only.
    pub duration: Option<String>,
    /// Number of videos; playlists only.
    pub playlist_count: Option<usize>,
    /// A small preview image (see `pick_thumbnail`).
    pub thumbnail: Option<String>,
}

/// Ask yt-dlp what `url` is (title, channel, length) without downloading it. Uses the
/// `playlist` setting so a video-in-a-playlist link previews as what will be downloaded.
pub fn lookup(bin: &Path, s: &Settings, url: &str) -> Result<Info> {
    let out = Command::new(bin)
        .args(lookup_args(s))
        .arg(url)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(lookup_error(&String::from_utf8_lossy(&out.stderr)));
    }
    parse_info(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| {
        Error::new(
            Kind::Generic,
            "yt-dlp gave an answer antimony didn't understand.",
            None,
        )
    })
}

/// The arguments for [`lookup`], ending with `--`; the link goes last.
pub fn lookup_args(s: &Settings) -> Vec<String> {
    let mut a = strs(&["-J", "--flat-playlist", "--no-warnings"]);
    a.push(
        if s.playlist {
            "--yes-playlist"
        } else {
            "--no-playlist"
        }
        .into(),
    );
    a.extend(s.extra_args.iter().cloned()); // e.g. cookies or a proxy the download will use too
    a.push("--".into());
    a
}

/// The error to show when a lookup fails, from yt-dlp's stderr.
pub fn lookup_error(stderr: &str) -> Error {
    let msg = stderr
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("ERROR: "))
        .unwrap_or("yt-dlp couldn't read this link.");
    Error::new(Kind::Download, friendly_error(msg), None)
}

/// Drop yt-dlp's "[youtube] abc123: " prefix, which means nothing to most people.
pub fn friendly_error(msg: &str) -> String {
    let msg = match msg.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((_, rest)) => rest,
        None => msg,
    };
    match msg.split_once(": ") {
        Some((id, rest)) if !id.contains(' ') => rest,
        _ => msg,
    }
    .to_string()
}

/// Parse yt-dlp's `-J --flat-playlist` output.
pub fn parse_info(json: &str) -> Option<Info> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let playlist = v.get("_type").and_then(|t| t.as_str()) == Some("playlist");
    let playlist_count = playlist.then(|| {
        v.get("playlist_count")
            .and_then(|n| n.as_u64())
            .map(|n| n as usize)
            .or_else(|| v.get("entries").and_then(|e| e.as_array()).map(Vec::len))
            .unwrap_or(0)
    });
    let duration = if playlist {
        None
    } else {
        text("duration_string").or_else(|| {
            v.get("duration")
                .and_then(|d| d.as_f64())
                .map(|d| format_duration(d as u64))
        })
    };
    Some(Info {
        title: text("title").or_else(|| text("id"))?,
        uploader: text("channel")
            .or_else(|| text("uploader"))
            .or_else(|| text("playlist_uploader")),
        duration,
        playlist_count,
        thumbnail: pick_thumbnail(&v),
    })
}

/// Width we aim for: the smallest thumbnail at least this wide, so it's sharp in a list
/// row on a high-DPI screen but only a few KB.
const THUMB_MIN_WIDTH: u64 = 240;

/// Choose a small thumbnail URL. yt-dlp lists dozens of sizes, only some with a known
/// width; playlists may only have them on their entries. Falls back to `thumbnail`,
/// which is often the full-size image.
fn pick_thumbnail(v: &serde_json::Value) -> Option<String> {
    let lists = std::iter::once(v.get("thumbnails")).chain(
        v.get("entries")
            .and_then(|e| e.as_array())
            .and_then(|e| e.first())
            .map(|first| first.get("thumbnails")),
    );
    for list in lists.flatten().filter_map(|l| l.as_array()) {
        let sized = list.iter().filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            let width = t.get("width")?.as_u64()?;
            url.starts_with("http").then_some((width, url))
        });
        let best = sized
            .clone()
            .filter(|(w, _)| *w >= THUMB_MIN_WIDTH)
            .min_by_key(|(w, _)| *w)
            .or_else(|| sized.max_by_key(|(w, _)| *w));
        if let Some((_, url)) = best {
            return Some(url.to_string());
        }
    }
    v.get("thumbnail")
        .and_then(|t| t.as_str())
        .filter(|u| u.starts_with("http"))
        .map(str::to_string)
}

/// Download a thumbnail image (at most 4 MB). The window shows it next to the title.
pub fn fetch_thumbnail(url: &str) -> Result<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let resp = agent.get(url).call().map_err(|e| {
        Error::new(
            Kind::Download,
            format!("Couldn't get the thumbnail: {e}"),
            None,
        )
    })?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn format_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// --- Running --------------------------------------------------------------------

/// Something yt-dlp reported while downloading.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    /// Bytes of the current file. `total` is yt-dlp's estimate when the exact size is unknown.
    #[serde(rename_all = "snake_case")]
    Progress {
        title: String,
        downloaded: Option<u64>,
        total: Option<u64>,
        /// Bytes per second.
        speed: Option<f64>,
    },
    /// The current file finished downloading and is being converted (ffmpeg).
    Converting,
    /// A file is ready.
    Done(Finished),
    /// One item failed. Playlists keep going past these.
    Error(String),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Finished {
    pub id: String,
    pub url: String,
    pub path: String,
    pub title: String,
}

/// Turn one line of yt-dlp output (with [`ui_args`]) into an event; `None` for lines we
/// don't show (warnings, info).
pub fn parse_line(line: &str) -> Option<Event> {
    if let Some(rest) = line.strip_prefix(PROGRESS) {
        let p = parse_progress(rest)?;
        if p.status != "downloading" {
            return None;
        }
        Some(Event::Progress {
            title: p.title.to_string(),
            downloaded: p.downloaded,
            total: p.total,
            speed: p.speed,
        })
    } else if line.starts_with(POSTPROCESS) {
        Some(Event::Converting)
    } else if let Some(rest) = line.strip_prefix(DONE) {
        let mut f = rest.splitn(4, SEP).map(str::to_string);
        let mut next = || f.next().unwrap_or_default();
        Some(Event::Done(Finished {
            id: next(),
            url: next(),
            path: next(),
            title: next(),
        }))
    } else {
        line.strip_prefix("ERROR: ")
            .map(|m| Event::Error(m.to_string()))
    }
}

/// Run yt-dlp in the terminal: a progress bar, ✓ lines or JSON, depending on `out`.
pub fn run(bin: &Path, s: &Settings, urls: &[String], extra: &[String], out: Output) -> Result<()> {
    if out == Output::Verbose {
        check_ffmpeg(s)?;
        // Raw yt-dlp output, for debugging.
        let status = command(bin, s, urls, extra, false).status()?;
        return classify(status, if status.success() { 1 } else { 0 });
    }
    let mut ui = Ui::new(out);
    let result = run_events(bin, s, urls, extra, None, |e| ui.handle(e));
    ui.finish();
    result
}

fn check_ffmpeg(s: &Settings) -> Result<()> {
    if ffmpeg_available(s) {
        return Ok(());
    }
    Err(Error::new(
        Kind::MissingTool,
        "ffmpeg was not found.",
        Some(ffmpeg_hint()),
    ))
}

fn command(bin: &Path, s: &Settings, urls: &[String], extra: &[String], ui: bool) -> Command {
    let mut cmd = Command::new(bin);
    if ui {
        cmd.args(ui_args());
    }
    cmd.args(settings_args(s))
        .args(extra)
        .arg("--")
        .args(urls)
        .stdin(Stdio::null());
    cmd
}

/// Run yt-dlp and report what happens through `on_event`, printing nothing. Setting
/// `cancel` stops yt-dlp (within about 0.1 s) and returns a `Cancelled` error. This is the
/// entry point for front ends that aren't a terminal.
pub fn run_events(
    bin: &Path,
    s: &Settings,
    urls: &[String],
    extra: &[String],
    cancel: Option<&AtomicBool>,
    mut on_event: impl FnMut(Event),
) -> Result<()> {
    check_ffmpeg(s)?;
    let mut cmd = command(bin, s, urls, extra, true);
    // Cancellable runs get their own process group so `stop` can end all of yt-dlp (see
    // there). Not for the CLI: there yt-dlp must share the terminal's Ctrl+C.
    #[cfg(unix)]
    if cancel.is_some() {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (tx, rx) = mpsc::channel();
    let readers: Vec<_> = [
        Box::new(child.stdout.take().expect("piped")) as Box<dyn Read + Send>,
        Box::new(child.stderr.take().expect("piped")),
    ]
    .into_iter()
    .map(|stream| {
        let tx = tx.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                if tx.send(line).is_err() {
                    break;
                }
                buf.clear();
            }
        })
    })
    .collect();
    drop(tx);

    let cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    let mut done = 0;
    loop {
        if cancelled() {
            stop(&mut child);
            break;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(event) = parse_line(&line) {
                    if matches!(event, Event::Done(_)) {
                        done += 1;
                    }
                    on_event(event);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    for r in readers {
        let _ = r.join();
    }
    let status = child.wait()?;
    if cancelled() {
        return Err(Error::cancelled());
    }
    classify(status, done)
}

/// End yt-dlp and everything it started. Killing just the process we spawned isn't
/// enough: the standalone yt-dlp builds are a launcher that runs the real yt-dlp as a child
/// process, which would keep downloading (and keep our pipes open) on its own.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        let group = -(child.id() as libc::pid_t);
        // SAFETY: kill(2) only sends a signal; a negative pid means the process group
        // that `run_events` created for this child.
        unsafe { libc::kill(group, libc::SIGTERM) };
        // Let yt-dlp exit cleanly, then make sure nothing in the group survives.
        for _ in 0..20 {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        unsafe { libc::kill(group, libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

fn classify(status: ExitStatus, done: usize) -> Result<()> {
    if status.success() {
        return Ok(());
    }
    // No exit code: killed by a signal, e.g. Ctrl+C.
    outcome(status.code().is_none(), done)
}

/// What a failed yt-dlp run means, given how many files it finished. `killed` is for a run
/// that ended without an exit code (stopped by a signal).
pub fn outcome(killed: bool, done: usize) -> Result<()> {
    if killed {
        return Err(Error::cancelled());
    }
    if done == 0 {
        return Err(Error::new(
            Kind::Download,
            "Nothing was downloaded (see the error above).",
            Some(
                "Check the link. If it worked before, YouTube may have changed something — \
                  run `antimony --update` to update yt-dlp.",
            ),
        ));
    }
    Err(Error::new(
        Kind::Partial,
        format!("Downloaded {done}, but some items failed (see above)."),
        Some("Run again with --verbose to see the full yt-dlp output."),
    ))
}

#[derive(Debug, PartialEq)]
struct Progress<'a> {
    status: &'a str,
    downloaded: Option<u64>,
    total: Option<u64>,
    speed: Option<f64>,
    title: &'a str,
}

fn parse_progress(rest: &str) -> Option<Progress<'_>> {
    let mut f = rest.splitn(6, '|');
    let status = f.next()?;
    let float = |s: Option<&str>| s.and_then(|v| v.parse::<f64>().ok());
    let num = |s: Option<&str>| float(s).map(|v| v as u64);
    let downloaded = num(f.next());
    let total = num(f.next());
    let estimate = num(f.next());
    let speed = float(f.next());
    let title = f.next().unwrap_or("");
    Some(Progress {
        status,
        downloaded,
        total: total.or(estimate),
        speed,
        title,
    })
}

/// Turns events into a terminal progress bar / ✓ lines / JSON lines.
struct Ui {
    out: Output,
    bar: Option<ProgressBar>,
    title: String,
}

impl Ui {
    fn new(out: Output) -> Self {
        Self {
            out,
            bar: None,
            title: String::new(),
        }
    }

    fn bar(&mut self) -> &ProgressBar {
        self.bar.get_or_insert_with(|| {
            let pb = ProgressBar::new(0);
            pb.enable_steady_tick(Duration::from_millis(120));
            pb
        })
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Progress {
                title,
                downloaded,
                total,
                ..
            } => {
                if self.out != Output::Pretty {
                    return;
                }
                self.title = title.clone();
                let bar = self.bar();
                bar.set_style(
                    ProgressStyle::with_template(
                        "{spinner:.magenta} {wide_msg} {bar:24.magenta/dim} {percent:>3}% {binary_bytes_per_sec:>11}",
                    )
                    .expect("valid template")
                    .progress_chars("━━─"),
                );
                bar.set_length(total.unwrap_or(0));
                bar.set_position(downloaded.unwrap_or(0));
                bar.set_message(title);
            }
            Event::Converting => {
                if self.out != Output::Pretty {
                    return;
                }
                let msg = format!("{} {}", self.title, style("· converting").dim());
                let bar = self.bar();
                bar.set_style(
                    ProgressStyle::with_template("{spinner:.magenta} {wide_msg}").expect("valid"),
                );
                bar.set_message(msg);
            }
            Event::Done(f) => {
                self.clear_bar();
                match self.out {
                    Output::Json => {
                        let v = serde_json::json!({"event": "done", "id": f.id, "url": f.url,
                                                   "path": f.path, "title": f.title});
                        println!("{v}");
                    }
                    Output::Pretty => println!(
                        "{} {}  {}",
                        style("✓").green().bold(),
                        f.title,
                        style(&f.path).dim()
                    ),
                    _ => {}
                }
            }
            Event::Error(msg) => {
                let print = |m: &str| match self.out {
                    Output::Json => {
                        println!("{}", serde_json::json!({"event": "error", "message": m}))
                    }
                    _ => eprintln!("{} {}", style("✗").red().bold(), style(m).red()),
                };
                match &self.bar {
                    Some(bar) => bar.suspend(|| print(&msg)),
                    None => print(&msg),
                }
            }
        }
    }

    fn clear_bar(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }

    fn finish(&mut self) {
        self.clear_bar();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_args_like_a_shell() {
        assert_eq!(
            split_args(r#"--limit-rate 2M  --ppa "Merger:-x y" ''"#).unwrap(),
            ["--limit-rate", "2M", "--ppa", "Merger:-x y", ""]
        );
        assert!(split_args("--x 'open").is_err());
        assert!(split_args("   ").unwrap().is_empty());
    }

    use crate::config::{parse, resolve, Partial};

    fn settings(toml: &str, preset: Option<&str>) -> Settings {
        resolve(&parse(toml, "test").unwrap(), preset, &Partial::default()).unwrap()
    }

    fn has(args: &[String], seq: &[&str]) -> bool {
        args.windows(seq.len())
            .any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
    }

    /// Cancelling must stop child processes too, like the launcher in yt-dlp's standalone
    /// builds starts. Without that, the child keeps our pipes open and this would hang.
    #[cfg(unix)]
    #[test]
    fn cancelling_stops_the_whole_process_tree() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;
        use std::time::Instant;
        let dir = env::temp_dir().join(format!("antimony-cancel-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-yt-dlp");
        let pidfile = dir.join("child.pid");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
                pidfile.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let s = Settings {
            ffmpeg_path: script.to_string_lossy().into(),
            ..Default::default()
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let r = run_events(&script, &s, &["u".into()], &[], Some(&cancel), |_| {});
        assert_eq!(r.unwrap_err().kind, Kind::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(5), "cancel hung");

        let pid = fs::read_to_string(&pidfile).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "the child process survived");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_youtube_links_in_pasted_text() {
        let text = "watch this: https://www.youtube.com/watch?v=abc&t=3s, and\n\
                    <https://youtu.be/xyz> plus youtu.be/xyz again, music.youtube.com/watch?v=m \
                    https://example.com/watch?v=no ftp://youtube.com/x https://youtube.com/ \
                    (HTTPS://M.YOUTUBE.COM/shorts/s1)";
        assert_eq!(
            find_links(text),
            [
                "https://www.youtube.com/watch?v=abc&t=3s",
                "https://youtu.be/xyz",
                "https://music.youtube.com/watch?v=m",
                "https://M.YOUTUBE.COM/shorts/s1",
            ]
        );
        assert!(find_links("hello there").is_empty());
    }

    #[test]
    fn normalizes_command_line_links() {
        assert_eq!(normalize_link("youtu.be/abc"), "https://youtu.be/abc");
        assert_eq!(
            normalize_link("www.youtube.com/watch?v=x"),
            "https://www.youtube.com/watch?v=x"
        );
        assert_eq!(
            normalize_link("https://youtu.be/abc"),
            "https://youtu.be/abc"
        );
        assert_eq!(normalize_link("https://vimeo.com/1"), "https://vimeo.com/1");
        assert_eq!(normalize_link("ytsearch:song"), "ytsearch:song");
    }

    #[test]
    fn parses_video_and_playlist_info() {
        let video = r#"{"id":"a","title":"Song","channel":"Band","duration":212.0}"#;
        assert_eq!(
            parse_info(video).unwrap(),
            Info {
                title: "Song".into(),
                uploader: Some("Band".into()),
                duration: Some("3:32".into()),
                playlist_count: None,
                thumbnail: None,
            }
        );
        let list = r#"{"_type":"playlist","title":"Mix","uploader":"Me","entries":[{},{},{}]}"#;
        assert_eq!(parse_info(list).unwrap().thumbnail, None);
        let info = parse_info(list).unwrap();
        assert_eq!((info.playlist_count, info.duration), (Some(3), None));
        assert_eq!(format_duration(3723), "1:02:03");
        assert!(parse_info("not json").is_none());
    }

    #[test]
    fn picks_a_small_thumbnail() {
        // Like yt-dlp's real list: many without sizes, a few with.
        let video = r#"{"title":"t","thumbnail":"https://i/max.webp","thumbnails":[
            {"url":"https://i/3.jpg"},
            {"url":"https://i/168.jpg","width":168},
            {"url":"https://i/336.jpg","width":336},
            {"url":"https://i/246.jpg","width":246},
            {"url":"https://i/1280.jpg","width":1280}]}"#;
        assert_eq!(
            parse_info(video).unwrap().thumbnail.as_deref(),
            Some("https://i/246.jpg")
        );
        // Only small ones: take the biggest.
        let small = r#"{"title":"t","thumbnails":[{"url":"https://i/a","width":120},
            {"url":"https://i/b","width":168}]}"#;
        assert_eq!(
            parse_info(small).unwrap().thumbnail.as_deref(),
            Some("https://i/b")
        );
        // No sizes anywhere: yt-dlp's own pick.
        let plain = r#"{"title":"t","thumbnail":"https://i/max.webp","thumbnails":[{"url":"https://i/x"}]}"#;
        assert_eq!(
            parse_info(plain).unwrap().thumbnail.as_deref(),
            Some("https://i/max.webp")
        );
        // Playlists: the first entry's thumbnails.
        let list = r#"{"_type":"playlist","title":"p","entries":[
            {"thumbnails":[{"url":"https://i/e1","width":336}]},{}]}"#;
        assert_eq!(
            parse_info(list).unwrap().thumbnail.as_deref(),
            Some("https://i/e1")
        );
    }

    #[test]
    fn friendly_errors_drop_the_extractor_prefix() {
        assert_eq!(
            friendly_error("[youtube] abc123: Video unavailable"),
            "Video unavailable"
        );
        assert_eq!(
            friendly_error("Unable to download webpage: timed out"),
            "Unable to download webpage: timed out"
        );
    }

    #[test]
    fn default_audio_args() {
        let a = settings_args(&Settings::default());
        assert!(has(
            &a,
            &[
                "-f",
                "bestaudio/best",
                "-x",
                "--audio-format",
                "mp3",
                "--audio-quality",
                "0"
            ]
        ));
        assert!(has(&a, &["--embed-metadata"]) && has(&a, &["--embed-thumbnail"]));
        assert!(has(&a, &["--yes-playlist"]) && has(&a, &["--no-overwrites"]));
        let out = expand("~/Music").join("%(title)s.%(ext)s");
        assert!(has(&a, &["-o", &out.to_string_lossy()]));
    }

    #[test]
    fn lossless_and_wav_specifics() {
        let flac = settings_args(&settings("", Some("flac")));
        assert!(!flac.contains(&"--audio-quality".to_string()));
        let wav = settings_args(&settings("audio_format = \"wav\"", None));
        assert!(!wav.contains(&"--embed-thumbnail".to_string()));
    }

    #[test]
    fn video_args() {
        let a = settings_args(&settings(
            "subtitles = true\nsub_langs = [\"en\", \"ja\"]",
            Some("1080p"),
        ));
        assert!(has(
            &a,
            &[
                "-f",
                "bv*+ba/b",
                "-S",
                "res:1080,ext:mp4:m4a",
                "--merge-output-format",
                "mp4"
            ]
        ));
        assert!(has(
            &a,
            &["--write-subs", "--sub-langs", "en,ja", "--embed-subs"]
        ));
        let mkv = settings_args(&settings("mode = \"video\"\nvideo_format = \"mkv\"", None));
        assert!(!mkv.contains(&"-S".to_string()));
    }

    #[test]
    fn toggles_archive_and_extra_args_last() {
        let s = settings(
            "embed_metadata = false\nembed_chapters = false\nplaylist = false\n\
             archive_file = \"/tmp/a.txt\"\nextra_args = [\"--limit-rate\", \"2M\"]",
            None,
        );
        let a = settings_args(&s);
        assert!(!a.contains(&"--embed-metadata".to_string()));
        assert!(has(&a, &["--no-embed-chapters"]) && has(&a, &["--no-playlist"]));
        assert!(has(&a, &["--download-archive", "/tmp/a.txt"]));
        assert_eq!(&a[a.len() - 2..], ["--limit-rate", "2M"]);
    }

    #[test]
    fn compatibility_mode_audio() {
        let a = settings_args(&settings(
            "compatibility_mode = true\naudio_format = \"opus\"",
            None,
        ));
        assert!(has(
            &a,
            &["--audio-format", "mp3", "--audio-quality", "320"]
        ));
        assert!(has(&a, &["--ppa", "ExtractAudio:-ar 44100 -ac 2"]));
        assert!(has(&a, &["--ppa", "Metadata:-id3v2_version 3"]));
        assert!(has(&a, &["--convert-thumbnails", "jpg", "--ppa"]));
        assert!(has(&a, &["--no-embed-chapters"]) && has(&a, &["--windows-filenames"]));
        // Even when asked for wav/flac, compatibility mode still produces mp3 with cover art.
        let wav = settings_args(&settings(
            "compatibility_mode = true\naudio_format = \"wav\"",
            None,
        ));
        assert!(has(&wav, &["--audio-format", "mp3"]) && has(&wav, &["--embed-thumbnail"]));
    }

    #[test]
    fn compatibility_mode_video() {
        let a = settings_args(&settings(
            "compatibility_mode = true\nmode = \"video\"\nvideo_format = \"webm\"\nmax_height = 720",
            None,
        ));
        assert!(has(
            &a,
            &["-S", "vcodec:h264,res:720,acodec:aac,ext:mp4:m4a"]
        ));
        assert!(has(&a, &["--merge-output-format", "mp4"]));
        assert!(!a.iter().any(|x| x.starts_with("ThumbnailsConvertor")));
    }

    #[test]
    fn compat_bitrates() {
        assert_eq!(compat_bitrate("0"), "320");
        assert_eq!(compat_bitrate("192"), "192");
        assert_eq!(compat_bitrate("128K"), "128");
        assert_eq!(compat_bitrate("999"), "320");
        assert_eq!(compat_bitrate("best"), "320");
    }

    #[test]
    fn parses_progress_lines() {
        let p = parse_progress("downloading|1024|NA|4096.5|300.5|A | weird title").unwrap();
        assert_eq!(
            p,
            Progress {
                status: "downloading",
                downloaded: Some(1024),
                total: Some(4096),
                speed: Some(300.5),
                title: "A | weird title"
            }
        );
    }

    #[test]
    fn parses_lines_into_events() {
        assert_eq!(
            parse_line(&format!("{PROGRESS}downloading|10|20|NA|NA|Song")),
            Some(Event::Progress {
                title: "Song".into(),
                downloaded: Some(10),
                total: Some(20),
                speed: None
            })
        );
        assert_eq!(
            parse_line(&format!("{PROGRESS}finished|20|20|NA|NA|Song")),
            None
        );
        assert_eq!(
            parse_line(&format!("{POSTPROCESS}FFmpegExtractAudio")),
            Some(Event::Converting)
        );
        let done = format!("{DONE}id1{SEP}https://youtu.be/id1{SEP}/m/a b.mp3{SEP}A | b");
        assert_eq!(
            parse_line(&done),
            Some(Event::Done(Finished {
                id: "id1".into(),
                url: "https://youtu.be/id1".into(),
                path: "/m/a b.mp3".into(),
                title: "A | b".into()
            }))
        );
        assert_eq!(
            parse_line("ERROR: [youtube] x: Private video"),
            Some(Event::Error("[youtube] x: Private video".into()))
        );
        assert_eq!(parse_line("WARNING: something"), None);
    }

    #[test]
    fn dry_run_quoting() {
        let s = Settings {
            audio_dir: "/m".into(),
            ..Default::default()
        };
        let line = command_line("yt-dlp", &s, &["https://youtu.be/x".into()], &[]);
        assert!(
            line.starts_with("yt-dlp -o '/m/%(title)s.%(ext)s'"),
            "{line}"
        );
        assert!(line.ends_with("-- https://youtu.be/x"));
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }
}
