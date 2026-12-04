# Changelog

## 0.3.0

### New: antimony for Android

- An Android app with the same Download / Settings / Tools tabs as the desktop window, made
  for phones. Share a video from the YouTube app to antimony (or paste a link), pick Music or
  Video, and tap Download. yt-dlp and ffmpeg are built in, so there's nothing else to
  install. Files go to your phone's Music or Movies folder.
- Settings, presets and the config file work as on a computer, and the config file has the
  same format, so you can copy it across.
- Downloads keep going with the screen off, with a progress notification you can stop them
  from, and a notification when they're all done.
- Finished files can be opened or shared straight from the list; a link that failed has a
  *Try again* button.
- Get the APK from the release assets: `…-android-arm64-v8a.apk` fits almost every phone.
  See [android/README.md](android/README.md).

### Improvements

- Links typed without `https://` work everywhere: `antimony youtu.be/abc`, in batch files
  (`-a`), and in the menu.
- The menu accepts whatever you paste: several links at once, links separated by commas, or a
  whole message with links in it. If there's no YouTube link in it, it says so and asks
  again, instead of passing the text to yt-dlp.
- The desktop window and the Android app share the code that splits extra yt-dlp arguments,
  so quoting works the same in both.

## 0.2.0

First release: the `antimony` command-line tool and terminal menu, and the `antimony-gui`
desktop window, for Linux, Windows and macOS.
