//! The antimony window: a Download tab (the easy path: paste links with Ctrl+V, they stack
//! up in a list with their titles, Download gets them all), a Settings tab (the same
//! settings as the terminal menu, saved to the same config file), and a Tools tab.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use eframe::egui::{
    self, Button, CollapsingHeader, Color32, ComboBox, Grid, ProgressBar, RichText, TextEdit,
    TextStyle, Ui,
};

use antimony::config::{self, expand, ConfigFile, Mode, Partial, Settings};
use antimony::error::{Error, Kind};
use antimony::fields::{compat_override, describe, display, parse_list, Edit, FIELDS};
use antimony::presets;
use antimony::ytdlp::{self, Event, Finished, Info};

use crate::task::{self, Found, Kind as TaskKind, Lookups, Msg, Queue, Task};

const ACCENT: Color32 = Color32::from_rgb(178, 70, 210);
const GREEN: Color32 = Color32::from_rgb(60, 170, 90);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Download,
    Settings,
    Tools,
}

/// What's being downloaded right now, within one item.
struct Current {
    downloaded: Option<u64>,
    total: Option<u64>,
    speed: Option<f64>,
    converting: bool,
}

/// What we know about a link before downloading it.
enum Preview {
    /// yt-dlp isn't installed yet; looked up once it is.
    Waiting,
    Loading,
    Ready(Info),
    Failed(String),
}

enum State {
    Queued,
    Active(Option<Current>),
    Done,
    Failed(String),
    /// Stopped with the Stop button; downloads again next time.
    Stopped,
}

/// One pasted link in the list.
struct Item {
    id: u64,
    url: String,
    preview: Preview,
    thumbnail: Option<egui::TextureHandle>,
    state: State,
    files: Vec<Finished>,
    errors: Vec<String>,
}

impl Item {
    fn pending(&self) -> bool {
        matches!(
            self.state,
            State::Queued | State::Failed(_) | State::Stopped
        )
    }

    fn title(&self) -> &str {
        match &self.preview {
            Preview::Ready(info) => &info.title,
            _ => &self.url,
        }
    }
}

/// What a click in the list asks for; applied after drawing it.
enum Action {
    Remove(u64),
    Open(PathBuf),
}

/// "Ctrl+V", or "Cmd+V" on a Mac.
const PASTE_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+V"
} else {
    "Ctrl+V"
};

/// A result shown to the user: what happened and, optionally, what to do next.
struct Notice {
    ok: bool,
    msg: String,
    hint: Option<String>,
}

impl Notice {
    fn ok(msg: impl Into<String>) -> Self {
        Self {
            ok: true,
            msg: msg.into(),
            hint: None,
        }
    }
    fn err(msg: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            ok: false,
            msg: msg.into(),
            hint,
        }
    }
    fn from_error(e: &Error) -> Self {
        Self::err(e.msg.clone(), e.hint.clone())
    }
}

#[derive(Default)]
struct Tools {
    ytdlp: Option<PathBuf>,
    ytdlp_source: &'static str,
    /// `ytdlp_path` is set but points at nothing.
    ytdlp_bad_path: Option<PathBuf>,
    ffmpeg: Option<PathBuf>,
}

pub struct App {
    explicit_config: Option<PathBuf>,
    config_path: PathBuf,
    file: Result<ConfigFile, Error>,
    tools: Tools,
    tab: Tab,

    // Download list and options
    items: Vec<Item>,
    next_id: u64,
    paste_notice: Option<Notice>,
    lookups: Lookups,
    queue: Arc<Queue>,
    mode: Mode,
    preset: Option<String>,
    folder: String,
    extra: String,

    // Background work and its results
    task: Option<Task>,
    bytes: Option<(u64, Option<u64>)>,
    outcome: Option<Notice>,
    tool_notice: Option<Notice>,

