//! Friendly errors: every error says what went wrong, optionally what to do next, and maps
//! to a stable exit code. Scripts may depend on these codes — never renumber them.

use console::style;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Generic,     // 1
    Usage,       // 2
    MissingTool, // 3: yt-dlp or ffmpeg not available
    Download,    // 4: nothing downloaded
    Partial,     // 5: some items failed
    Config,      // 6
    Cancelled,   // 130
}

#[derive(Debug)]
pub struct Error {
    pub kind: Kind,
    pub msg: String,
    pub hint: Option<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: Kind, msg: impl Into<String>, hint: Option<&str>) -> Self {
        Self {
            kind,
            msg: msg.into(),
            hint: hint.map(str::to_owned),
        }
    }

    pub fn config(msg: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            kind: Kind::Config,
            msg: msg.into(),
            hint,
        }
    }

    pub fn usage(msg: impl Into<String>) -> Self {
        Self::new(Kind::Usage, msg, None)
    }

    pub fn cancelled() -> Self {
        Self::new(Kind::Cancelled, "Cancelled.", None)
    }

    pub fn exit_code(&self) -> i32 {
        match self.kind {
            Kind::Generic => 1,
            Kind::Usage => 2,
            Kind::MissingTool => 3,
            Kind::Download => 4,
            Kind::Partial => 5,
            Kind::Config => 6,
            Kind::Cancelled => 130,
        }
    }

    pub fn report(&self, json: bool) {
        if json {
            let v = serde_json::json!({"event": "error", "message": self.msg, "hint": self.hint});
            println!("{v}");
            return;
        }
        eprintln!("{} {}", style("error:").red().bold(), self.msg);
        if let Some(hint) = &self.hint {
            eprintln!("{} {}", style("hint: ").yellow().bold(), hint);
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new(Kind::Generic, e.to_string(), None)
    }
}

impl From<dialoguer::Error> for Error {
    /// dialoguer only fails on I/O, which in practice means Ctrl+C / closed terminal.
    fn from(_: dialoguer::Error) -> Self {
        let _ = console::Term::stderr().show_cursor();
        Self::cancelled()
    }
}

/// "Did you mean ...?" helper based on edit distance.
pub fn suggest<'a>(input: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    candidates
        .into_iter()
        .map(|c| (levenshtein(input, c), c))
        .filter(|(d, c)| *d <= 2.max(c.len() / 3))
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| format!("Did you mean '{c}'?"))
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_close_matches_only() {
        let keys = ["audio_format", "video_format", "max_height"];
        assert_eq!(
            suggest("audio_fromat", keys).as_deref(),
            Some("Did you mean 'audio_format'?")
        );
        assert_eq!(suggest("banana", keys), None);
    }
}
