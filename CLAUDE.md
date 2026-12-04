# CLAUDE.md

This file gives Claude Code guidance for working in this repository.

## Project: antimony

antimony is a CLI tool for downloading music (audio) and videos from YouTube. It drives
[yt-dlp](https://github.com/yt-dlp/yt-dlp) for downloading, and yt-dlp uses ffmpeg for
conversion.

There are two equally important goals:

1. **Easy by default.** Running `antimony` with no arguments opens an arrow-key menu
   (Download music / Download video / Download with a preset / Settings / Update yt-dlp /
   Quit). Someone who has never used a terminal tool should manage with that alone, without
   needing to read docs or install Python.
2. **Customizable for tinkerers.** Every default can be overridden through flags, a
   commented TOML config file, user presets, yt-dlp output templates, and raw yt-dlp
   arguments (`extra_args` / `antimony <url> -- <yt-dlp args>`).

When the two conflict, keep the simple path simple and put the power behind a flag, a
config key, or the "Edit config file (advanced)" menu entry. Never make a beginner answer a
question they don't care about.

There are three front ends over one library: the `antimony` CLI/terminal menu, the
`antimony-gui` desktop window (egui/eframe, behind the default-on `gui` cargo feature), and
the Android app in `android/` (Kotlin + Jetpack Compose, calling the library through JNI).
Keep download logic in the library (`src/lib.rs` and its modules), never in `main.rs`,
`menu.rs`, `src/gui/` or the Kotlin code.

## Tech stack and why

- **Rust**, compiled to a single native binary. The user doesn't need Python.
- **yt-dlp runs as a separate executable** (`std::process::Command`), not as a library.
  When yt-dlp is missing, antimony offers to download its official standalone build (which
  bundles its own Python) into `<data dir>/antimony/bin/`. `antimony --update` or the menu
  entry runs `yt-dlp -U`. Lookup order: `ytdlp_path` setting → managed copy → `PATH`.
- **ffmpeg** must be installed by the user (we detect it and print OS-specific install
  hints). Auto-downloading ffmpeg is a possible future feature.
- Crates: `clap` (flags), `dialoguer` + `console` (menu), `indicatif` (progress),
  `serde` + `toml` (config parsing), `toml_edit` (saving settings without losing the
  user's comments), `ureq` (downloading yt-dlp and thumbnails), `image` (decoding thumbnails; jpeg/png/webp
  only), `ctrlc`, `eframe` (the window; glow
  renderer rather than wgpu, for size and old-GPU support), `egui_kittest` (dev: headless
  window tests).
- egui 0.37's bundled font has no emoji, arrows or check marks. Don't put those in GUI text;
  draw icons with the painter (`status_icon`) instead of adding the emoji font feature.

## Layout

```
src/
  lib.rs      # the shared library: the modules below
  config.rs   # settings! macro (Settings + Partial), load/parse/validate/resolve, set_values
  fields.rs   # FIELDS: settings shown in both Settings screens; display/describe helpers
  presets.rs  # built-in presets, written as TOML strings
  ytdlp.rs    # locate/install/update yt-dlp, settings_args (pure), run_events + terminal Ui
  error.rs    # Error { kind, msg, hint } with stable exit codes; "did you mean" helper
  mobile.rs   # the Android app's view of the library: call(method, json) -> json
  main.rs     # `antimony` binary: clap flags, chooses menu vs direct download, applies -f/-o
  menu.rs     # terminal menu (CLI binary only)
  gui/
    main.rs   # `antimony-gui` binary: arg parsing (-c, links to pre-fill), window setup
    app.rs    # the window: Download (paste list) / Settings / Tools tabs; headless tests
    task.rs   # background work: the download queue, title lookups, yt-dlp install/update
android/      # the Android app (Gradle project; see android/README.md)
  rust/       # JNI glue crate (own Cargo.lock, not a workspace member): passes strings to mobile::call
  app/src/main/java/app/antimony/
    Core.kt       # typed wrappers over Native.call (the library)
    Engine.kt     # runs the bundled yt-dlp/ffmpeg (youtubedl-android)
    Downloads.kt  # link list + queue; DownloadService keeps it alive in the background
    MediaSaver.kt # moves finished files from private staging into shared storage (MediaStore)
    ui/           # Compose screens: Download / Settings / Tools, config editor
  app/src/test/   # Robolectric tests: real screens + real library on the JVM, saves screenshots
```

### How it fits together

- Settings layers, lowest to highest priority: defaults → config file → preset → CLI flags.
  `config::resolve` merges them. `-f` and `-o` are applied afterwards in `main.rs` because
  they depend on the final mode.
- `ytdlp::settings_args(&Settings)` is a pure function that turns settings into yt-dlp
  arguments. It's what `--dry-run` prints, and it has the most tests.
- `ytdlp::run_events` adds `ui_args()` so yt-dlp prints machine-readable lines (each
  starts with `antimony-progress:`, `antimony-pp:` or `antimony-done:`, and fields are
  separated by `\x1f`), parses them into `Event`s (`parse_line`), and supports cancelling.
  The CLI's `ytdlp::run` feeds those events to the terminal `Ui` (progress bar, ✓ lines,
  or JSON); the GUI feeds them to the window from a background thread. `--verbose` skips
  all of this and shows yt-dlp's raw output.