    // Settings tab
    edits: HashMap<&'static str, String>,
    settings_notice: Option<Notice>,
    confirm_reset: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        explicit_config: Option<PathBuf>,
        links: Vec<String>,
    ) -> Self {
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.selection.bg_fill = ACCENT;
            s.visuals.selection.stroke.color = Color32::WHITE;
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(8.0, 4.0);
        });
        let config_path = explicit_config.clone().unwrap_or_else(config::default_path);
        let mut app = Self {
            explicit_config,
            config_path,
            file: Err(Error::new(Kind::Generic, "not loaded", None)),
            tools: Tools::default(),
            tab: Tab::Download,
            items: Vec::new(),
            next_id: 0,
            paste_notice: None,
            lookups: Lookups::new(&cc.egui_ctx),
            queue: Arc::default(),
            mode: Mode::Audio,
            preset: None,
            folder: String::new(),
            extra: String::new(),
            task: None,
            bytes: None,
            outcome: None,
            tool_notice: None,
            edits: HashMap::new(),
            settings_notice: None,
            confirm_reset: false,
        };
        app.reload();
        if let Ok(s) = app.base_settings() {
            app.mode = s.mode;
        }
        app.add_links(&links.join(" "));
        app.paste_notice = None;
        app
    }

    /// Re-read the config file and re-check yt-dlp/ffmpeg.
    fn reload(&mut self) {
        self.file = config::load(self.explicit_config.as_deref());
        self.edits.clear();
        let s = self.base_settings().unwrap_or_default();
        let found = ytdlp::locate(&s);
        let ok = found.clone().filter(|p| p.is_file());
        self.tools = Tools {
            ytdlp_source: if !s.ytdlp_path.is_empty() {
                "set by ytdlp_path in your config"
            } else if ok.as_deref() == Some(ytdlp::managed_path().as_path()) {
                "antimony's own copy"
            } else {
                "found on your PATH"
            },
            ytdlp_bad_path: found.filter(|p| !p.is_file()),
            ytdlp: ok,
            ffmpeg: if s.ffmpeg_path.is_empty() {
                ytdlp::which("ffmpeg")
            } else {
                Some(expand(&s.ffmpeg_path)).filter(|p| p.exists())
            },
        };
        // Links pasted before yt-dlp was installed can be looked up now.
        if self.tools.ytdlp.is_some() {
            let waiting: Vec<u64> = self
                .items
                .iter()
                .filter(|i| matches!(i.preview, Preview::Waiting))
                .map(|i| i.id)
                .collect();
            for id in waiting {
                self.look_up(id);
            }
        }
    }

    /// Settings from the config file (including its default preset), without the form.
    fn base_settings(&self) -> Result<Settings, String> {
        let file = self.file.as_ref().map_err(|e| e.msg.clone())?;
        config::resolve(file, None, &Partial::default()).map_err(|e| e.msg)
    }

    /// Settings for a download from the form: config file → preset → Music/Video choice.
    /// The folder box is applied separately (`apply_folder`).
    fn form_settings(&self) -> Result<Settings, String> {
        let file = self.file.as_ref().map_err(|e| e.msg.clone())?;
        let layer = Partial {
            mode: self.preset.is_none().then_some(self.mode),
            ..Default::default()
        };
        config::resolve(file, self.preset.as_deref(), &layer).map_err(|e| e.msg)
    }

    fn apply_folder(&self, s: &mut Settings) {
        let dir = self.folder.trim();
        if !dir.is_empty() {
            match s.mode {
                Mode::Audio => s.audio_dir = dir.into(),
                Mode::Video => s.video_dir = dir.into(),
            }
        }
    }

    fn pending_urls(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| i.pending())
            .map(|i| i.url.clone())
            .collect()
    }

    fn downloading(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|t| t.kind == TaskKind::Download)
    }

    // --- The list of links -------------------------------------------------------

    /// Add the YouTube links found in pasted text to the list. Mid-download, they join
    /// the running queue.
    fn add_links(&mut self, text: &str) {
        let links = ytdlp::find_links(text);
        let mut added = 0;
        for url in &links {
            if self.items.iter().any(|i| &i.url == url) {
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;
            self.items.push(Item {
                id,
                url: url.clone(),
                preview: Preview::Waiting,
                thumbnail: None,
                state: State::Queued,
                files: Vec::new(),
                errors: Vec::new(),
            });
            self.look_up(id);
            if self.downloading() {
                self.queue.push(id, url.clone());
            }
            added += 1;
        }
        self.paste_notice = match (links.len(), added) {
            (0, _) => Some(Notice::err(
                "There's no YouTube link in what you pasted.",
                Some("Copy the link from your browser's address bar, then paste again.".into()),
            )),
            (_, 0) => Some(Notice::ok("That's already in the list.")),
            _ => None,
        };
        if added > 0 {
            self.outcome = None;
        }
    }

    fn look_up(&mut self, id: u64) {
        let settings = self.form_settings().unwrap_or_default();
        let bin = self.tools.ytdlp.clone();
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        match bin {
            Some(bin) => {
                item.preview = Preview::Loading;
                self.lookups.request(id, item.url.clone(), bin, settings);
            }
            None => item.preview = Preview::Waiting,
        }
    }

    fn remove(&mut self, id: u64) {
        let active = self
            .items
            .iter()
            .any(|i| i.id == id && matches!(i.state, State::Active(_)));
        match &self.task {
            Some(task) if active => self.queue.skip_current(task),
            _ => self.queue.remove(id),
        }
        self.items.retain(|i| i.id != id);
    }

    fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn busy(&self) -> bool {
        self.task.is_some()
    }

    // --- Background tasks --------------------------------------------------------

    fn poll(&mut self, ctx: &egui::Context) {
        for found in self.lookups.poll() {
            match found {
                Found::Info(id, result) => {
                    if let Some(item) = self.item_mut(id) {
                        item.preview = match result {
                            Ok(info) => Preview::Ready(info),
                            Err(e) => Preview::Failed(e.msg),
                        };
                    }
                }
                Found::Thumbnail(id, image) => {
                    if let Some(item) = self.item_mut(id) {
                        let name = format!("thumbnail-{id}");
                        item.thumbnail =
                            Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR));
                    }
                }
            }
        }
        let Some(task) = &self.task else { return };
        let kind = task.kind;
        let mut finished = None;
        for msg in task.poll() {
            match msg {
                Msg::Started(id) => {
                    if let Some(item) = self.item_mut(id) {
                        item.state = State::Active(None);
                    }
                }
                Msg::Item(id, e) => {
                    if let Some(item) = self.item_mut(id) {
                        on_event(item, e);
                    }
                }
                Msg::ItemFinished(id, result) => {
                    if let Some(item) = self.item_mut(id) {
                        on_item_finished(item, result);
                    }
                }
                Msg::Bytes(done, total) => self.bytes = Some((done, total)),
                Msg::Finished(r) => finished = Some(r),
            }
        }
        if let Some(result) = finished {
            self.task = None;
            self.on_finished(kind, result);
        }
    }

    fn on_finished(&mut self, kind: TaskKind, result: antimony::error::Result<String>) {
        match kind {
            TaskKind::Download => {
                let count = |f: fn(&Item) -> bool| self.items.iter().filter(|i| f(i)).count();
                let done = count(|i| matches!(i.state, State::Done));
                let failed = count(|i| matches!(i.state, State::Failed(_)));
                let stopped = count(|i| matches!(i.state, State::Stopped | State::Queued));
                let files: usize = self.items.iter().map(|i| i.files.len()).sum();
                let plural = |n: usize| if n == 1 { "" } else { "s" };
                self.outcome = Some(if failed > 0 {
                    Notice::err(
                        format!("{done} finished, {failed} failed."),
                        Some(
                            "Private, removed or region-locked videos can't be downloaded. If \
                             a link worked before, update yt-dlp on the Tools tab and try again."
                                .into(),
                        ),
                    )
                } else if stopped > 0 {
                    Notice::err(
                        format!("Stopped. {done} finished; the rest are still in the list."),
                        None,
                    )
                } else if files == 0 {
                    Notice::ok("Nothing new to download. Files you already have are skipped.")
                } else {
                    Notice::ok(format!("All done: {files} file{} saved.", plural(files)))
                });
            }
            TaskKind::Install | TaskKind::Update => {
                self.bytes = None;
                self.tool_notice = Some(match result {
                    Ok(msg) => Notice::ok(msg),
                    Err(e) => Notice::from_error(&e),
                });
                self.reload();
            }
        }
    }

    /// Download every link in the list that isn't done yet, one after another.
    fn start_download(&mut self, ctx: &egui::Context, s: Settings, extra: Vec<String>) {
        let Some(bin) = self.tools.ytdlp.clone() else {
            return;
        };
        self.outcome = None;
        self.queue = Arc::default();
        for item in self.items.iter_mut().filter(|i| i.pending()) {
            item.state = State::Queued;
            item.files.clear();
            item.errors.clear();
            self.queue.push(item.id, item.url.clone());
        }
        self.task = Some(task::download_queue(ctx, self.queue.clone(), bin, s, extra));
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        self.tool_notice = None;
        self.bytes = Some((0, None));
        self.task = Some(Task::spawn(TaskKind::Install, ctx, |send, _| {
            let mut last = 0;
            let path = ytdlp::install_with(|done, total| {
                // Repaint every 256 KiB, not every read.
                if done - last >= 256 * 1024 || Some(done) == total {
                    last = done;
                    send(Msg::Bytes(done, total));
                }
            })?;
            Ok(format!("yt-dlp installed to {}", path.display()))
        }));
    }

    fn start_update(&mut self, ctx: &egui::Context) {
        let Some(bin) = self.tools.ytdlp.clone() else {
            return self.start_install(ctx);
        };
        self.tool_notice = None;
        self.task = Some(Task::spawn(TaskKind::Update, ctx, move |_, _| {
            ytdlp::self_update(&bin)
        }));
    }

    // --- Helpers that touch the desktop -----------------------------------------

    fn open(&mut self, path: &Path) {
        if let Err(e) = open_path(path) {
            self.outcome = Some(Notice::err(
                format!("Couldn't open {}: {e}", path.display()),
                None,
            ));
        }
    }

    fn open_config(&mut self) {
        let path = self.config_path.clone();
        if !path.exists() {
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&path, config::EXAMPLE_CONFIG));
            if let Err(e) = written {
                self.settings_notice = Some(Notice::err(
                    format!("Couldn't create {}: {e}", path.display()),
                    None,
                ));
                return;
            }
        }
        if let Err(e) = open_path(&path) {
            self.settings_notice = Some(Notice::err(
                format!("Couldn't open {}: {e}", path.display()),
                Some("Open it in any text editor.".into()),
            ));
        } else {
            self.settings_notice = Some(Notice::ok(
                "Opened the config file. Click Reload here after saving it.",
            ));
        }
    }

    // --- Drawing ------------------------------------------------------------------

    fn header(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("antimony").heading().strong().color(ACCENT));
            ui.label(RichText::new(env!("CARGO_PKG_VERSION")).weak());
            ui.add_space(12.0);
            for (tab, name) in [
                (Tab::Download, "Download"),
                (Tab::Settings, "Settings"),
                (Tab::Tools, "Tools"),
            ] {
                ui.selectable_value(&mut self.tab, tab, RichText::new(name).size(15.0));
            }
        });
        ui.add_space(2.0);
    }

    fn config_problem(&mut self, ui: &mut Ui) {
        let Err(e) = &self.file else { return };
        let (msg, hint) = (e.msg.clone(), e.hint.clone());
        banner(ui, |ui| {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Your config file has a problem",
            );
            ui.label(msg);
            if let Some(h) = hint {
                ui.label(RichText::new(h).weak());
            }
            ui.horizontal(|ui| {
                if ui.button("Open it to fix it").clicked() {
                    self.open_config();
                }
                if ui.button("Reload").clicked() {
                    self.reload();
                }
            });
            if let Some(n) = &self.settings_notice {
                notice(ui, n);
            }
        });
    }

    fn download_tab(&mut self, ui: &mut Ui) {
        let presets = match &self.file {
            Ok(f) => presets::all(&f.presets),
            Err(_) => return,
        };
        let base = match self.form_settings() {
            Ok(s) => s,
            Err(msg) => {
                notice(ui, &Notice::err(msg, None));
                return;
            }
        };
        let busy = self.busy();
        let downloading = self.downloading();
        let mut s = base.clone();
        self.apply_folder(&mut s);
        let extra = split_args(&self.extra);

        ui.add_space(6.0);
        self.missing_tools(ui);
        self.link_list(ui);
        ui.add_space(8.0);

        // Download all / Stop
        let pending = self.items.iter().filter(|i| i.pending()).count();
        ui.horizontal(|ui| {
            if let Some(task) = self.task.as_ref().filter(|_| downloading) {
                let stopping = task.cancelling();
                let label = if stopping { "Stopping…" } else { "Stop" };
                let button =
                    Button::new(RichText::new(label).size(17.0)).min_size(egui::vec2(120.0, 38.0));
                if ui.add_enabled(!stopping, button).clicked() {
                    task.cancel();
                }
                let left = self
                    .items
                    .iter()
                    .filter(|i| matches!(i.state, State::Queued | State::Active(_)))
                    .count();
                ui.label(RichText::new(format!("{left} left")).weak());
            } else {
                let label = if pending > 1 {
                    format!("Download all ({pending})")
                } else {
                    "Download".to_string()
                };
                let ready = !busy && pending > 0 && self.tools.ytdlp.is_some() && extra.is_ok();
                let button = Button::new(RichText::new(label).size(17.0).color(Color32::WHITE))
                    .fill(ACCENT)
                    .min_size(egui::vec2(170.0, 38.0));
                let response = ui.add_enabled(ready, button);
                let response = match (pending, self.items.is_empty()) {
                    (0, true) => response.on_disabled_hover_text("Paste a link first."),
                    (0, false) => response
                        .on_disabled_hover_text("Everything here is downloaded. Paste more links."),
                    _ => response,
                };
                if response.clicked() {
                    if let Ok(extra) = extra.clone() {
                        self.start_download(ui.ctx(), s.clone(), extra);
                    }
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{}, saved to {}",
                            describe(&s),
                            match s.mode {
                                Mode::Audio => &s.audio_dir,
                                Mode::Video => &s.video_dir,
                            }
                        ))
                        .weak(),
                    )
                    .truncate(),
                )
                .on_hover_text(s.output_dir().display().to_string());
            }
        });
        let mut open = None;
        if let Some(n) = &self.outcome {
            ui.add_space(4.0);
            notice(ui, n);
            let saved = self.items.iter().any(|i| !i.files.is_empty());
            if n.ok && saved && ui.button("Open folder").clicked() {
                open = Some(s.output_dir());
            }
        }
        if let Some(p) = open {
            self.open(&p);
        }

        ui.add_space(12.0);
        let setting_dir = match base.mode {
            Mode::Audio => base.audio_dir.clone(),
            Mode::Video => base.video_dir.clone(),
        };
        Grid::new("download-options")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label("Save as");
                ui.add_enabled_ui(!downloading && self.preset.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        // With a preset, show the mode the preset picks.
                        let mut shown = if self.preset.is_some() {
                            base.mode
                        } else {
                            self.mode
                        };
                        ui.selectable_value(&mut shown, Mode::Audio, "Music");
                        ui.selectable_value(&mut shown, Mode::Video, "Video");
                        if self.preset.is_none() {
                            self.mode = shown;
                        }
                    });
                });
                ui.end_row();

                let label = ui.label("Preset");
                ui.add_enabled_ui(!downloading, |ui| {
                    ComboBox::from_id_salt("preset")
                        .width(260.0)
                        .selected_text(self.preset.as_deref().unwrap_or("None (use my settings)"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.preset, None, "None (use my settings)");
                            for p in &presets {
                                ui.selectable_value(
                                    &mut self.preset,
                                    Some(p.name.clone()),
                                    format!("{}  ·  {}", p.name, p.description),
                                )
                                .on_hover_text(p.summary());
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                ui.end_row();

                let label = ui.label("Save to");
                ui.horizontal(|ui| {
                    ui.add_enabled(
                        !downloading,
                        TextEdit::singleline(&mut self.folder)
                            .hint_text(&setting_dir)
                            .desired_width(260.0),
                    )
                    .labelled_by(label.id)
                    .on_hover_text("Leave empty to use the folder from Settings.");
                    if ui.button("Open folder").clicked() {
                        let dir = s.output_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        self.open(&dir);
                    }
                });
                ui.end_row();
            });

        let urls = self.pending_urls();
        ui.add_space(4.0);
        CollapsingHeader::new("Advanced").show(ui, |ui| {
            ui.label("Extra yt-dlp arguments (added last, so they win):");
            ui.add_enabled(
                !downloading,
                TextEdit::singleline(&mut self.extra)
                    .hint_text("--limit-rate 2M")
                    .font(TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
            ui.hyperlink_to(
                "All yt-dlp options",
                "https://github.com/yt-dlp/yt-dlp#usage-and-options",
            );
            match &extra {
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                Ok(extra) => {
                    ui.label("Command that will run for each link:");
                    let bin = self
                        .tools
                        .ytdlp
                        .as_ref()
                        .map_or("yt-dlp".into(), |p| p.display().to_string());
                    let url = urls.first().cloned().unwrap_or("<link>".into());
                    let line = ytdlp::command_line(&bin, &s, &[url], extra);
                    let mut shown = line.as_str();
                    ui.add(
                        TextEdit::multiline(&mut shown)
                            .font(TextStyle::Monospace)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if ui.button("Copy command").clicked() {
                        ui.ctx().copy_text(line);
                    }
                }
            }
        });
    }

    /// The paste area: a hint when empty, otherwise one row per link.
    fn link_list(&mut self, ui: &mut Ui) {
        let downloading = self.downloading();
        let mut actions = Vec::new();
        let mut paste = false;
        let border = ui.visuals().weak_text_color().gamma_multiply(0.6);
        egui::Frame::group(ui.style())
            .stroke(egui::Stroke::new(1.5, border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(format!("Press {PASTE_KEYS} to add a YouTube link"))
                                .size(18.0)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(
                                "Copy a video or playlist link in your browser, then paste it \
                                 here. Add as many as you like.",
                            )
                            .weak(),
                        );
                        ui.add_space(6.0);
                        paste = ui.button("Paste link").clicked();
                        ui.add_space(24.0);
                    });
                    return;
                }
                for item in &self.items {
                    item_row(ui, item, &mut actions);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{PASTE_KEYS} adds more links")).weak());
                    paste = ui.small_button("Paste link").clicked();
                    let done: Vec<u64> = self
                        .items
                        .iter()
                        .filter(|i| matches!(i.state, State::Done))
                        .map(|i| i.id)
                        .collect();
                    if !done.is_empty() && ui.small_button("Clear finished").clicked() {
                        actions.extend(done.into_iter().map(Action::Remove));
                    }
                    if !downloading && ui.small_button("Clear all").clicked() {
                        actions.extend(self.items.iter().map(|i| Action::Remove(i.id)));
                    }
                });
            });
        if let Some(n) = &self.paste_notice {
            notice(ui, n);
        }
        if paste {
            // Arrives next frame as the same Paste event that Ctrl+V makes.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        for action in actions {
            match action {
                Action::Remove(id) => self.remove(id),
                Action::Open(dir) => self.open(&dir),
            }
        }
    }

    /// Ctrl+V anywhere in the window (except while typing in a text box) adds links.
    fn handle_paste(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let pasted: Vec<String> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        });
        for text in pasted {
            self.add_links(&text);
            self.tab = Tab::Download;
        }
    }

    /// Banners for a missing yt-dlp or ffmpeg, with what to do about it.
    fn missing_tools(&mut self, ui: &mut Ui) {
        let busy = self.busy();
        if let Some(bad) = self.tools.ytdlp_bad_path.clone() {
            banner(ui, |ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "yt-dlp wasn't found");
                ui.label(format!(
                    "Your config's ytdlp_path points to {}, which doesn't exist.",
                    bad.display()
                ));
                if ui.button("Open config file").clicked() {
                    self.open_config();
                }
            });
        } else if self.tools.ytdlp.is_none() {
            banner(ui, |ui| {
                ui.label(RichText::new("antimony needs yt-dlp to download").strong());
                ui.label("It's the free tool that does the downloading. About 35 MB, one time.");
                if self
                    .task
                    .as_ref()
                    .is_some_and(|t| t.kind == TaskKind::Install)
                {
                    bytes_bar(ui, self.bytes);
                } else if ui
                    .add_enabled(!busy, Button::new("Download yt-dlp"))
                    .clicked()
                {
                    self.start_install(ui.ctx());
                }
                if let Some(n) = &self.tool_notice {
                    notice(ui, n);
                }
            });
        }
        if self.tools.ffmpeg.is_none() {
            banner(ui, |ui| {
                ui.label(RichText::new("ffmpeg wasn't found").strong());
                ui.label("antimony uses ffmpeg to convert downloads (to mp3, add cover art, …).");
                ui.label(RichText::new(ytdlp::ffmpeg_hint()).monospace());
                if ui.button("Check again").clicked() {
                    self.reload();
                }
            });
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui) {
        let Ok(file) = &self.file else { return };
        let mut base = Settings::default();
        base.apply(&file.settings);
        let values = toml::Value::try_from(&base).expect("settings serialize");
        let file_preset = file.preset.clone();

        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Changes are saved right away to {}",
                self.config_path.display()
            ))
            .weak(),
        );
        if let Some(p) = file_preset {
            ui.label(format!(
                "Your config file also applies the preset '{p}' to every download."
            ));
        }
        ui.add_space(4.0);

        let mut changes: Vec<(&'static str, toml::Value)> = Vec::new();
        let edits = &mut self.edits;
        Grid::new("settings")
            .num_columns(2)
            .striped(true)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                for (key, label, edit) in FIELDS {
                    let key: &'static str = key;
                    let current = &values[key];
                    let label_id = ui.label(*label).id;
                    ui.horizontal(|ui| {
                        match edit {
                            Edit::Toggle => {
                                let mut on = current.as_bool().unwrap_or(false);
                                if ui.checkbox(&mut on, "").labelled_by(label_id).changed() {
                                    changes.push((key, toml::Value::Boolean(on)));
                                }
                            }
                            Edit::Choice(opts) => {
                                let opts = opts.iter().map(|s| toml::Value::String(s.to_string()));
                                combo(ui, key, label_id, current, opts.collect(), &mut changes);
                            }
                            Edit::Number(opts) => {
                                let opts = opts.iter().map(|n| toml::Value::Integer(*n));
                                combo(ui, key, label_id, current, opts.collect(), &mut changes);
                            }
                            Edit::Text | Edit::List => {
                                let list = matches!(edit, Edit::List);
                                let buf = edits.entry(key).or_insert_with(|| {
                                    if list {
                                        display(key, current)
                                    } else {
                                        current.as_str().unwrap_or("").to_string()
                                    }
                                });
                                let hint = if list {
                                    "comma-separated, e.g. en, ja"
                                } else {
                                    ""
                                };
                                let r = ui
                                    .add(
                                        TextEdit::singleline(buf)
                                            .hint_text(hint)
                                            .desired_width(240.0),
                                    )
                                    .labelled_by(label_id);
                                if r.lost_focus() {
                                    let new = if list {
                                        parse_list(buf)
                                    } else {
                                        toml::Value::String(buf.trim().to_string())
                                    };
                                    if &new != current {
                                        changes.push((key, new));
                                    }
                                }
                            }
                        }
                        if let Some(o) = compat_override(key, &base) {
                            ui.label(RichText::new(format!("compatibility mode uses {o}")).weak());
                        }
                    });
                    ui.end_row();
                }
            });

        if !changes.is_empty() {
            let layer: Vec<(&str, Option<toml::Value>)> =
                changes.into_iter().map(|(k, v)| (k, Some(v))).collect();
            self.settings_notice = Some(match config::set_values(&self.config_path, &layer) {
                Ok(()) => Notice::ok("Saved."),
                Err(e) => Notice::from_error(&e),
            });
            self.after_settings_change();
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Edit config file (advanced options, presets)")
                .clicked()
            {
                self.open_config();
            }
            if ui.button("Reload").clicked() {
                self.reload();
                self.settings_notice = Some(Notice::ok("Reloaded."));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if self.confirm_reset {
                ui.label("Reset all settings to defaults? Your presets are kept.");
                if ui.button("Reset").clicked() {
                    let all: Vec<_> = Settings::KEYS.iter().map(|k| (*k, None)).collect();
                    self.settings_notice =
                        Some(match config::set_values(&self.config_path, &all) {
                            Ok(()) => Notice::ok("Settings reset to defaults."),
                            Err(e) => Notice::from_error(&e),
                        });
                    self.confirm_reset = false;
                    self.after_settings_change();
                }
                if ui.button("Keep my settings").clicked() {
                    self.confirm_reset = false;
                }
            } else if ui.button("Reset everything to defaults").clicked() {
                self.confirm_reset = true;
            }
        });
        if let Some(n) = &self.settings_notice {
            ui.add_space(4.0);
            notice(ui, n);
        }
    }

    fn after_settings_change(&mut self) {
        let old_default = self.base_settings().ok().map(|s| s.mode);
        self.reload();
        // Keep the Download tab's Music/Video choice in step with "Default download".
        if let Ok(s) = self.base_settings() {
            if old_default != Some(s.mode) {
                self.mode = s.mode;
            }
        }
    }

    fn tools_tab(&mut self, ui: &mut Ui) {
        let busy = self.busy();
        ui.add_space(6.0);
        Grid::new("tools")
            .num_columns(2)
            .spacing([16.0, 10.0])
            .show(ui, |ui| {
                ui.label(RichText::new("yt-dlp").strong());
                ui.vertical(|ui| {
                    match &self.tools.ytdlp {
                        Some(p) => {
                            ui.label(p.display().to_string());
                            ui.label(RichText::new(self.tools.ytdlp_source).weak());
                        }
                        None => {
                            ui.label("Not installed.");
                        }
                    }
                    let installing = self
                        .task
                        .as_ref()
                        .is_some_and(|t| t.kind == TaskKind::Install);
                    let updating = self
                        .task
                        .as_ref()
                        .is_some_and(|t| t.kind == TaskKind::Update);
                    if installing {
                        bytes_bar(ui, self.bytes);
                    } else if updating {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Updating…");
                        });
                    } else {
                        let label = if self.tools.ytdlp.is_some() {
                            "Update yt-dlp"
                        } else {
                            "Download yt-dlp"
                        };
                        let r = ui
                            .add_enabled(!busy, Button::new(label))
                            .on_hover_text(
                                "YouTube changes often. If downloads break, update first.",
                            )
                            .on_disabled_hover_text("Wait for the download to finish.");
                        if r.clicked() {
                            self.start_update(ui.ctx());
                        }
                    }
                    if let Some(n) = &self.tool_notice {
                        notice(ui, n);
                    }
                });
                ui.end_row();

                ui.label(RichText::new("ffmpeg").strong());
                ui.vertical(|ui| {
                    match &self.tools.ffmpeg {
                        Some(p) => {
                            ui.label(p.display().to_string());
                        }
                        None => {
                            ui.colored_label(ui.visuals().warn_fg_color, "Not found.");
                            ui.label(RichText::new(ytdlp::ffmpeg_hint()).monospace());
                        }
                    }
                    if ui.button("Check again").clicked() {
                        self.reload();
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Config file").strong());
                ui.vertical(|ui| {
                    ui.label(self.config_path.display().to_string());
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() {
                            self.open_config();
                        }
                        if ui.button("Show folder").clicked() {
                            if let Some(dir) = self.config_path.parent().map(Path::to_path_buf) {
                                let _ = std::fs::create_dir_all(&dir);
                                self.open(&dir);
                            }
                        }
                    });
                    if let Some(n) = &self.settings_notice {
                        notice(ui, n);
                    }
                });
                ui.end_row();
            });
        ui.add_space(16.0);
        ui.separator();
        ui.label(
            RichText::new(format!(
                "antimony {}, built on yt-dlp and ffmpeg. The command-line tool `antimony` uses \
                 the same settings. Only download content you have the right to download.",
                env!("CARGO_PKG_VERSION")
            ))
            .weak(),
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.handle_paste(&ctx);
        egui::Panel::top("header").show(ui, |ui| self.header(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.config_problem(ui);
                    match self.tab {
                        Tab::Download => self.download_tab(ui),
                        Tab::Settings => self.settings_tab(ui),
                        Tab::Tools => self.tools_tab(ui),
                    }
                });
        });
    }
}

