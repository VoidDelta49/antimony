//! The interactive menu shown when `antimony` is run with no links.

use std::path::{Path, PathBuf};
use std::process::Command;

use console::style;
use dialoguer::{theme::ColorfulTheme, Input, Select};

use antimony::config::{self, ConfigFile, Mode, Partial, Settings};
use antimony::error::{Error, Kind, Result};
use antimony::fields::{compat_override, display, parse_list, Edit, FIELDS};
use antimony::presets;
use antimony::ytdlp::{self, Output};

fn theme() -> ColorfulTheme {
    ColorfulTheme::default()
}

pub fn run(config_path: Option<PathBuf>) -> Result<()> {
    println!(
        "\n  {} {}  {}\n",
        style("antimony").magenta().bold(),
        style(env!("CARGO_PKG_VERSION")).dim(),
        style("YouTube music & video downloader").dim()
    );
    loop {
        let file = match config::load(config_path.as_deref()) {
            Ok(f) => f,
            Err(e) => {
                e.report(false);
                if !broken_config_menu(&config_path.clone().unwrap_or_else(config::default_path))? {
                    return Ok(());
                }
                continue;
            }
        };
        let items = [
            "Download music",
            "Download video",
            "Download with a preset",
            "Settings",
            "Update yt-dlp",
            "Quit",
        ];
        let choice = Select::with_theme(&theme())
            .with_prompt("What would you like to do?")
            .items(&items)
            .default(0)
            .interact_opt()?;
        let result = match choice {
            Some(0) => download(&file, None, Some(Mode::Audio)),
            Some(1) => download(&file, None, Some(Mode::Video)),
            Some(2) => pick_preset(&file),
            Some(3) => settings_menu(&file.path),
            Some(4) => {
                config::resolve(&file, None, &Partial::default()).and_then(|s| ytdlp::update(&s))
            }
            _ => return Ok(()),
        };
        match result {
            Err(e) if e.kind == Kind::Cancelled => return Err(e),
            Err(e) => e.report(false),
            Ok(()) => {}
        }
        println!();
    }
}

fn download(file: &ConfigFile, preset: Option<&str>, mode: Option<Mode>) -> Result<()> {
    let what = match mode {
        Some(Mode::Video) => "video",
        Some(Mode::Audio) => "song",
        None => "video or song",
    };
    // Anything pasted is fine: one link or several, with or without https://, or a whole
    // message with links in it.
    let urls = loop {
        let input: String = Input::with_theme(&theme())
            .with_prompt(format!(
                "Paste a YouTube link to the {what} or playlist (empty to go back)"
            ))
            .allow_empty(true)
            .interact_text()?;
        if input.trim().is_empty() {
            return Ok(());
        }
        let urls = ytdlp::find_links(&input);
        if !urls.is_empty() {
            break urls;
        }
        Error::new(
            Kind::Usage,
            "There's no YouTube link in that.",
            Some("Copy the link from your browser's address bar or YouTube's Share button."),
        )
        .report(false);
    };
    if urls.len() > 1 {
        eprintln!("{}", style(format!("{} links", urls.len())).dim());
    }
    let s = config::resolve(
        file,
        preset,
        &Partial {
            mode,
            ..Default::default()
        },
    )?;
    let bin = ytdlp::ensure(&s)?;
    eprintln!(
        "{}",
        style(format!("Saving to {}", s.output_dir().display())).dim()
    );
    ytdlp::run(&bin, &s, &urls, &[], Output::Pretty)
}

fn pick_preset(file: &ConfigFile) -> Result<()> {
    let all = presets::all(&file.presets);
    let width = all.iter().map(|p| p.name.len()).max().unwrap_or(0);
    let items: Vec<String> = all
        .iter()
        .map(|p| format!("{:<width$}  {}", p.name, style(&p.description).dim()))
        .collect();
    let Some(i) = Select::with_theme(&theme())
        .with_prompt("Pick a preset (Esc to go back)")
        .items(&items)
        .default(0)
        .interact_opt()?
    else {
        return Ok(());
    };
    download(file, Some(&all[i].name), None)
}

