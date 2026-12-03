//! Built-in presets. A preset is a partial settings layer applied over the config file.
//! User presets from `[presets.<name>]` work identically and can shadow built-in ones.

use std::collections::BTreeMap;

use crate::config::{parse_partial, Partial};

/// (name, description, settings as TOML)
const BUILTIN: &[(&str, &str, &str)] = &[
    (
        "mp3",
        "Best-quality mp3 (the default)",
        r#"mode = "audio"
audio_format = "mp3"
audio_quality = "0""#,
    ),
    (
        "mp3-320",
        "Constant 320 kbps mp3",
        r#"mode = "audio"
audio_format = "mp3"
audio_quality = "320""#,
    ),
    (
        "opus",
        "Best-quality opus — smaller files, same quality",
        r#"mode = "audio"
audio_format = "opus"
audio_quality = "0""#,
    ),
    (
        "flac",
        "Lossless flac (from YouTube's lossy source)",
        r#"mode = "audio"
audio_format = "flac""#,
    ),
    (
        "video",
        "Best-quality mp4 video",
        r#"mode = "video"
video_format = "mp4"
max_height = 0"#,
    ),
    (
        "1080p",
        "Video up to 1080p, mp4",
        r#"mode = "video"
video_format = "mp4"
max_height = 1080"#,
    ),
    (
        "720p",
        "Video up to 720p, mp4",
        r#"mode = "video"
video_format = "mp4"
max_height = 720"#,
    ),
    (
        "compat",
        "Plays anywhere: plain mp3 for picky speakers & car stereos",
        r#"mode = "audio"
compatibility_mode = true"#,
    ),
    (
        "archive",
        "Best video as mkv + subs, sorted by channel, skips repeats",
        r#"mode = "video"
video_format = "mkv"
max_height = 0
subtitles = true
archive_file = "~/Videos/antimony-archive.txt"
output_template = "%(uploader)s/%(upload_date>%Y-%m-%d)s - %(title)s [%(id)s].%(ext)s""#,
    ),
];

pub struct Preset {
    pub name: String,
    pub description: String,
    pub settings: Partial,
}

impl Preset {
    /// One-line summary of what the preset sets, e.g. `audio_format=mp3, audio_quality=320`.
    pub fn summary(&self) -> String {
        let table = toml::Value::try_from(&self.settings).expect("partials serialize");
        table
            .as_table()
            .map(|t| {
                t.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    }
}

pub fn all(user: &BTreeMap<String, Partial>) -> Vec<Preset> {
    let mut out: Vec<Preset> = BUILTIN
        .iter()
        .filter(|(name, _, _)| !user.contains_key(*name))
        .map(|(name, description, text)| Preset {
            name: name.to_string(),
            description: description.to_string(),
            settings: parse_partial(text.parse().expect("builtin preset is TOML"), name)
                .expect("builtin preset is valid"),
        })
        .collect();
    out.extend(user.iter().map(|(name, settings)| Preset {
        name: name.clone(),
        description: "Your preset".into(),
        settings: settings.clone(),
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse_and_user_presets_shadow() {
        assert_eq!(all(&BTreeMap::new()).len(), BUILTIN.len());
        let user = BTreeMap::from([("mp3".to_string(), Partial::default())]);
        let presets = all(&user);
        let mp3 = presets.iter().find(|p| p.name == "mp3").unwrap();
        assert_eq!(mp3.description, "Your preset");
        assert_eq!(presets.len(), BUILTIN.len());
    }
}
