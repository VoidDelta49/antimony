//! antimony — download music and videos from YouTube.
//!
//! `antimony` with no links opens the interactive menu (menu.rs);
//! `antimony <url> [flags]` downloads directly (handy for scripts).

mod menu;

use std::io::{self, BufRead, IsTerminal};
use std::path::PathBuf;

use clap::{ArgGroup, Parser};
use console::style;

use antimony::config::{self, AudioFormat, Mode, Partial, Settings, VideoFormat};
use antimony::error::{Error, Result};
use antimony::presets;
use antimony::ytdlp::{self, Output};

const EXAMPLES: &str = "\
Examples:
  antimony                               open the menu
  antimony https://youtu.be/dQw4w9WgXcQ   best-quality mp3
  antimony -v <url>                      best-quality mp4 video
  antimony -p opus <playlist-url>        a whole playlist as opus
  antimony -f flac -o ~/Lossless <url>   pick the format and folder
  antimony <url> -- --limit-rate 2M      pass extra arguments to yt-dlp";

#[derive(Parser, Debug)]
#[command(
    name = "antimony",
    version,
    about = "Download music and videos from YouTube.\nRun without links for an interactive menu.",
    after_help = EXAMPLES,
    group(ArgGroup::new("output").args(["quiet", "verbose", "json"]))
)]
struct Cli {
    /// YouTube links (videos or playlists)
    urls: Vec<String>,
    /// Download video instead of audio
    #[arg(short = 'v', long, conflicts_with = "audio")]
    video: bool,
    /// Download audio only (the default)
    #[arg(short = 'x', long)]
    audio: bool,
    /// Use a preset (see --list-presets)
    #[arg(short, long)]
    preset: Option<String>,
    /// Format: mp3, m4a, opus, flac, wav, mp4, mkv, webm
    #[arg(short, long)]
    format: Option<String>,
    /// Audio quality: 0 (best) or kbps, e.g. 320
    #[arg(short, long)]
    quality: Option<String>,
    /// Maximum video height, e.g. 1080
    #[arg(short = 'r', long, value_name = "HEIGHT")]
    max_height: Option<u32>,
    /// Folder to save into
    #[arg(short, long, value_name = "DIR")]
    output_dir: Option<String>,
    /// File name pattern (a yt-dlp output template)
    #[arg(short, long)]
    template: Option<String>,
    /// Only download the one video, even if the link is part of a playlist
    #[arg(long)]
    no_playlist: bool,
    /// Embed subtitles (video)
    #[arg(long)]
    subs: bool,
    /// Don't embed cover art
    #[arg(long)]
    no_thumbnail: bool,
    /// Don't embed tags
    #[arg(long)]
    no_metadata: bool,
    /// Remember downloads in FILE and skip ones already in it
    #[arg(long, value_name = "FILE")]
    archive: Option<String>,
    /// Overwrite existing files
    #[arg(long)]
    overwrite: bool,
    /// Compatibility mode: plain mp3/mp4 that picky speakers and car stereos can play
    #[arg(long)]
    compat: bool,
    /// Read links from FILE, one per line ('-' for stdin)
    #[arg(short = 'a', long, value_name = "FILE")]
    batch_file: Option<String>,
    /// Use this config file instead of the default
    #[arg(short = 'c', long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Only print errors
    #[arg(long)]
    quiet: bool,
    /// Show yt-dlp's full output
    #[arg(long)]
    verbose: bool,
    /// Print one JSON object per finished file (for scripts)
    #[arg(long)]
    json: bool,
    /// Print the yt-dlp command instead of running it
    #[arg(long)]
    dry_run: bool,
    /// List presets and exit
    #[arg(long)]
    list_presets: bool,
    /// Install or update yt-dlp, then exit
    #[arg(long)]
    update: bool,
    /// Extra arguments passed straight to yt-dlp (after --)
    #[arg(last = true, value_name = "YT-DLP ARGS")]
    extra: Vec<String>,
}

impl Cli {
    fn output(&self) -> Output {
        match (self.json, self.quiet, self.verbose) {
            (true, _, _) => Output::Json,
            (_, true, _) => Output::Quiet,
            (_, _, true) => Output::Verbose,
            _ => Output::Pretty,
        }
    }

    fn overrides(&self) -> Partial {
        Partial {
            mode: if self.video {
                Some(Mode::Video)
            } else if self.audio {
                Some(Mode::Audio)
            } else {
                None
            },
            audio_quality: self.quality.clone(),
            max_height: self.max_height,
            output_template: self.template.clone(),
            playlist: self.no_playlist.then_some(false),
            subtitles: self.subs.then_some(true),
            embed_thumbnail: self.no_thumbnail.then_some(false),
            embed_metadata: self.no_metadata.then_some(false),
            archive_file: self.archive.clone(),
            overwrite: self.overwrite.then_some(true),
            compatibility_mode: self.compat.then_some(true),
            ..Default::default()
        }
    }