fn settings_menu(path: &Path) -> Result<()> {
    let mut cursor = 0;
    loop {
        let file = config::load(Some(path)).or_else(|e| {
            if path.exists() {
                Err(e)
            } else {
                Ok(ConfigFile::default())
            }
        })?;
        let mut base = Settings::default();
        base.apply(&file.settings);
        let values = toml::Value::try_from(&base).expect("settings serialize");
        let width = FIELDS
            .iter()
            .map(|(_, label, _)| label.chars().count())
            .max()
            .unwrap_or(0);

        let mut items: Vec<String> = FIELDS
            .iter()
            .map(|(key, label, _)| {
                let value = style(display(key, &values[key])).cyan();
                match compat_override(key, &base) {
                    Some(o) => format!(
                        "{label:<width$}  {}",
                        style(format!(
                            "{} → {o} (compatibility mode)",
                            display(key, &values[key])
                        ))
                        .dim()
                    ),
                    None => format!("{label:<width$}  {value}"),
                }
            })
            .collect();
        items.push(format!(
            "{}",
            style("Edit config file (advanced options, presets)").yellow()
        ));
        items.push(format!(
            "{}",
            style("Reset everything to defaults").yellow()
        ));
        items.push("Back".into());

        let Some(i) = Select::with_theme(&theme())
            .with_prompt(format!("Settings  {}", style(path.display()).dim()))
            .items(&items)
            .default(cursor)
            .max_length(20)
            .interact_opt()?
        else {
            return Ok(());
        };
        cursor = i;
        let result = if i < FIELDS.len() {
            let (key, label, edit) = &FIELDS[i];
            edit_field(key, label, edit, &values[key]).and_then(|new| match new {
                Some(v) => config::set_values(path, &[(key, Some(v))]),
                None => Ok(()),
            })
        } else if i == FIELDS.len() {
            open_editor(path)
        } else if i == FIELDS.len() + 1 {
            let confirmed = dialoguer::Confirm::with_theme(&theme())
                .with_prompt("Reset all settings to defaults? (your presets are kept)")
                .default(false)
                .interact()?;
            if confirmed {
                let changes: Vec<_> = Settings::KEYS.iter().map(|k| (*k, None)).collect();
                config::set_values(path, &changes)
            } else {
                Ok(())
            }
        } else {
            return Ok(());
        };
        match result {
            Err(e) if e.kind == Kind::Cancelled => return Err(e),
            Err(e) => e.report(false),
            Ok(()) => {}
        }
    }
}

/// Ask for a new value. `None` means "unchanged".
fn edit_field(
    key: &str,
    label: &str,
    edit: &Edit,
    current: &toml::Value,
) -> Result<Option<toml::Value>> {
    use toml::Value;
    let pick = |options: Vec<Value>| -> Result<Option<Value>> {
        let names: Vec<String> = options.iter().map(|v| display(key, v)).collect();
        let default = options.iter().position(|v| v == current).unwrap_or(0);
        Ok(Select::with_theme(&theme())
            .with_prompt(label)
            .items(&names)
            .default(default)
            .interact_opt()?
            .map(|i| options[i].clone()))
    };
    match edit {
        Edit::Toggle => Ok(Some(Value::Boolean(!current.as_bool().unwrap_or(false)))),
        Edit::Choice(opts) => pick(opts.iter().map(|s| Value::String(s.to_string())).collect()),
        Edit::Number(opts) => pick(opts.iter().map(|n| Value::Integer(*n)).collect()),
        Edit::Text => {
            let text: String = Input::with_theme(&theme())
                .with_prompt(label)
                .with_initial_text(current.as_str().unwrap_or(""))
                .allow_empty(true)
                .interact_text()?;
            Ok(Some(Value::String(text.trim().to_string())))
        }
        Edit::List => {
            let text: String = Input::with_theme(&theme())
                .with_prompt(format!("{label} (comma-separated)"))
                .with_initial_text(display(key, current))
                .allow_empty(true)
                .interact_text()?;
            Ok(Some(parse_list(&text)))
        }
    }
}

/// Shown when the config file can't be read. Returns false if the user wants to quit.
fn broken_config_menu(path: &Path) -> Result<bool> {
    let choice = Select::with_theme(&theme())
        .with_prompt("Your config file has a problem")
        .items(&["Open it in an editor to fix it", "Quit"])
        .default(0)
        .interact_opt()?;
    if choice == Some(0) {
        open_editor(path)?;
        return Ok(true);
    }
    Ok(false)
}

fn open_editor(path: &Path) -> Result<()> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, config::EXAMPLE_CONFIG)?;
    }
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| {
            if cfg!(windows) {
                "notepad".into()
            } else if ytdlp::which("nano").is_some() {
                "nano".into()
            } else {
                "vi".into()
            }
        });
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or("vi");
    let status = Command::new(program)
        .args(parts)
        .arg(path)
        .status()
        .map_err(|e| {
            Error::new(
                Kind::Generic,
                format!("Couldn't start editor '{program}': {e}"),
                Some("Set the EDITOR environment variable to your editor of choice."),
            )
        })?;
    if !status.success() {
        return Err(Error::new(
            Kind::Generic,
            format!("Editor '{program}' exited with an error."),
            None,
        ));
    }
    Ok(())
}
