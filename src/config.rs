//! Settings, the config file, and merging.
//!
//! Precedence (lowest -> highest): built-in defaults -> config file -> preset -> CLI flags.
//!
//! To add a setting: add a line to the `settings!` block below (that's its type, default and
//! validation), map it in `ytdlp::settings_args`, document it in `EXAMPLE_CONFIG`, and add it
//! to `menu::FIELDS` / a CLI flag if it's commonly used.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{suggest, Error, Result};
use crate::presets;

macro_rules! string_enum {
    ($name:ident { $($variant:ident => $s:literal),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $s)] $variant,)* }

        #[allow(dead_code)] // not every enum uses every helper
        impl $name {
            pub const ALL: &'static [&'static str] = &[$($s,)*];
            pub fn as_str(self) -> &'static str { match self { $($name::$variant => $s,)* } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($s => Some($name::$variant),)* _ => None } }
        }
    };
}

string_enum!(Mode { Audio => "audio", Video => "video" });
string_enum!(AudioFormat { Mp3 => "mp3", M4a => "m4a", Opus => "opus", Flac => "flac", Wav => "wav" });
string_enum!(VideoFormat { Mp4 => "mp4", Mkv => "mkv", Webm => "webm" });

/// Defines `Settings` (fully resolved) and `Partial` (one layer, every field optional).
macro_rules! settings {
    ($($name:ident : $ty:ty = $default:expr),* $(,)?) => {
        #[derive(Debug, Clone, PartialEq, Serialize)]
        pub struct Settings { $(pub $name: $ty,)* }

        impl Default for Settings {
            fn default() -> Self { Self { $($name: $default,)* } }
        }

        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct Partial {
            $(#[serde(default, skip_serializing_if = "Option::is_none")] pub $name: Option<$ty>,)*
        }

        impl Settings {
            pub const KEYS: &'static [&'static str] = &[$(stringify!($name),)*];

            pub fn apply(&mut self, layer: &Partial) {
                $(if let Some(v) = &layer.$name { self.$name = v.clone(); })*
            }
        }
    };
}

settings! {
    mode: Mode = Mode::Audio,
    audio_format: AudioFormat = AudioFormat::Mp3,
    audio_quality: String = "0".into(),
    video_format: VideoFormat = VideoFormat::Mp4,
    max_height: u32 = 0,
    audio_dir: String = "~/Music".into(),
    video_dir: String = "~/Videos".into(),
    output_template: String = "%(title)s.%(ext)s".into(),
    embed_metadata: bool = true,
    embed_thumbnail: bool = true,
    embed_chapters: bool = true,
    subtitles: bool = false,
    sub_langs: Vec<String> = vec!["en".into()],
    playlist: bool = true,
    archive_file: String = String::new(),
    overwrite: bool = false,
    compatibility_mode: bool = false,
    extra_args: Vec<String> = Vec::new(),
    ytdlp_path: String = String::new(),
    ffmpeg_path: String = String::new(),
}

impl Settings {
    pub fn output_dir(&self) -> PathBuf {
        expand(match self.mode {
            Mode::Audio => &self.audio_dir,
            Mode::Video => &self.video_dir,
        })
    }
}

#[derive(Debug, Default)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub exists: bool,
    pub preset: Option<String>,
    pub settings: Partial,
    pub presets: BTreeMap<String, Partial>,
}

pub fn default_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("antimony")
        .join("config.toml")
}

/// Load the config. A missing *default* config is fine; a missing explicit one is an error.
pub fn load(explicit: Option<&Path>) -> Result<ConfigFile> {
    let path = explicit.map(Path::to_path_buf).unwrap_or_else(default_path);
    if !path.exists() {
        if explicit.is_some() {
            return Err(Error::config(
                format!("Config file not found: {}", path.display()),
                None,
            ));
        }
        return Ok(ConfigFile {
            path,
            ..Default::default()
        });
    }
    let text = fs::read_to_string(&path)?;
    let mut cfg = parse(&text, &path.display().to_string())?;
    cfg.path = path;
    cfg.exists = true;
    Ok(cfg)
}