// --- Item updates ------------------------------------------------------------------

fn on_event(item: &mut Item, e: Event) {
    match e {
        Event::Progress {
            downloaded,
            total,
            speed,
            ..
        } => {
            item.state = State::Active(Some(Current {
                downloaded,
                total,
                speed,
                converting: false,
            }))
        }
        Event::Converting => {
            if let State::Active(Some(c)) = &mut item.state {
                c.converting = true;
            }
        }
        Event::Done(f) => {
            item.files.push(f);
            item.state = State::Active(None);
        }
        Event::Error(m) => item.errors.push(ytdlp::friendly_error(&m)),
    }
}

fn on_item_finished(item: &mut Item, result: antimony::error::Result<()>) {
    item.state = match result {
        Ok(()) => State::Done,
        Err(e) if e.kind == Kind::Cancelled => State::Stopped,
        // A playlist where some videos failed: say how many made it.
        Err(e) if e.kind == Kind::Partial => State::Failed(format!(
            "{} saved, {} failed: {}",
            item.files.len(),
            item.errors.len(),
            item.errors.first().map_or("", String::as_str)
        )),
        Err(e) => State::Failed(item.errors.first().cloned().unwrap_or(e.msg)),
    };
}

// --- The list's rows ------------------------------------------------------------------

fn item_row(ui: &mut Ui, item: &Item, actions: &mut Vec<Action>) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                thumbnail(ui, item);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        actions.push(Action::Remove(item.id));
                    }
                    let folder = item
                        .files
                        .last()
                        .and_then(|f| Path::new(&f.path).parent())
                        .filter(|_| matches!(item.state, State::Done));
                    if let Some(dir) = folder {
                        if ui.small_button("Show in folder").clicked() {
                            actions.push(Action::Open(dir.to_path_buf()));
                        }
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.add(egui::Label::new(RichText::new(item.title()).strong()).truncate())
                            .on_hover_text(&item.url);
                        item_detail(ui, item);
                    });
                });
            });
        });
    ui.add_space(4.0);
}

