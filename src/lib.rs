//! antimony's download logic, shared by the command-line tool (`src/main.rs`, with the
//! terminal menu in `src/menu.rs`), the desktop window (`src/gui/`) and the Android app
//! (`android/`, through `mobile`).
//!
//! Nothing in here draws UI except the CLI-only helpers in `ytdlp` (`run`, `install`,
//! `update`, `ensure`); front ends that aren't a terminal use `run_events`, `install_with`
//! and `self_update` instead.

pub mod config;
pub mod error;
pub mod fields;
pub mod mobile;
pub mod presets;
pub mod ytdlp;
