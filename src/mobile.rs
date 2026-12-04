//! The library as the Android app (`android/`) sees it: one entry point, [`call`], that
//! takes a method name and JSON arguments and returns JSON. The JNI glue in
//! `android/rust/` only passes strings through, so everything here is plain Rust that the
//! offline tests below cover.
//!
//! The app runs yt-dlp itself (a build with Python and ffmpeg bundled), but every decision
//! about *what* to run comes from here: settings, presets, `settings_args`, progress
//! parsing and error messages, the same code the CLI and the desktop window use.
//!
//! Every reply is a JSON object. Failures are `{"error": {"msg", "hint", "code"}}`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::config::{self, Mode, Partial, Settings};
use crate::error::{Error, Kind, Result};
use crate::fields::{self, Edit, FIELDS};
use crate::presets;
use crate::ytdlp;

/// Run one method. Never panics on bad input: unknown methods and malformed arguments come
/// back as errors.
pub fn call(method: &str, args: &str) -> String {
    let args: Value = serde_json::from_str(args).unwrap_or(Value::Null);
    match dispatch(method, args) {
        Ok(v) => v.to_string(),
        Err(e) => error_json(&e).to_string(),
    }
}

fn dispatch(method: &str, args: Value) -> Result<Value> {
    match method {
        "version" => Ok(json!({ "version": env!("CARGO_PKG_VERSION") })),
        "prepare" => prepare(&arg::<PathArgs>(args)?.config),
        "state" => state(&arg::<PathArgs>(args)?.config),
        "set" => {
            let a: SetArgs = arg(args)?;
            set(&a.config, &a.key, a.value.as_deref())
        }
        "reset" => reset(&arg::<PathArgs>(args)?.config),
        "check_config" => {
            config::parse(&arg::<TextArgs>(args)?.text, "the config file")?;
            Ok(json!({}))
        }
        "example_config" => Ok(json!({ "text": config::EXAMPLE_CONFIG })),
        "find_links" => Ok(json!({ "links": ytdlp::find_links(&arg::<TextArgs>(args)?.text) })),
        "plan" => plan(&arg(args)?),
        "lookup_args" => lookup_args(&arg(args)?),
        "lookup_result" => {
            let a: LookupResult = arg(args)?;
            lookup_result(a.ok, &a.stdout, &a.stderr)
        }
        "parse_line" => Ok(json!({ "event": ytdlp::parse_line(&arg::<LineArgs>(args)?.line) })),
        "outcome" => {
            let a: OutcomeArgs = arg(args)?;
            outcome(a.cancelled, a.failed, a.done, a.errors)
        }
        _ => Err(Error::new(
            Kind::Usage,
            format!("Unknown method '{method}'."),
            None,
        )),
    }
}

fn arg<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| Error::usage(format!("Bad arguments: {e}")))
}

fn error_json(e: &Error) -> Value {
    json!({ "error": { "msg": e.msg, "hint": e.hint, "code": e.exit_code() } })
}

#[derive(Deserialize)]
struct PathArgs {
    config: PathBuf,
}

#[derive(Deserialize)]
struct TextArgs {
    text: String,
}

#[derive(Deserialize)]
struct LineArgs {
    line: String,
}

#[derive(Deserialize)]
struct SetArgs {
    config: PathBuf,
    key: String,
    /// The value as typed (see `fields::parse_input`); `None` removes the setting.
    value: Option<String>,
}

#[derive(Deserialize)]
struct LookupResult {
    ok: bool,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    stderr: String,
}

#[derive(Deserialize)]
struct OutcomeArgs {
    #[serde(default)]
    cancelled: bool,
    /// yt-dlp exited with an error.
    failed: bool,
    /// Files finished.
    done: usize,
    /// yt-dlp's `ERROR:` lines, newest last.
    #[serde(default)]
    errors: Vec<String>,
}