/// Size of the thumbnail slot in each row (points, 16:9).
const THUMB: egui::Vec2 = egui::vec2(96.0, 54.0);

/// The item's thumbnail (a plain tile until it arrives), with its status on top: a
/// spinner while downloading, a check mark when done, a cross when it failed.
fn thumbnail(ui: &mut Ui, item: &Item) {
    let (rect, _) = ui.allocate_exact_size(THUMB, egui::Sense::hover());
    let radius = egui::CornerRadius::same(4);
    ui.painter()
        .rect_filled(rect, radius, ui.visuals().extreme_bg_color);
    if let Some(texture) = &item.thumbnail {
        let image = egui::Image::from_texture(texture)
            .fit_to_exact_size(THUMB)
            .corner_radius(radius);
        ui.put(rect, image);
    }
    let failed = matches!(item.state, State::Failed(_))
        || (matches!(item.state, State::Queued) && matches!(item.preview, Preview::Failed(_)));
    match &item.state {
        State::Active(_) => {
            ui.painter()
                .rect_filled(rect, radius, Color32::from_black_alpha(140));
            ui.put(rect, egui::Spinner::new().size(20.0).color(Color32::WHITE));
        }
        State::Done => badge(ui, rect, GREEN, true),
        _ if failed => badge(ui, rect, ui.visuals().error_fg_color, false),
        _ => {}
    }
}

