# Darzi

Darzi (Urdu for tailor) is a Windows desktop app that cuts, joins, converts and records video. Everything runs on your PC: no account, no uploads, no tracking. Original files are never changed.

![Cut tab with two kept segments on the timeline](docs/images/cut.webp)

## What it does

**Cut.** Mark one or more parts and export them as separate files or joined. Fast copies the stream, so each start moves back to the previous keyframe, and the real shift is shown before you export. Precise is frame-exact and re-encodes only the edges where that is reliable. Where it is not, the whole segment is re-encoded and the app says why. P plays only the kept parts before you export, and Ctrl+Z takes back any change to the marks.

- **Skip silent parts** listens to the video and marks everything except the pauses.
- **Save frame** (F) writes the picture on screen as a PNG at full size.
- **GIF** is one of the output formats, for clips up to 2 minutes.
- Undo and redo work for every mark, and the segments of a file are still there when you open it again.

**Join.** Drop clips of any size, rate or format. Each one is marked Copy or Normalize with the reason. Shapes that do not match get bars, a blurred fill or a crop, with a live preview. Missing sound becomes silence, sideways phone clips are turned upright, HDR becomes SDR. Every joined file is checked, and if copying gave a bad result Darzi normalizes all clips and tries again.

**Convert.** Reads what a file really is and offers only the outputs that work.

| Kind | Formats |
| --- | --- |
| Video | MKV, MP4, MOV, AVI, WebM, remuxed without re-encoding when possible, and GIF up to 2 minutes |
| Video, Small MP4 | H.264 up to 1080p, for sending a large video |
| Video, Fit size | An MP4 that stays under 10, 16, 25, 50 or any other number of MB |
| Video and audio, Adjust | Turn, half to four times the speed, evened out or muted sound |
| Audio | MP3, WAV, FLAC, M4A, also pulled out of video |
| Images | PNG, JPG, WebP, BMP, TIFF, ICO with several sizes in one file |
| Office | Word, Excel and PowerPoint to PDF, through the Office you have installed |
| PDF | Merge, split, pages to images, images to PDF |

**Record.** A display, a window or a region, with system sound and microphone as separate switches. Instant replay keeps the last 15 seconds to 2 minutes and is off until you turn it on. Markers become chapters and show up on the Cut timeline.

| Default hotkey | Does |
| --- | --- |
| F9 | Start or stop recording |
| F10 | Save the last moments, while instant replay is on |
| F11 | Drop a marker, while recording |

A short tone tells you a hotkey worked while a game or another program is in front. It can be turned off.

No game injection: recording uses the Windows display capture only. If a game records as black, set it to borderless windowed.

## Install

Build the installer as described below and run it. It installs for the current user and needs no admin rights. The installer is not signed, so Windows SmartScreen may show a warning the first time. How to use the app is in the [guide](https://darzi-sand.vercel.app/docs).

Needs Windows 10 version 2004 or newer, or Windows 11, with the WebView2 runtime (part of Windows 11 and of current Windows 10). Office files need Microsoft Office on the same PC.

## Build it yourself

You need Node.js 22 or newer, Rust with the MSVC toolchain, and a full build of FFmpeg from December 2026 or later. FFmpeg 9.1 and older are too old: they record nothing from a window that stands still. Until the next release has the fix, use a [git build](https://www.gyan.dev/ffmpeg/builds/). Darzi ships with `2026-12-21-git-2d91dece3c`.

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts/setup-ffmpeg.ps1 -From C:\path\to\ffmpeg\bin
npm run tauri dev
```

`setup-ffmpeg.ps1` copies `ffmpeg` and `ffprobe` from that folder, or from `PATH` without `-From`, into `src-tauri/binaries`. They are not in git because of their size.

```powershell
npm run tauri build
```

The installer lands in `src-tauri/target/release/bundle/nsis`. Its look comes from `src-tauri/installer`: `hooks.nsh` themes the pages and `python scripts/installer-art.py` redraws the pictures. On a PC with 8 GB of memory, set `CARGO_BUILD_JOBS` to 2 or 3 first.

## Tests

```powershell
npm run testdata
cargo test --manifest-path src-tauri/Cargo.toml -- --test-threads=1
```

The tests make real files with FFmpeg and measure the results. The Office tests need Office. The recorder tests capture your screen for a few seconds.

## More

- [How it works](docs/how-it-works.md): the design of each engine and its limits
- [Progress and test results](PROGRESS.md)

FFmpeg is a separate program under its own license. The build used here is GPL, so follow the GPL terms if you ever pass the installer on.