/// What a download is made from: the config file plus the choices on the Download screen.
#[derive(Deserialize)]
pub struct Choice {
    pub config: PathBuf,
    /// A preset name, or none for "use my settings".
    #[serde(default)]
    pub preset: Option<String>,
    /// "audio" or "video". Only used without a preset, whose own mode wins.
    #[serde(default)]
    pub mode: Option<String>,
    /// Extra yt-dlp arguments typed on the Download screen (split like a shell).
    #[serde(default)]
    pub extra: String,
    /// Where yt-dlp writes files before the app copies them to shared storage.
    #[serde(default)]
    pub staging: PathBuf,
    /// What `~` means: the app's private storage.
    #[serde(default)]
    pub home: PathBuf,
}

/// Create the config file from the commented example if there isn't one yet, so the
/// "Edit config file" screen has something to show.
fn prepare(path: &Path) -> Result<Value> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, config::EXAMPLE_CONFIG)?;
    }
    Ok(json!({}))
}

/// Everything the Settings and Download screens show. A broken config file is reported in
/// `config_error` (with defaults shown) rather than failing, so the app can still open.
fn state(path: &Path) -> Result<Value> {
    let (file, config_error) = match config::load(Some(path)) {
        Ok(f) => (f, None),
        Err(e) => (
            config::ConfigFile::default(),
            Some(error_json(&e)["error"].clone()),
        ),
    };
    let base = config::resolve(&file, None, &Partial::default()).unwrap_or_default();
    let values = toml::Value::try_from(&base).expect("settings serialize");
    let fields: Vec<Value> = FIELDS
        .iter()
        .map(|(key, label, edit)| {
            let current = &values[*key];
            let (kind, choices): (&str, Vec<Value>) = match edit {
                Edit::Choice(opts) => (
                    "choice",
                    opts.iter()
                        .map(|o| {
                            let v = toml::Value::String(o.to_string());
                            json!({ "value": o, "label": shown(key, &v) })
                        })
                        .collect(),
                ),
                Edit::Number(opts) => (
                    "choice",
                    opts.iter()
                        .map(|n| {
                            let v = toml::Value::Integer(*n);
                            json!({ "value": n.to_string(), "label": shown(key, &v) })
                        })
                        .collect(),
                ),
                Edit::Toggle => ("toggle", Vec::new()),
                Edit::Text => ("text", Vec::new()),
                Edit::List => ("list", Vec::new()),
            };
            json!({
                "key": key,
                "label": label,
                "kind": kind,
                "choices": choices,
                "value": input_text(current),
                "display": shown(key, current),
                "override": fields::compat_override(key, &base),
            })
        })
        .collect();
    let presets: Vec<Value> = presets::all(&file.presets)
        .iter()
        .map(|p| json!({ "name": p.name, "description": p.description, "summary": p.summary() }))
        .collect();
    Ok(json!({
        "config_error": config_error,
        "fields": fields,
        "presets": presets,
        "mode": base.mode.as_str(),
        "file_preset": file.preset,
    }))
}

/// A value as shown in the app: like the other front ends, except that the download mode
/// uses the words of the Music/Video switch.
fn shown(key: &str, v: &toml::Value) -> String {
    match (key, v.as_str()) {
        ("mode", Some("audio")) => "Music".into(),
        ("mode", Some("video")) => "Video".into(),
        _ => fields::display(key, v),
    }
}

/// A value as it appears in a text box: `on`/`off` become `true`/`false`, lists are
/// comma-separated.
fn input_text(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Array(_) => fields::display("", v),
        other => other.to_string(),
    }
}

fn set(path: &Path, key: &str, value: Option<&str>) -> Result<Value> {
    let value = match value {
        None => None,
        Some(text) => Some(fields::parse_input(key, text).ok_or_else(|| {
            Error::config(format!("'{text}' isn't a valid value for {key}."), None)
        })?),
    };
    config::set_values(path, &[(key, value)])?;
    Ok(json!({}))
}

/// "Reset everything to defaults": remove every top-level setting, keeping presets.
fn reset(path: &Path) -> Result<Value> {
    let changes: Vec<(&str, Option<toml::Value>)> = Settings::KEYS
        .iter()
        .chain(["preset"].iter())
        .map(|k| (*k, None))
        .collect();
    config::set_values(path, &changes)?;
    Ok(json!({}))
}