    /// -f and -o depend on the final mode, so they're applied after merging.
    fn apply_format_and_dir(&self, s: &mut Settings) -> Result<()> {
        if let Some(fmt) = self.format.as_deref().map(str::to_lowercase) {
            if let Some(f) = AudioFormat::parse(&fmt) {
                if self.video {
                    return Err(Error::usage(format!(
                        "'{fmt}' is an audio format — drop -v, or pick mp4/mkv/webm."
                    )));
                }
                s.mode = Mode::Audio;
                s.audio_format = f;
            } else if let Some(f) = VideoFormat::parse(&fmt) {
                s.mode = Mode::Video;
                s.video_format = f;
            } else {
                let all = [AudioFormat::ALL, VideoFormat::ALL].concat().join(", ");
                return Err(Error::usage(format!(
                    "Unknown format '{fmt}'. Choose one of: {all}"
                )));
            }
            if s.compatibility_mode && fmt != "mp3" && fmt != "mp4" {
                return Err(Error::usage(format!(
                    "Compatibility mode always makes mp3 (or mp4 for video), so '{fmt}' can't \
                     be used with it. Drop -f, or turn compatibility mode off."
                )));
            }
        }
        if let Some(dir) = &self.output_dir {
            match s.mode {
                Mode::Audio => s.audio_dir = dir.clone(),
                Mode::Video => s.video_dir = dir.clone(),
            }
        }
        Ok(())
    }
}

fn read_batch_file(path: &str) -> Result<Vec<String>> {
    let reader: Box<dyn BufRead> = if path == "-" {
        Box::new(io::stdin().lock())
    } else {
        let file = std::fs::File::open(path)
            .map_err(|e| Error::usage(format!("Can't open batch file '{path}': {e}")))?;
        Box::new(io::BufReader::new(file))
    };
    let mut urls = Vec::new();
    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            urls.push(ytdlp::normalize_link(line));
        }
    }
    Ok(urls)
}

fn real_main(cli: &Cli) -> Result<()> {
    let file = config::load(cli.config.as_deref())?;

    if cli.list_presets {
        for p in presets::all(&file.presets) {
            println!("{:<10} {}", style(&p.name).bold(), p.description);
            println!("{:<10} {}", "", style(p.summary()).dim());
        }
        return Ok(());
    }
    if cli.update {
        return ytdlp::update(&config::resolve(&file, None, &Partial::default())?);
    }

    let mut urls: Vec<String> = cli.urls.iter().map(|u| ytdlp::normalize_link(u)).collect();
    if let Some(batch) = &cli.batch_file {
        urls.extend(read_batch_file(batch)?);
    }
    if urls.is_empty() {
        if cli.batch_file.is_none() && io::stdin().is_terminal() && io::stdout().is_terminal() {
            return menu::run(cli.config.clone());
        }
        return Err(Error::usage("No link given. Try: antimony <youtube-link>"));
    }

    let mut s = config::resolve(&file, cli.preset.as_deref(), &cli.overrides())?;
    cli.apply_format_and_dir(&mut s)?;

    if cli.dry_run {
        let bin = ytdlp::locate(&s)
            .map(|p| p.display().to_string())
            .unwrap_or("yt-dlp".into());
        println!("{}", ytdlp::command_line(&bin, &s, &urls, &cli.extra));
        return Ok(());
    }
    let bin = ytdlp::ensure(&s)?;
    ytdlp::run(&bin, &s, &urls, &cli.extra, cli.output())
}

fn main() {
    let cli = Cli::parse();
    // Restore the cursor if Ctrl+C lands mid-prompt or mid-progress-bar. yt-dlp receives the
    // same signal and stops on its own.
    let _ = ctrlc::set_handler(|| {
        let _ = console::Term::stderr().show_cursor();
        std::process::exit(130);
    });
    if let Err(e) = real_main(&cli) {
        e.report(cli.json);
        std::process::exit(e.exit_code());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("antimony").chain(args.iter().copied())).unwrap()
    }

    fn resolved(args: &[&str]) -> Result<Settings> {
        let c = cli(args);
        let mut s = config::resolve(&Default::default(), c.preset.as_deref(), &c.overrides())?;
        c.apply_format_and_dir(&mut s)?;
        Ok(s)
    }

    #[test]
    fn flags_override_settings() {
        let s = resolved(&["-v", "-r", "720", "--subs", "u"]).unwrap();
        assert_eq!(
            (s.mode, s.max_height, s.subtitles),
            (Mode::Video, 720, true)
        );
    }

    #[test]
    fn format_flag_picks_mode_and_output_dir_follows() {
        let s = resolved(&["-f", "mkv", "-o", "/v", "u"]).unwrap();
        assert_eq!(
            (s.mode, s.video_format, s.video_dir.as_str()),
            (Mode::Video, VideoFormat::Mkv, "/v")
        );
        assert!(resolved(&["-v", "-f", "mp3", "u"]).is_err());
        assert!(resolved(&["-f", "ogg", "u"]).is_err());
    }

    #[test]
    fn compat_flag_and_format_conflict() {
        assert!(resolved(&["--compat", "u"]).unwrap().compatibility_mode);
        assert!(resolved(&["--compat", "-f", "mp3", "u"]).is_ok());
        assert!(resolved(&["--compat", "-f", "opus", "u"]).is_err());
        assert!(resolved(&["-p", "compat", "-f", "flac", "u"]).is_err());
    }

    #[test]
    fn extra_args_after_double_dash() {
        let c = cli(&["u", "--", "--limit-rate", "2M"]);
        assert_eq!(c.urls, ["u"]);
        assert_eq!(c.extra, ["--limit-rate", "2M"]);
    }
}