/// A round check-mark or cross badge in the bottom-right corner of `rect`.
fn badge(ui: &mut Ui, rect: egui::Rect, color: Color32, ok: bool) {
    let r = 9.0;
    let center = rect.right_bottom() - egui::vec2(r + 3.0, r + 3.0);
    let painter = ui.painter();
    painter.circle_filled(center, r, color);
    let mark = egui::Rect::from_center_size(center, egui::vec2(r, r));
    paint_mark(painter, mark, Color32::WHITE, ok);
}

/// The line under an item's title: what it is, or how its download is going.
fn item_detail(ui: &mut Ui, item: &Item) {
    let weak = |text: &str| RichText::new(text).weak();
    let error = ui.visuals().error_fg_color;
    let playlist = match &item.preview {
        Preview::Ready(info) => info.playlist_count,
        _ => None,
    };
    match &item.state {
        State::Active(Some(c)) if c.converting => {
            ui.label(weak("Converting…"));
        }
        State::Active(Some(c)) => {
            let frac = match (c.downloaded, c.total) {
                (Some(d), Some(t)) if t > 0 => d as f32 / t as f32,
                _ => 0.0,
            };
            ui.add(
                ProgressBar::new(frac)
                    .desired_height(6.0)
                    .desired_width(ui.available_width().min(360.0))
                    .fill(ACCENT),
            );
            let mut info = String::new();
            if let Some(n) = playlist {
                info += &format!("Video {} of {n}  ·  ", item.files.len() + 1);
            }
            if let Some(d) = c.downloaded {
                info += &fmt_bytes(d);
                if let Some(t) = c.total {
                    info += &format!(" of {}", fmt_bytes(t));
                }
            }
            if let Some(sp) = c.speed {
                info += &format!("  ·  {}/s", fmt_bytes(sp as u64));
            }
            ui.label(weak(&info));
        }
        State::Active(None) => {
            ui.label(weak(if item.files.is_empty() {
                "Starting…"
            } else {
                "Next video…"
            }));
        }
        State::Done => {
            let text = match item.files.len() {
                0 => "Already downloaded".to_string(),
                1 => "Saved".to_string(),
                n => format!("{n} files saved"),
            };
            ui.colored_label(GREEN, text)
                .on_hover_text(item.files.last().map_or("", |f| f.path.as_str()));
        }
        State::Failed(m) => {
            ui.colored_label(error, m);
        }
        State::Stopped => {
            ui.label(weak("Stopped. Download again to finish it."));
        }
        State::Queued => match &item.preview {
            Preview::Waiting => {
                ui.label(weak("The title appears once yt-dlp is installed."));
            }
            Preview::Loading => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(weak("Getting the title…"));
                });
            }
            Preview::Ready(info) => {
                ui.label(weak(&subtitle(info)));
            }
            Preview::Failed(m) => {
                ui.colored_label(error, format!("Can't read this link: {m}"));
            }
        },
    }
}