/// The settings a download uses: config file, then preset, then the Music/Video choice.
fn settings(c: &Choice) -> Result<Settings> {
    let file = config::load(Some(&c.config))?;
    let mut cli = Partial::default();
    if c.preset.is_none() {
        cli.mode = c.mode.as_deref().and_then(Mode::parse);
    }
    let preset = c.preset.as_deref();
    // `None` means "my settings", so the file's own `preset = "..."` still applies then.
    config::resolve(&file, preset, &cli)
}

/// Everything needed to start one download: yt-dlp's arguments (ending in `--`; the link
/// goes after them), where the files should end up, and text to show.
fn plan(c: &Choice) -> Result<Value> {
    let mut s = settings(c)?;
    let extra = ytdlp::split_args(&c.extra).map_err(Error::usage)?;
    let dest = shared_dir(
        match s.mode {
            Mode::Audio => &s.audio_dir,
            Mode::Video => &s.video_dir,
        },
        s.mode,
    );
    let description = fields::describe(&s);
    // yt-dlp writes into the staging folder; the app moves each finished file to `dest`.
    s.audio_dir = c.staging.to_string_lossy().into_owned();
    s.video_dir = s.audio_dir.clone();
    // The app bundles its own yt-dlp and ffmpeg.
    s.ytdlp_path.clear();
    s.ffmpeg_path.clear();
    if !s.archive_file.is_empty() {
        s.archive_file = config::expand_with(&s.archive_file, Some(&c.home))
            .to_string_lossy()
            .into_owned();
    }
    let mut args = ytdlp::ui_args();
    args.extend(ytdlp::settings_args(&s));
    args.extend(extra.iter().cloned());
    args.push("--".into());
    Ok(json!({
        "args": args,
        "mode": s.mode.as_str(),
        "dest": dest,
        "description": description,
        "overwrite": s.overwrite,
        "command": ytdlp::command_line("yt-dlp", &s, &["<link>".into()], &extra),
    }))
}

fn lookup_args(c: &Choice) -> Result<Value> {
    let s = settings(c)?;
    Ok(json!({
        "args": ytdlp::lookup_args(&s),
        // Thumbnails are fetched by the app, not yt-dlp, so they'd skip a proxy.
        "thumbnails": !s.extra_args.iter().any(|a| a.starts_with("--proxy")),
    }))
}

fn lookup_result(ok: bool, stdout: &str, stderr: &str) -> Result<Value> {
    if !ok {
        return Err(ytdlp::lookup_error(stderr));
    }
    let info = ytdlp::parse_info(stdout).ok_or_else(|| {
        Error::new(
            Kind::Generic,
            "yt-dlp gave an answer antimony didn't understand.",
            None,
        )
    })?;
    Ok(json!({ "info": info }))
}

/// The message for a finished run, with hints that make sense in the app.
fn outcome(cancelled: bool, failed: bool, done: usize, errors: Vec<String>) -> Result<Value> {
    if !failed && !cancelled {
        return Ok(json!({ "done": done }));
    }
    let mut e = ytdlp::outcome(cancelled, done).unwrap_err();
    let last = errors.last().map(|m| ytdlp::friendly_error(m));
    match e.kind {
        Kind::Download => {
            if let Some(m) = last {
                e.msg = m;
            }
            e.hint = Some(
                "Check the link. If it worked before, YouTube may have changed something: \
                 update yt-dlp on the Tools tab."
                    .into(),
            );
        }
        Kind::Partial => {
            e.hint = last.map(|m| format!("Last error: {m}"));
        }
        _ => {}
    }
    Err(e)
}

/// Shared-storage folders an app may save media into (Android's standard directories).
const SHARED_DIRS: &[&str] = &[
    "Alarms",
    "Audiobooks",
    "DCIM",
    "Documents",
    "Download",
    "Movies",
    "Music",
    "Notifications",
    "Pictures",
    "Podcasts",
    "Recordings",
    "Ringtones",
];

