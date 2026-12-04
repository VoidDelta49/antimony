# antimony for Android

The same antimony, on a phone: share a video from the YouTube app (or paste a link), pick
Music or Video, and tap Download. Files land in your phone's Music or Movies folder, where
music and gallery apps find them.

The app has the same three tabs as the desktop window:

- **Download**: the list of links with thumbnails, titles and progress; Music/Video; a preset
  picker; and under *Advanced*, extra yt-dlp arguments and the exact command that will run.
- **Settings**: the same settings as the terminal menu and the desktop window, plus
  *Edit config file (advanced)* for presets, `extra_args` and everything else. The config file
  has the same format as on a computer.
- **Tools**: update yt-dlp, the list of presets, and where the config file is.

Downloads keep going with the screen off (with a notification you can stop them from).

## Install

Download an APK from the [releases page](../../releases):

| File | For |
|------|-----|
| `antimony-…-android-arm64-v8a.apk` | Almost every phone from the last ten years. Start here. |
| `antimony-…-android-armeabi-v7a.apk` | Old 32-bit phones |
| `antimony-…-android-x86_64.apk` | Emulators and Chromebooks |
| `antimony-…-android-universal.apk` | Any of the above (much bigger) |

Open it on your phone and allow installing from your browser or file manager when asked.
Android 7.0 or newer. Nothing else to install: yt-dlp, Python and ffmpeg come inside the app.

## How it works

- The Kotlin app (Jetpack Compose) draws the screens. Everything else comes from the antimony
  library (`../src`), compiled for Android: settings and the config file, presets, the
  yt-dlp arguments (`ytdlp::settings_args`), progress parsing and error messages. The app calls
  it through one JNI function that passes JSON (`src/mobile.rs` in the library,
  `rust/` here for the glue).
- yt-dlp runs with its own Python, and ffmpeg alongside it, packaged by
  [youtubedl-android](https://github.com/JunkFood02/youtubedl-android).
- yt-dlp writes into the app's private storage; each finished file is then moved into shared
  storage through MediaStore (no storage permission needed on Android 10+). Android only
  allows its standard folders there, so `~/Music` stays `Music`, `~/Videos` becomes `Movies`,
  and any other folder goes inside Music or Movies (`mobile::shared_dir`).
- `~` in other settings (such as `archive_file`) means the app's private storage.

## Build

You need the Android SDK and NDK (Android Studio installs both), a JDK 17+, Rust with the
Android targets, and [cargo-ndk](https://github.com/bbqsrc/cargo-ndk):

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/<version>

cd android
./gradlew assembleDebug -Pantimony.abis=arm64-v8a   # quick: one ABI → app/build/outputs/apk/debug/
./gradlew assembleRelease                           # all ABIs, shrunk → app/build/outputs/apk/release/
./gradlew testDebugUnitTest                         # JVM tests; pictures of each screen in app/build/screenshots/
```

Gradle builds the Rust library itself (task `buildRust`). The tests run the real screens and
the real library on your computer (Robolectric), without a phone or emulator.

## Release signing

Pushing a version tag builds the APKs in `.github/workflows/release.yml`. To sign them with
your own key, so that each release installs over the last one, make a key once and keep it
safe (losing it means users must uninstall to update):

```sh
keytool -genkeypair -v -keystore antimony-release.jks -alias antimony \
  -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 antimony-release.jks   # on macOS: base64 -i antimony-release.jks
```

Then add these repository secrets (Settings → Secrets and variables → Actions):
`ANDROID_KEYSTORE_BASE64` (the base64 text), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`
(`antimony` above) and `ANDROID_KEY_PASSWORD`. Without them the release is signed with a
throwaway debug key.

To sign a local release build, set `ANDROID_KEYSTORE` (the file's path) and the three
password/alias variables before running Gradle.