/// "Channel  ·  3:32" or "Playlist, 24 videos  ·  Channel".
fn subtitle(info: &Info) -> String {
    let mut parts = Vec::new();
    if let Some(n) = info.playlist_count {
        parts.push(format!(
            "Playlist, {n} video{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    parts.extend(info.uploader.clone());
    parts.extend(info.duration.clone());
    parts.join("  ·  ")
}

/// A round "remove" button with a drawn cross (the bundled font has no ✕).
fn close_button(ui: &mut Ui) -> egui::Response {
    let size = 22.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, "Remove")
    });
    let visuals = ui.visuals();
    let painter = ui.painter();
    if response.hovered() {
        painter.circle_filled(rect.center(), size / 2.0, visuals.widgets.hovered.bg_fill);
    }
    let color = if response.hovered() {
        visuals.strong_text_color()
    } else {
        visuals.weak_text_color()
    };
    let r = rect.shrink(size * 0.33);
    let stroke = egui::Stroke::new(1.6, color);
    painter.line_segment([r.left_top(), r.right_bottom()], stroke);
    painter.line_segment([r.right_top(), r.left_bottom()], stroke);
    response.on_hover_text("Remove from the list")
}

// --- Small widgets ----------------------------------------------------------------

fn banner(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(6.0);
}

