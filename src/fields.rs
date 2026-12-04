//! The settings that front ends show in their Settings screen (the terminal menu and the
//! desktop window), with labels and friendly value text. Everything else lives in the
//! config file (advanced).

use crate::config::{AudioFormat, Mode, Settings, VideoFormat};
use crate::ytdlp;

/// How a setting is edited.
pub enum Edit {
    Choice(&'static [&'static str]),
    Number(&'static [i64]),
    Toggle,
    Text,
    List,
}

/// (setting key, label, editor). Each key must be a real setting (there's a test for that).
pub const FIELDS: &[(&str, &str, Edit)] = &[
    ("mode", "Default download", Edit::Choice(Mode::ALL)),
    (
        "compatibility_mode",
        "Compatibility mode (picky speakers, car stereos)",
        Edit::Toggle,
    ),
    (
        "audio_format",
        "Music format",
        Edit::Choice(AudioFormat::ALL),
    ),
    (
        "audio_quality",
        "Music quality",
        Edit::Choice(&["0", "320", "256", "192", "128"]),
    ),
    ("audio_dir", "Music folder", Edit::Text),
    (
        "video_format",
        "Video format",
        Edit::Choice(VideoFormat::ALL),
    ),
    (
        "max_height",
        "Max video quality",
        Edit::Number(&[0, 2160, 1440, 1080, 720, 480, 360]),
    ),
    ("video_dir", "Video folder", Edit::Text),
    ("output_template", "File name pattern", Edit::Text),
    ("embed_metadata", "Add tags (title, artist…)", Edit::Toggle),
    ("embed_thumbnail", "Add cover art", Edit::Toggle),
    ("embed_chapters", "Add chapters", Edit::Toggle),
    ("subtitles", "Add subtitles to videos", Edit::Toggle),
    ("sub_langs", "Subtitle languages", Edit::List),
    ("playlist", "Download whole playlists", Edit::Toggle),
    ("archive_file", "Skip-repeats list file", Edit::Text),
    ("overwrite", "Overwrite existing files", Edit::Toggle),
];

/// What compatibility mode replaces a setting with, so front ends can show it.
pub fn compat_override(key: &str, base: &Settings) -> Option<String> {
    if !base.compatibility_mode {
        return None;
    }
    match key {
        "audio_format" => Some("mp3".into()),
        "audio_quality" => Some(format!(
            "{} kbps",
            ytdlp::compat_bitrate(&base.audio_quality)
        )),
        "video_format" => Some("mp4".into()),
        "embed_chapters" => Some("off".into()),
        _ => None,
    }
}

/// Human-friendly rendering of a setting's value.
pub fn display(key: &str, v: &toml::Value) -> String {
    use toml::Value::*;
    match (key, v) {
        (_, Boolean(b)) => if *b { "on" } else { "off" }.into(),
        ("max_height", Integer(0)) => "best available".into(),
        ("max_height", Integer(n)) => format!("{n}p"),
        ("audio_quality", String(q)) if q == "0" => "best".into(),
        ("audio_quality", String(q)) if q.chars().all(|c| c.is_ascii_digit()) => {
            format!("{q} kbps")
        }
        (_, String(s)) if s.is_empty() => "(off)".into(),
        (_, String(s)) => s.clone(),
        (_, Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        _ => v.to_string(),
    }
}

/// Parse a comma-separated list as typed into a text box (for `Edit::List`).
pub fn parse_list(text: &str) -> toml::Value {
    toml::Value::Array(
        text.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| toml::Value::String(s.into()))
            .collect(),
    )
}

/// Turn text typed for a field into its value, following the field's editor: numbers for
/// `Number`, `true`/`false` (or `on`/`off`) for `Toggle`, comma-separated for `List`.
/// `None` when the text doesn't fit, or for a key that isn't in [`FIELDS`].
pub fn parse_input(key: &str, text: &str) -> Option<toml::Value> {
    let (_, _, edit) = FIELDS.iter().find(|(k, _, _)| *k == key)?;
    let text = text.trim();
    Some(match edit {
        Edit::Choice(opts) => toml::Value::String(opts.iter().find(|o| **o == text)?.to_string()),
        Edit::Number(_) => toml::Value::Integer(text.parse().ok()?),
        Edit::Toggle => toml::Value::Boolean(match text {
            "true" | "on" => true,
            "false" | "off" => false,
            _ => return None,
        }),
        Edit::Text => toml::Value::String(text.into()),
        Edit::List => parse_list(text),
    })
}

/// One-line description of what a download will produce, e.g. "mp3, best quality".
pub fn describe(s: &Settings) -> String {
    let value = toml::Value::try_from(s).expect("settings serialize");
    let mut out = match s.mode {
        Mode::Audio if s.compatibility_mode => format!(
            "mp3, {} kbps (compatibility mode)",
            ytdlp::compat_bitrate(&s.audio_quality)
        ),
        Mode::Audio => match s.audio_format {
            AudioFormat::Flac | AudioFormat::Wav => {
                format!("{}, lossless", s.audio_format.as_str())
            }
            f => format!(
                "{}, {} quality",
                f.as_str(),
                display("audio_quality", &value["audio_quality"])
            ),
        },
        Mode::Video => format!(
            "{}, {}{}",
            if s.compatibility_mode {
                "mp4"
            } else {
                s.video_format.as_str()
            },
            display("max_height", &value["max_height"]),
            if s.compatibility_mode {
                " (compatibility mode)"
            } else {
                ""
            }
        ),
    };
    if s.mode == Mode::Video && s.subtitles {
        out.push_str(", with subtitles");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_is_a_real_setting() {
        let values = toml::Value::try_from(Settings::default()).unwrap();
        for (key, _, _) in FIELDS {
            assert!(values.get(key).is_some(), "unknown setting {key}");
        }
    }

    #[test]
    fn friendly_display() {
        use toml::Value::*;
        assert_eq!(display("max_height", &Integer(0)), "best available");
        assert_eq!(display("max_height", &Integer(720)), "720p");
        assert_eq!(display("audio_quality", &String("0".into())), "best");
        assert_eq!(display("audio_quality", &String("320".into())), "320 kbps");
        assert_eq!(display("playlist", &Boolean(true)), "on");
        assert_eq!(display("archive_file", &String("".into())), "(off)");
    }

    #[test]
    fn typed_input() {
        use toml::Value::*;
        assert_eq!(parse_input("max_height", " 720 "), Some(Integer(720)));
        assert_eq!(parse_input("max_height", "tall"), None);
        assert_eq!(parse_input("playlist", "off"), Some(Boolean(false)));
        assert_eq!(
            parse_input("audio_format", "opus"),
            Some(String("opus".into()))
        );
        assert_eq!(parse_input("audio_format", "ogg"), None);
        assert_eq!(parse_input("audio_dir", "~/M"), Some(String("~/M".into())));
        assert_eq!(parse_input("extra_args", "x"), None);
    }

    #[test]
    fn lists_and_descriptions() {
        assert_eq!(
            parse_list(" en, ja ,,"),
            toml::Value::Array(vec!["en".into(), "ja".into()])
        );
        assert_eq!(describe(&Settings::default()), "mp3, best quality");
        let s = Settings {
            mode: Mode::Video,
            max_height: 720,
            subtitles: true,
            ..Default::default()
        };
        assert_eq!(describe(&s), "mp4, 720p, with subtitles");
        let s = Settings {
            compatibility_mode: true,
            audio_format: AudioFormat::Flac,
            ..Default::default()
        };
        assert_eq!(describe(&s), "mp3, 320 kbps (compatibility mode)");
    }
}