- Functions that prompt or print (`ensure`, `install`, `update`, `run`) are for the
  terminal. The GUI uses the silent versions: `locate`, `install_with`, `self_update`,
  `run_events`.
- The window's Download tab is a list of pasted links. Ctrl+V (an `egui::Event::Paste`,
  ignored while a text box has focus) runs `ytdlp::find_links`. Each new link is previewed
  with `ytdlp::lookup` (`yt-dlp -J --flat-playlist`, 3 at a time via `task::Lookups`).
  Thumbnails come from `ytdlp::pick_thumbnail` (the smallest image at least 240 px
  wide), are fetched with `ureq`, then decoded and shrunk on the lookup thread. They're
  skipped when `extra_args` sets `--proxy`, because the fetch doesn't go through yt-dlp.
  "Download all" runs one `run_events` per link through `task::Queue`, which links pasted
  mid-download can join. Removing the active link uses `Queue::skip_current`.
- Cancellable runs (`run_events` with `cancel`) put yt-dlp in its own process group, and
  `ytdlp::stop` signals the whole group. The standalone yt-dlp builds are a launcher plus a
  child process, so killing only the launcher left the real download running.
- `compatibility_mode` overrides other settings inside `settings_args`: it forces CBR mp3
  (`compat_bitrate`), 44.1 kHz stereo, ID3v2.3, a 500×500 JPEG cover, no chapters,
  `--windows-filenames`, and for video H.264/AAC mp4. The menu shows the overridden values
  (`fields::compat_override`). Don't use `--trim-filenames`: it counts the whole folder path,
  so with a deep folder it can cut the title off entirely.
- The menu saves settings with `config::set_values`, which edits the TOML file in place
  through `toml_edit` and validates the result before writing.
- Android: the app bundles yt-dlp (with Python) and ffmpeg via youtubedl-android, so it can't
  use `run_events`/`lookup` (no executable to spawn). Instead `mobile::call` hands it the
  arguments (`plan`: `ui_args` + `settings_args` + `--`; `lookup_args`) and interprets the
  output (`parse_line`, `lookup_result`, `outcome`). yt-dlp writes to a private staging folder
  and `MediaSaver` moves each `Done` file to `mobile::shared_dir(audio_dir/video_dir)`, since
  Android only allows its standard folders (`~/Videos` → `Movies`). `~` is the app's private
  storage (`config::expand_with`). Add new library entry points to `mobile::dispatch` with a
  test there; keep `Core.kt` a thin typed wrapper.

### Adding a setting

1. Add a line to the `settings!` block in `config.rs`. That sets the type, the default and
   the validation.
2. Map it to yt-dlp arguments in `ytdlp::settings_args`, and add a test.
3. Document it in `config::EXAMPLE_CONFIG`. A test checks that the example stays valid.
4. If it's commonly used, add it to `fields::FIELDS` (it then appears in both the terminal
   menu and the window) and/or a flag in `main.rs`.

## UX principles

- Zero required configuration. The menu should explain itself.
- Errors say what went wrong *and* what to do next (`Error::new(kind, msg, Some(hint))`).
  Don't show raw yt-dlp output unless `--verbose` is used.
- Exit codes are stable (`error.rs`, listed in the README): 0 ok, 1 generic, 2 usage,
  3 missing yt-dlp/ffmpeg, 4 nothing downloaded, 5 partial failure, 6 config error,
  130 cancelled. Never renumber them.
- Never overwrite files unless the user asks (`--no-overwrites` is the default).
- Esc goes back in menus, and Ctrl+C quits cleanly and restores the cursor.

## Development

```sh
cargo build                 # debug build → target/debug/antimony and antimony-gui
cargo test                  # unit + headless window tests, no network or display needed
cargo clippy --all-targets  # should report no warnings (also with --no-default-features)
cargo fmt
cargo build --release       # small, stripped binaries → target/release/
cargo build --no-default-features   # CLI only, skips compiling egui
cd android && ./gradlew testDebugUnitTest assembleDebug -Pantimony.abis=arm64-v8a  # Android (needs SDK/NDK + cargo-ndk)
```

- Keep tests offline. `settings_args`, config parsing/merging, preset parsing, and progress
  line parsing are all pure and easy to test. Window tests (`gui/app.rs`) point
  `ytdlp_path` at a fake shell script that prints the `antimony-*` lines. Their
  accessibility check fails on unlabeled widgets, so use `.labelled_by(label.id)`.
- Android tests (`android/app/src/test`) run under Robolectric with the library built for the
  host (`buildRustHost`) and write PNGs of each screen to `android/app/build/screenshots/`;
  look at them after UI changes. There's no emulator in CI.
- For manual end-to-end checks without touching the real config or data dirs, set
  `XDG_CONFIG_HOME` and `XDG_DATA_HOME` to a temporary directory. For real downloads, use
  freely licensed videos (e.g. Blender's Big Buck Bunny, `aqz-KE-bpKQ`).

## Notes

- yt-dlp changes often to keep up with YouTube. If downloads break, the fix is usually
  `antimony --update`, so error hints should point there.
- The tool is meant for content the user has the right to download. Don't add features
  whose purpose is bypassing DRM or access controls.