pub fn parse(text: &str, origin: &str) -> Result<ConfigFile> {
    let mut table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        Error::config(
            format!("Could not read {origin}: {}", e.message()),
            Some("Check the TOML syntax.".into()),
        )
    })?;

    let preset = match table.remove("preset") {
        None => None,
        Some(toml::Value::String(s)) => Some(s),
        Some(_) => {
            return Err(Error::config(
                format!("`preset` in {origin} must be text."),
                None,
            ))
        }
    };
    let presets = match table.remove("presets") {
        None => BTreeMap::new(),
        Some(toml::Value::Table(t)) => t
            .into_iter()
            .map(|(name, v)| match v {
                toml::Value::Table(t) => {
                    Ok((name.clone(), parse_partial(t, &format!("preset '{name}'"))?))
                }
                _ => Err(Error::config(
                    format!("[presets.{name}] must be a table."),
                    None,
                )),
            })
            .collect::<Result<_>>()?,
        Some(_) => {
            return Err(Error::config(
                format!("[presets] in {origin} must be a table."),
                None,
            ))
        }
    };
    let settings = parse_partial(table, origin)?;
    Ok(ConfigFile {
        preset,
        settings,
        presets,
        ..Default::default()
    })
}

/// Deserialize one layer, checking key by key so errors can name the offending setting.
pub fn parse_partial(table: toml::Table, origin: &str) -> Result<Partial> {
    for (key, value) in &table {
        if !Settings::KEYS.contains(&key.as_str()) {
            return Err(Error::config(
                format!("Unknown setting `{key}` in {origin}."),
                suggest(key, Settings::KEYS.iter().copied()),
            ));
        }
        let single = toml::Table::from_iter([(key.clone(), value.clone())]);
        if let Err(e) = toml::Value::Table(single).try_into::<Partial>() {
            return Err(Error::config(
                format!("Setting `{key}` in {origin}: {}", e.message()),
                None,
            ));
        }
    }
    toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| Error::config(format!("{origin}: {}", e.message()), None))
}

/// Merge all layers. `preset` (from the CLI) wins over `preset = "..."` in the file.
pub fn resolve(file: &ConfigFile, preset: Option<&str>, cli: &Partial) -> Result<Settings> {
    let mut s = Settings::default();
    s.apply(&file.settings);
    if let Some(name) = preset.or(file.preset.as_deref()) {
        let all = presets::all(&file.presets);
        let p = all.iter().find(|p| p.name == name).ok_or_else(|| {
            Error::config(
                format!("Unknown preset '{name}'."),
                suggest(name, all.iter().map(|p| p.name.as_str()))
                    .or_else(|| Some("See them with: antimony --list-presets".into())),
            )
        })?;
        s.apply(&p.settings);
    }
    s.apply(cli);
    Ok(s)
}

/// Change (or with `None`, remove) top-level settings in the config file, keeping the
/// user's comments and formatting. The result is validated before it's written.
pub fn set_values(path: &Path, changes: &[(&str, Option<toml::Value>)]) -> Result<()> {
    let text = if path.exists() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| Error::config(format!("Could not read {}: {e}", path.display()), None))?;
    for (key, value) in changes {
        match value {
            Some(v) => {
                let v: toml_edit::Value = v.to_string().parse().expect("toml values round-trip");
                doc[key] = toml_edit::Item::Value(v);
            }
            None => {
                doc.as_table_mut().remove(key);
            }
        }
    }
    let new_text = doc.to_string();
    parse(&new_text, &path.display().to_string())?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, new_text)?;
    Ok(())
}

pub fn expand(p: &str) -> PathBuf {
    expand_with(p, dirs::home_dir().as_deref())
}

/// `expand` with an explicit home folder, for platforms where `$HOME` means nothing
/// (Android apps keep `~` in their private storage).
pub fn expand_with(p: &str, home: Option<&Path>) -> PathBuf {
    match (p.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(p),
    }
}

pub const EXAMPLE_CONFIG: &str = r#"# antimony configuration
# Every setting is optional — uncomment what you want to change.
# Order of priority: defaults < this file < preset < command-line flags
# Tip: most of these can also be changed from the menu (run `antimony` → Settings).

# Preset applied when you don't pass --preset (see `antimony --list-presets`).
# preset = "mp3"

# --- What to download -------------------------------------------------------
# mode = "audio"            # "audio" or "video"
# audio_format = "mp3"      # mp3 | m4a | opus | flac | wav
# audio_quality = "0"       # "0" = best variable bitrate, or kbps such as "320"
# video_format = "mp4"      # mp4 | mkv | webm
# max_height = 0            # 0 = no limit, e.g. 1080 or 720

# --- Where to put it --------------------------------------------------------
# audio_dir = "~/Music"
# video_dir = "~/Videos"
# File name pattern (yt-dlp output template), relative to the folder above:
# https://github.com/yt-dlp/yt-dlp#output-template
# output_template = "%(title)s.%(ext)s"

