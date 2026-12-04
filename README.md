# antimony

Download music and videos from YouTube. Run `antimony` and pick options from a menu, or use
one command when you know what you want. It's built on [yt-dlp](https://github.com/yt-dlp/yt-dlp),
and every default can be changed if you like to tinker.

## Install

```sh
cargo install --path .                          # antimony and antimony-gui
cargo install --path . --no-default-features    # just the command-line tool
```

antimony doesn't need Python. The first time you download
something, it offers to fetch [yt-dlp](https://github.com/yt-dlp/yt-dlp) for you. You'll
also need [ffmpeg](https://ffmpeg.org/) (`sudo pacman -S ffmpeg`, `sudo apt install ffmpeg`,
`brew install ffmpeg`, or `winget install ffmpeg`).

## On Android

Get the APK from the releases page (`…-android-arm64-v8a.apk` fits almost every phone). In the
YouTube app, tap **Share → antimony**, or copy a link and tap **Paste link**, then
**Download**. yt-dlp and ffmpeg are built in, and files go to your Music or Movies folder.
Settings, presets and the config file work as on a computer. See
[android/README.md](android/README.md).

## Use the window

Run `antimony-gui`, copy a YouTube link in your browser, and press **Ctrl+V** in the
window (or click *Paste link*). The link appears in a list with its thumbnail, title,
channel and length. Paste as many as you like; they stack up, and the **×** next to one takes it off
the list. Choose **Music** or **Video**, then **Download all** downloads every link in the
list, one after another, each with its own progress bar and a *Show in folder* button when
it's done. Links you paste during a download join the queue.

- **Settings** has the same options as the terminal menu and saves them to the same config
  file, so the window and the command line always agree.
- **Tools** shows where yt-dlp and ffmpeg are and can install or update yt-dlp.
- **Advanced** (on the Download tab) takes extra yt-dlp arguments and shows the exact
  command that will run.
- `antimony-gui <links>` opens with those links already filled in.

## Use the terminal menu

```
$ antimony

  antimony 0.2.0  YouTube music & video downloader

? What would you like to do? ›
❯ Download music
  Download video
  Download with a preset
  Settings
  Update yt-dlp
  Quit
```

Use the arrow keys to move, Enter to choose, and Esc to go back.

## Or use one command

```sh
antimony <url>                 # best-quality mp3 → ~/Music
antimony -v <url>              # best-quality mp4 → ~/Videos
antimony -p opus <playlist>    # a whole playlist as opus
antimony -f flac -o ~/Lossless <url>
antimony -a urls.txt           # one link per line ('-' reads stdin)
antimony --help                # all options
```

## Customizing

- **Settings menu:** formats, quality, folders, tags, cover art, subtitles, and more.
- **Compatibility mode** (`--compat`, `-p compat`, or the Settings menu): for picky Bluetooth
  speakers, car stereos and old players. It always makes a plain constant-bitrate mp3
  (44.1 kHz stereo, ID3v2.3 tags, small JPEG cover art, no chapters) or an H.264/AAC mp4,
  with file names that FAT32 USB sticks and SD cards accept.
- **Config file:** choose *Settings → Edit config file*, or edit
  `~/.config/antimony/config.toml` directly. It comes fully commented.
- **Presets:** run `antimony --list-presets`. You can define your own under `[presets.<name>]`.
- **File names:** use [yt-dlp output templates](https://github.com/yt-dlp/yt-dlp#output-template)
  (`-t` or `output_template`).
- **Raw yt-dlp arguments:** set `extra_args = [...]` in the config file, or pass them after
  `--` (`antimony <url> -- --limit-rate 2M`).
- **See what will run:** `antimony --dry-run <url>` prints the exact yt-dlp command.
- **For scripts:** `--json` prints one JSON object per finished file, and `--quiet` prints
  only errors.

Settings are applied in this order, and later ones win: defaults → config file → preset →
command-line flags.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | Unexpected error |
| 2 | Usage error (bad flags or arguments) |
| 3 | yt-dlp or ffmpeg missing |
| 4 | Nothing was downloaded |
| 5 | Some items in a batch or playlist failed |
| 6 | Config error |
| 130 | Cancelled (Ctrl+C) |

## Development

```sh
cargo test
cargo clippy --all-targets
cargo fmt
```

The Android app is in `android/` (Gradle; see [android/README.md](android/README.md)).

## License

MIT. See [LICENSE](LICENSE).