/// Draw a check mark (or a cross) inside `r`; the bundled font has neither glyph.
fn paint_mark(painter: &egui::Painter, r: egui::Rect, color: Color32, ok: bool) {
    let p = |x: f32, y: f32| r.min + egui::vec2(x * r.width(), y * r.height());
    let stroke = egui::Stroke::new(2.0, color);
    if ok {
        painter.line_segment([p(0.0, 0.55), p(0.38, 0.9)], stroke);
        painter.line_segment([p(0.38, 0.9), p(1.0, 0.1)], stroke);
    } else {
        painter.line_segment([p(0.1, 0.1), p(0.9, 0.9)], stroke);
        painter.line_segment([p(0.9, 0.1), p(0.1, 0.9)], stroke);
    }
}

fn notice(ui: &mut Ui, n: &Notice) {
    let color = if n.ok {
        GREEN
    } else {
        ui.visuals().error_fg_color
    };
    ui.label(RichText::new(&n.msg).color(color));
    if let Some(h) = &n.hint {
        ui.label(RichText::new(h).weak());
    }
}

fn bytes_bar(ui: &mut Ui, bytes: Option<(u64, Option<u64>)>) {
    let (done, total) = bytes.unwrap_or((0, None));
    let frac = total
        .filter(|t| *t > 0)
        .map_or(0.0, |t| done as f32 / t as f32);
    ui.add(ProgressBar::new(frac).fill(ACCENT).text(match total {
        Some(t) => format!("{} of {}", fmt_bytes(done), fmt_bytes(t)),
        None => fmt_bytes(done),
    }));
}

fn combo(
    ui: &mut Ui,
    key: &'static str,
    label: egui::Id,
    current: &toml::Value,
    options: Vec<toml::Value>,
    changes: &mut Vec<(&'static str, toml::Value)>,
) {
    let mut selected = current.clone();
    ComboBox::from_id_salt(key)
        .width(160.0)
        .selected_text(display(key, current))
        .show_ui(ui, |ui| {
            for o in &options {
                ui.selectable_value(&mut selected, o.clone(), display(key, o));
            }
        })
        .response
        .labelled_by(label);
    if &selected != current {
        changes.push((key, selected));
    }
}

fn fmt_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// Open a file or folder with the desktop's default app.
fn open_path(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait()); // reap it
    Ok(())
}

/// Split extra arguments like a shell would: spaces separate, quotes group.
fn split_args(s: &str) -> Result<Vec<String>, String> {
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

    /// Drive the real window headlessly against a fake yt-dlp that prints what antimony
    /// asks for (JSON for `-J` lookups, `antimony-*` lines for downloads), so no network
    /// or display is needed.
    #[cfg(unix)]
    mod window {
        use super::super::*;
        use egui_kittest::kittest::Queryable;
        use egui_kittest::Harness;
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        /// Answers lookups with "Title of <id>"; downloads print progress and a finished file.
        const WORKS: &str = r#"
for a; do last="$a"; done
id="${last##*/}"
case " $* " in
  *" -J "*) printf '{"title":"Title of %s","channel":"Chan","duration":61}\n' "$id" ;;
  *) printf 'antimony-progress:downloading|500|1000|NA|250.0|Title of %s\n' "$id"
     printf 'antimony-done:%s\037%s\037/m/%s.mp3\037Title of %s\n' "$id" "$last" "$id" "$id" ;;
esac
"#;

        /// Lookups work, but the download fails like an unavailable video.
        const FAILS: &str = r#"
case " $* " in
  *" -J "*) printf '{"title":"Gone"}\n' ;;
  *) echo 'ERROR: [youtube] id1: Video unavailable' >&2; exit 1 ;;
