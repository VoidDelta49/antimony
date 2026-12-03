//! antimony-gui: the desktop window. All download logic lives in the `antimony` library
//! (src/lib.rs); this binary only draws the window.

// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod task;

use std::path::PathBuf;

use eframe::egui;

const HELP: &str = "\
antimony-gui: download music and videos from YouTube, in a window.

Usage: antimony-gui [-c FILE] [LINKS...]

Links given here are filled in, ready to download.

Options:
  -c, --config FILE  Use this config file instead of the default
  -h, --help         Show this help
  -V, --version      Show the version

For the command line and terminal menu, run `antimony`.";

fn main() -> eframe::Result {
    let mut config = None;
    let mut links = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-c" | "--config") => match args.next() {
                Some(p) => config = Some(PathBuf::from(p)),
                None => usage_error("--config needs a file"),
            },
            Some("-h" | "--help") => {
                println!("{HELP}");
                return Ok(());
            }
            Some("-V" | "--version") => {
                println!("antimony-gui {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some(a) if a.starts_with('-') => usage_error(&format!("unknown option '{a}'")),
            _ => links.push(arg.to_string_lossy().into_owned()),
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("antimony")
            .with_app_id("antimony")
            .with_inner_size([660.0, 620.0])
            .with_min_inner_size([460.0, 380.0]),
        ..Default::default()
    };
    eframe::run_native(
        "antimony",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, config, links)))),
    )
}

fn usage_error(msg: &str) -> ! {
    eprintln!("error: {msg}\n\n{HELP}");
    std::process::exit(2); // same as the CLI's usage-error code
}