# --- Extras -----------------------------------------------------------------
# embed_metadata = true
# embed_thumbnail = true
# embed_chapters = true
# subtitles = false
# sub_langs = ["en"]
# playlist = true           # download whole playlists when given a playlist link
# archive_file = ""         # a file listing finished downloads, so repeats are skipped
# overwrite = false

# Compatibility mode, for picky Bluetooth speakers, car stereos and old players.
# Always makes constant-bitrate mp3 (44.1 kHz, ID3v2.3 tags, small jpg cover art) or
# h264/aac mp4, skips chapters, and uses file names FAT32 USB sticks accept.
# It overrides audio_format / video_format; audio_quality is kept if it's a bitrate.
# compatibility_mode = false

# --- Tools ------------------------------------------------------------------
# ytdlp_path = ""           # empty = antimony's own copy, then your PATH
# ffmpeg_path = ""          # empty = find ffmpeg on your PATH

# --- Raw yt-dlp arguments (unsupported territory!) ----------------------------
# Added to the end of every yt-dlp command, so they override antimony's choices.
# https://github.com/yt-dlp/yt-dlp#usage-and-options
# extra_args = ["--limit-rate", "2M", "--cookies-from-browser", "firefox"]

# --- Your own presets -------------------------------------------------------
# Use with: antimony -p podcast <url>   (or pick it in the menu)
# [presets.podcast]
# mode = "audio"
# audio_format = "opus"
# audio_quality = "64"
# audio_dir = "~/Podcasts"
# output_template = "%(uploader)s/%(title)s.%(ext)s"
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> ConfigFile {
        parse(text, "test").unwrap()
    }

    #[test]
    fn defaults_when_empty() {
        assert_eq!(
            resolve(&file(""), None, &Partial::default()).unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn precedence_file_then_preset_then_cli() {
        let f = file("audio_format = \"m4a\"\naudio_quality = \"128\"\naudio_dir = \"~/F\"");
        let cli = Partial {
            audio_dir: Some("~/CLI".into()),
            ..Default::default()
        };
        let s = resolve(&f, Some("mp3-320"), &cli).unwrap();
        assert_eq!(s.audio_format, AudioFormat::Mp3);
        assert_eq!(s.audio_quality, "320");
        assert_eq!(s.audio_dir, "~/CLI");
    }

    #[test]
    fn user_presets_and_file_preset() {
        let f = file(
            "preset = \"podcast\"\n[presets.podcast]\naudio_format = \"opus\"\naudio_quality = \"64\"",
        );
        let s = resolve(&f, None, &Partial::default()).unwrap();
        assert_eq!(s.audio_format, AudioFormat::Opus);
        // CLI preset beats the file's default preset
        let s = resolve(&f, Some("flac"), &Partial::default()).unwrap();
        assert_eq!(s.audio_format, AudioFormat::Flac);
    }

    #[test]
    fn helpful_errors() {
        let e = parse("audio_fromat = \"mp3\"", "test").unwrap_err();
        assert!(e.hint.unwrap().contains("audio_format"));
        let e = parse("max_height = \"1080\"", "test").unwrap_err();
        assert!(e.msg.contains("max_height"), "{}", e.msg);
        assert!(parse("audio_format = \"ogg\"", "test").is_err());
        let e = resolve(&file(""), Some("opsu"), &Partial::default()).unwrap_err();
        assert!(e.hint.unwrap().contains("opus"));
    }

    #[test]
    fn example_config_is_valid_and_all_commented() {
        let f = file(EXAMPLE_CONFIG);
        assert_eq!(f.settings, Partial::default());
        // Uncommenting every `key = value` line must also be valid.
        let uncommented: String = EXAMPLE_CONFIG
            .lines()
            .map(|l| {
                l.strip_prefix("# ")
                    .filter(|r| r.contains(" = ") || r.starts_with('['))
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join("\n");
        parse(&uncommented, "uncommented example").unwrap();
    }

    #[test]
    fn set_values_keeps_comments_and_validates() {
        let dir = std::env::temp_dir().join(format!("antimony-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "# my comment\n[presets.x]\nmode = \"video\"\n").unwrap();
        set_values(
            &path,
            &[("audio_format", Some(toml::Value::String("opus".into())))],
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my comment") && text.contains("audio_format = \"opus\""));
        assert_eq!(
            load(Some(&path)).unwrap().settings.audio_format,
            Some(AudioFormat::Opus)
        );
        assert!(set_values(&path, &[("audio_format", Some(toml::Value::Integer(3)))]).is_err());
        set_values(&path, &[("audio_format", None)]).unwrap();
        assert_eq!(load(Some(&path)).unwrap().settings.audio_format, None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