esac
"#;

        struct Fixture {
            dir: PathBuf,
            config: PathBuf,
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        fn setup(name: &str, script_body: &str) -> Fixture {
            let dir =
                std::env::temp_dir().join(format!("antimony-gui-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let script = dir.join("fake-yt-dlp");
            std::fs::write(&script, format!("#!/bin/sh\n{script_body}")).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let config = dir.join("config.toml");
            std::fs::write(
                &config,
                format!(
                    "ytdlp_path = {s:?}\nffmpeg_path = {s:?}\naudio_dir = {d:?}\n",
                    s = script.display().to_string(),
                    d = dir.display().to_string()
                ),
            )
            .unwrap();
            Fixture { dir, config }
        }

        fn window(f: &Fixture) -> Harness<'static, App> {
            let config = f.config.clone();
            let mut h = Harness::new_eframe(move |cc| App::new(cc, Some(config), vec![]));
            h.run_steps(2);
            h
        }

        fn paste(h: &mut Harness<'static, App>, text: &str) {
            h.event(egui::Event::Paste(text.into()));
            h.run_steps(2);
        }

        /// Step the window until `done` holds (background threads need real time).
        fn wait(h: &mut Harness<'static, App>, what: &str, done: impl Fn(&App) -> bool) {
            let start = Instant::now();
            while !done(h.state()) {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "timed out: {what}"
                );
                std::thread::sleep(Duration::from_millis(20));
                h.step();
            }
            h.run_steps(2);
        }

        /// The Download button (the Download tab has the same label and comes first).
        fn download_button<'h>(h: &'h Harness<'static, App>) -> egui_kittest::Node<'h> {
            h.query_all_by_label("Download")
                .last()
                .expect("download button")
        }

        fn previews_ready(app: &App) -> bool {
            app.items
                .iter()
                .all(|i| matches!(i.preview, Preview::Ready(_)))
        }

        #[test]
        fn paste_adds_links_with_titles_and_skips_duplicates() {
            let f = setup("paste", WORKS);
            let mut h = window(&f);
            h.get_by_label(&format!("Press {PASTE_KEYS} to add a YouTube link"));

            paste(
                &mut h,
                "https://youtu.be/a\nnot a link https://youtu.be/b https://youtu.be/a",
            );
            assert_eq!(h.state().items.len(), 2);
            wait(&mut h, "titles", previews_ready);
            h.get_by_label("Title of a");
            h.get_by_label("Title of b");
            assert_eq!(h.query_all_by_label("Chan  ·  1:01").count(), 2);
            h.get_by_label("Download all (2)");

            paste(&mut h, "https://youtu.be/b");
            assert_eq!(h.state().items.len(), 2);
            h.get_by_label("That's already in the list.");

            paste(&mut h, "just some words");
            assert_eq!(h.state().items.len(), 2);
            h.get_by_label("There's no YouTube link in what you pasted.");
        }

        /// Serve one PNG over HTTP on localhost (a stand-in for YouTube's image server).
        fn image_server() -> String {
            use std::io::{Read, Write};
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(32, 18, image::Rgba([200, 30, 30, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/thumb.png", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut conn in listener.incoming().flatten() {
                    let mut buf = [0; 4096];
                    let _ = conn.read(&mut buf);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        png.len()
                    );
                    let _ = conn.write_all(head.as_bytes());
                    let _ = conn.write_all(&png);
                }
            });
            url
        }

        #[test]
        fn thumbnails_show_up_after_the_title() {
            let url = image_server();
            let script = format!(
                "printf '{{\"title\":\"Pic\",\"thumbnails\":[{{\"url\":\"{url}\",\"width\":320}}]}}\\n'\n"
            );
            let f = setup("thumb", &script);
            let mut h = window(&f);
            paste(&mut h, "https://youtu.be/a");
            wait(&mut h, "thumbnail", |app| app.items[0].thumbnail.is_some());
            let texture = h.state().items[0].thumbnail.clone().unwrap();
            assert_eq!(texture.size(), [32, 18]);
            h.get_by_label("Pic");
        }

        #[test]
        fn no_thumbnails_through_a_proxy() {
            let url = image_server();
            let script = format!("printf '{{\"title\":\"Pic\",\"thumbnail\":\"{url}\"}}\\n'\n");
            let f = setup("proxy", &script);
            let mut config = std::fs::read_to_string(&f.config).unwrap();
            config += "extra_args = [\"--proxy\", \"socks5://127.0.0.1:9\"]\n";
            std::fs::write(&f.config, config).unwrap();
            let mut h = window(&f);
            paste(&mut h, "https://youtu.be/a");
            wait(&mut h, "title", previews_ready);
            std::thread::sleep(Duration::from_millis(300));
            h.run_steps(3);
            assert!(h.state().items[0].thumbnail.is_none());
        }

        #[test]
        fn remove_button_takes_a_link_off_the_list() {
            let f = setup("remove", WORKS);
            let mut h = window(&f);
            paste(&mut h, "https://youtu.be/a https://youtu.be/b");
            h.query_all_by_label("Remove").next().unwrap().click();
            h.run_steps(2);
            let urls: Vec<_> = h.state().items.iter().map(|i| i.url.clone()).collect();
            assert_eq!(urls, ["https://youtu.be/b"]);
            // The tab and the button: the button now says "Download", not "Download all".
            assert_eq!(h.query_all_by_label("Download").count(), 2);
        }

        #[test]
        fn download_all_gets_every_link() {
            let f = setup("all", WORKS);
            let mut h = window(&f);
            paste(
                &mut h,
                "https://youtu.be/a https://youtu.be/b https://youtu.be/c",
            );
            wait(&mut h, "titles", previews_ready);
            h.get_by_label("Download all (3)").click();
            h.step();
            assert!(h.state().downloading(), "download should have started");
            wait(&mut h, "downloads", |app| !app.busy());

            let app = h.state();
            assert!(app.items.iter().all(|i| matches!(i.state, State::Done)));
            let paths: Vec<_> = app.items.iter().map(|i| i.files[0].path.clone()).collect();
            assert_eq!(paths, ["/m/a.mp3", "/m/b.mp3", "/m/c.mp3"]);
            h.get_by_label("All done: 3 files saved.");
            assert_eq!(h.query_all_by_label("Show in folder").count(), 3);
            assert!(h.query_by_label("Download all (3)").is_none());
        }

        #[test]
        fn removing_the_downloading_link_moves_on_to_the_next() {
            // "slow" never finishes on its own; "b" downloads normally.
            let slow = WORKS.replace(
                "  *) printf 'antimony-progress",
                "  *) [ \"$id\" = slow ] && exec sleep 30\n     printf 'antimony-progress",
            );
            let f = setup("skip", &slow);
            let mut h = window(&f);
            paste(&mut h, "https://youtu.be/slow https://youtu.be/b");
            wait(&mut h, "titles", previews_ready);
            h.get_by_label("Download all (2)").click();
            h.step();
            wait(&mut h, "slow link to start", |app| {
                matches!(app.items[0].state, State::Active(_))
            });
            h.query_all_by_label("Remove").next().unwrap().click();
            h.step();
            wait(&mut h, "queue to finish", |app| !app.busy());

            let app = h.state();
            assert_eq!(app.items.len(), 1);
            assert_eq!(app.items[0].url, "https://youtu.be/b");
            assert!(matches!(app.items[0].state, State::Done));
            h.get_by_label("All done: 1 file saved.");
        }

        #[test]
        fn failed_download_says_why_and_can_be_retried() {
            let f = setup("fail", FAILS);
            let mut h = window(&f);
            paste(&mut h, "https://youtu.be/id1");
            wait(&mut h, "title", previews_ready);
            download_button(&h).click();
            h.step();
            wait(&mut h, "download", |app| !app.busy());

            let app = h.state();
            assert!(matches!(&app.items[0].state, State::Failed(m) if m == "Video unavailable"));
            let outcome = app.outcome.as_ref().unwrap();
            assert!(!outcome.ok && outcome.hint.as_ref().unwrap().contains("Tools tab"));
            h.get_by_label("Video unavailable");
            h.get_by_label("0 finished, 1 failed.");
            // Failed links stay in the list and download again on the next click.
            assert_eq!(h.state().pending_urls(), ["https://youtu.be/id1"]);
        }

        #[test]
        fn settings_tab_saves_to_the_config_file() {
            let f = setup("settings", "exit 0\n");
            let mut h = window(&f);
            h.get_by_label("Settings").click();
            h.run_steps(2);
            h.get_by_label("Compatibility mode (picky speakers, car stereos)");
            // The first checkbox is "Compatibility mode".
            let checkbox = h
                .query_all_by_role(egui::accesskit::Role::CheckBox)
                .next()
                .unwrap();
            checkbox.click();
            h.run_steps(2);
            let text = std::fs::read_to_string(&f.config).unwrap();
            assert!(text.contains("compatibility_mode = true"), "{text}");
            assert!(text.contains("audio_dir"), "existing settings are kept");
            h.get_by_label("compatibility mode uses mp3");
        }
    }

    #[test]
    fn formats_bytes() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1_500_000), "1.5 MB");
    }
}