/// Turn a folder setting such as `~/Music` into a folder in Android's shared storage,
/// relative to its root (`Music`). Android only lets apps save into its standard folders,
/// so `~/Videos` becomes `Movies` and anything else goes inside `Music` or `Movies`.
pub fn shared_dir(setting: &str, mode: Mode) -> String {
    let mut p = setting.trim().replace('\\', "/");
    for prefix in ["~/", "~", "/storage/emulated/0/", "/sdcard/"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = rest.to_string();
            break;
        }
    }
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    let default = match mode {
        Mode::Audio => "Music",
        Mode::Video => "Movies",
    };
    let Some((first, rest)) = parts.split_first() else {
        return default.into();
    };
    let top = match SHARED_DIRS.iter().find(|d| d.eq_ignore_ascii_case(first)) {
        Some(d) => d.to_string(),
        None if first.eq_ignore_ascii_case("Videos") => "Movies".into(),
        None if first.eq_ignore_ascii_case("Downloads") => "Download".into(),
        None => {
            return std::iter::once(default)
                .chain(parts)
                .collect::<Vec<_>>()
                .join("/")
        }
    };
    std::iter::once(top.as_str())
        .chain(rest.iter().copied())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str, text: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("antimony-mobile-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn call_json(method: &str, args: Value) -> Value {
        serde_json::from_str(&call(method, &args.to_string())).unwrap()
    }

    #[test]
    fn shared_dirs() {
        assert_eq!(shared_dir("~/Music", Mode::Audio), "Music");
        assert_eq!(shared_dir("~/Videos", Mode::Video), "Movies");
        assert_eq!(shared_dir("~/videos/yt", Mode::Video), "Movies/yt");
        assert_eq!(shared_dir("~/Podcasts", Mode::Audio), "Podcasts");
        assert_eq!(shared_dir("~/Lossless", Mode::Audio), "Music/Lossless");
        assert_eq!(shared_dir("/sdcard/Download/x", Mode::Video), "Download/x");
        assert_eq!(shared_dir("", Mode::Video), "Movies");
        assert_eq!(shared_dir("~/../..", Mode::Audio), "Music");
    }

    #[test]
    fn errors_are_json() {
        let v = call_json("nope", json!({}));
        assert_eq!(v["error"]["code"], 2);
        let v: Value = serde_json::from_str(&call("plan", "not json")).unwrap();
        assert!(v["error"]["msg"]
            .as_str()
            .unwrap()
            .contains("Bad arguments"));
    }

    #[test]
    fn prepare_state_set_reset() {
        let path = temp_config("state", "");
        std::fs::remove_file(&path).unwrap();
        call_json("prepare", json!({ "config": path }));
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .starts_with("# antimony"));

        let v = call_json(
            "set",
            json!({ "config": path, "key": "max_height", "value": "720" }),
        );
        assert!(v.get("error").is_none(), "{v}");
        call_json(
            "set",
            json!({ "config": path, "key": "sub_langs", "value": "en, ja" }),
        );
        call_json(
            "set",
            json!({ "config": path, "key": "compatibility_mode", "value": "true" }),
        );
        let bad = call_json(
            "set",
            json!({ "config": path, "key": "max_height", "value": "big" }),
        );
        assert!(bad["error"]["msg"].as_str().unwrap().contains("max_height"));

        let st = call_json("state", json!({ "config": path }));
        let field = |k: &str| {
            st["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["key"] == k)
                .unwrap()
                .clone()
        };
        assert_eq!(field("max_height")["display"], "720p");
        assert_eq!(field("max_height")["kind"], "choice");
        assert_eq!(field("mode")["display"], "Music");
        assert_eq!(field("mode")["choices"][1]["label"], "Video");
        assert_eq!(field("sub_langs")["value"], "en, ja");
        assert_eq!(field("compatibility_mode")["value"], "true");
        assert_eq!(field("audio_format")["override"], "mp3");
        assert!(st["presets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "opus"));
        // The example's comments survive edits.
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("# --- Extras"));

        call_json("reset", json!({ "config": path }));
        let st = call_json("state", json!({ "config": path }));
        assert_eq!(st["fields"][0]["value"], "audio");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn broken_config_still_opens() {
        let path = temp_config("broken", "audio_fromat = \"mp3\"");
        let st = call_json("state", json!({ "config": path }));
        assert!(st["config_error"]["hint"]
            .as_str()
            .unwrap()
            .contains("audio_format"));
        assert_eq!(st["mode"], "audio");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn plans_downloads() {
        let path = temp_config(
            "plan",
            "video_dir = \"~/Videos/yt\"\narchive_file = \"~/archive.txt\"\n",
        );
        let v = call_json(
            "plan",
            json!({
                "config": path, "mode": "video", "extra": "--limit-rate '2 M'",
                "staging": "/data/stage", "home": "/data/home",
            }),
        );
        let args: Vec<String> = serde_json::from_value(v["args"].clone()).unwrap();
        assert_eq!(v["dest"], "Movies/yt");
        assert_eq!(v["mode"], "video");
        assert!(args
            .windows(2)
            .any(|w| w == ["-o", "/data/stage/%(title)s.%(ext)s"]));
        assert!(args
            .windows(2)
            .any(|w| w == ["--download-archive", "/data/home/archive.txt"]));
        assert!(args.windows(2).any(|w| w == ["--limit-rate", "2 M"]));
        assert!(args
            .iter()
            .any(|a| a.starts_with("after_move:antimony-done:")));
        assert_eq!(args.last().unwrap(), "--");

        // A preset's mode beats the Music/Video choice.
        let v = call_json(
            "plan",
            json!({ "config": path, "mode": "video", "preset": "opus" }),
        );
        assert_eq!(v["mode"], "audio");
        assert_eq!(v["dest"], "Music");
        assert_eq!(v["description"], "opus, best quality");

        let v = call_json("plan", json!({ "config": path, "extra": "'open" }));
        assert!(v["error"]["msg"].as_str().unwrap().contains("quote"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn lookups_and_events() {
        let path = temp_config("lookup", "extra_args = [\"--proxy\", \"socks5://x\"]\n");
        let v = call_json("lookup_args", json!({ "config": path }));
        assert_eq!(v["thumbnails"], false);
        assert_eq!(v["args"][0], "-J");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();

        let v = call_json(
            "lookup_result",
            json!({ "ok": true, "stdout": r#"{"title":"T","channel":"C","duration":75}"# }),
        );
        assert_eq!(v["info"]["title"], "T");
        assert_eq!(v["info"]["duration"], "1:15");
        let v = call_json(
            "lookup_result",
            json!({ "ok": false, "stderr": "ERROR: [youtube] abc: Video unavailable" }),
        );
        assert_eq!(v["error"]["msg"], "Video unavailable");

        let v = call_json("parse_line", json!({ "line": "antimony-pp:Merger" }));
        assert_eq!(v["event"]["type"], "converting");
        let v = call_json(
            "parse_line",
            json!({ "line": "antimony-progress:downloading|10|100|NA|5.5|Song" }),
        );
        assert_eq!(v["event"]["data"]["downloaded"], 10);
        assert_eq!(v["event"]["data"]["title"], "Song");
        let v = call_json("parse_line", json!({ "line": "[info] whatever" }));
        assert!(v["event"].is_null());

        let v = call_json(
            "find_links",
            json!({ "text": "see youtu.be/abc and https://x.com" }),
        );
        assert_eq!(v["links"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn outcomes() {
        assert_eq!(
            call_json("outcome", json!({ "failed": false, "done": 2 }))["done"],
            2
        );
        let v = call_json(
            "outcome",
            json!({ "failed": true, "done": 0, "errors": ["[youtube] x: Private video"] }),
        );
        assert_eq!(v["error"]["msg"], "Private video");
        assert_eq!(v["error"]["code"], 4);
        assert!(v["error"]["hint"].as_str().unwrap().contains("Tools"));
        let v = call_json("outcome", json!({ "failed": true, "done": 3 }));
        assert_eq!(v["error"]["code"], 5);
        let v = call_json(
            "outcome",
            json!({ "cancelled": true, "failed": true, "done": 0 }),
        );
        assert_eq!(v["error"]["code"], 130);
    }
}
