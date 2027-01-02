<p align="center">
  <img src="src-tauri/icons/128x128.png" width="104" alt="Darzi logo: a disc cut in two halves on a marigold square">
</p>

<h1 align="center">Darzi</h1>

<p align="center">Cut, join, convert and record video on your own PC.</p>

<p align="center">
  <a href="https://darzi-video.vercel.app">Website</a> |
  <a href="https://darzi-video.vercel.app/download">Download for Windows</a> |
  <a href="https://darzi-video.vercel.app/docs">Docs</a> |
  <a href="#build-it-yourself">Build it yourself</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-1.3.0-0b6a60" alt="Version 1.3.0">
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-271a15" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&logoColor=white" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Rust-engine-b7410e?logo=rust&logoColor=white" alt="Rust engine">
  <img src="https://img.shields.io/badge/React-interface-149eca?logo=react&logoColor=white" alt="React interface">
  <img src="https://img.shields.io/badge/FFmpeg-bundled-1f7a45?logo=ffmpeg&logoColor=white" alt="FFmpeg bundled">
  <img src="https://img.shields.io/badge/works-offline-271a15" alt="Works offline">
  <img src="https://img.shields.io/badge/license-PolyForm%20Noncommercial-0b6a60" alt="PolyForm Noncommercial license">
</p>

<p align="center">
  <b>English</b> |
  <a href="docs/i18n/README.ur.md">اردو</a> |
  <a href="docs/i18n/README.hi.md">हिन्दी</a> |
  <a href="docs/i18n/README.es.md">Español</a> |
  <a href="docs/i18n/README.zh-CN.md">简体中文</a> |
  <a href="docs/i18n/README.ar.md">العربية</a> |
  <a href="docs/i18n/README.fr.md">Français</a> |
  <a href="docs/i18n/README.pt-BR.md">Português</a>
</p>

Darzi (Urdu for tailor) is a Windows desktop app that cuts, joins, converts and records video. Everything runs on your PC: no account, no uploads, no tracking. Original files are never changed.

![Cut tab with two kept segments on the timeline](docs/images/cut.webp)

## What it does

### Cut

Mark one or more parts and export them as separate files or joined. Fast copies the stream, so each start moves back to the previous keyframe, and the real shift is shown before you export. Precise is frame-exact and re-encodes only the edges where that is reliable. Where it is not, the whole segment is re-encoded and the app says why. P plays only the kept parts before you export, and Ctrl+Z takes back any change to the marks.

- Skip silent parts listens to the video and marks everything except the pauses.
- Split at scenes looks for the places where the picture changes and marks each scene.
- Swap keeps what you did not mark and drops what you did.
- Save frame (F) writes the picture on screen as a PNG at full size.
- Besides video, a cut can be saved as a GIF of up to 2 minutes, or as sound only in MP3, M4A, WAV or FLAC.
- Undo and redo work for every mark, and the segments of a file are still there when you open it again.

### Join

Drop clips of any size, rate or format. Each one is marked Copy or Normalize with the reason. Shapes that do not match get bars, a blurred fill or a crop, with a live preview. Missing sound becomes silence, sideways phone clips are turned upright, HDR becomes SDR. Every joined file is checked, and if copying gave a bad result Darzi normalizes all clips and tries again.

- Photos can stand between the clips, for 2 to 10 seconds each.
- Clips can meet in a straight cut, a dissolve or a fade through black.
- A song can play under the whole video, with its own volume. It starts over when it is too short and fades out at the end.

### Convert

Reads what a file really is and offers only the outputs that work.

| Kind | Formats |
| --- | --- |
| Video | MKV, MP4, MOV, AVI, WebM, remuxed without re-encoding when possible, and GIF up to 2 minutes |
| Video, Small MP4 | H.264 up to 1080p, for sending a large video |
| Video, Fit size | An MP4 that stays under 10, 16, 25, 50 or any other number of MB |
| Video, Adjust | Crop, turn, text on the picture (Urdu and Arabic too), burned in SRT, VTT or ASS subtitles, with a picture of the result |
| Video and audio, Adjust | Half to four times the speed, volume, evened out or muted sound, fade in and out |
| Audio | MP3, WAV, FLAC, M4A, also pulled out of video |
| Images | PNG, JPG, WebP, BMP, TIFF, ICO with several sizes in one file |
| Office | Word, Excel and PowerPoint to PDF, through the Office you have installed |
| PDF | Merge, split, pages to images, images to PDF |

Settings made for one file can be given to all others of its kind.

### Record

A display, a window or a region, with system sound and microphone as separate switches. Instant replay keeps the last 15 seconds to 2 minutes and is off until you turn it on. Markers become chapters and show up on the Cut timeline.

| Default hotkey | Does |
| --- | --- |
| F9 | Start or stop recording |
| F10 | Save the last moments, while instant replay is on |
| F11 | Drop a marker, while recording |

A short tone tells you a hotkey worked while a game or another program is in front. It can be turned off.

No game injection: recording uses the Windows display capture only. If a game records as black, set it to borderless windowed.

### Look

Light, dark or the same as Windows, in Settings.

## How it works

<p align="center">
  <img src="docs/images/how-it-works.svg" alt="Darzi reads the file with ffprobe, tests each encoder, writes the cut to a temporary folder, checks it and only then gives it its name.">
</p>

The window is drawn with React. The work is done in Rust, which starts FFmpeg and ffprobe as separate programs.

1. ffprobe reads what a file really is, so Darzi can offer only the actions that will work on it.
2. At start, Darzi tries each hardware encoder with a short real encode. It prefers Intel Quick Sync, then any other that passed, then x264 on the processor.
3. Each job writes to a temporary folder beside the destination. The result is checked and only then renamed into place, so your originals and any older files stay as they are.
4. Cancel stops FFmpeg and removes the temporary folder. If Darzi closes or crashes, Windows ends every program it started.
5. A recording goes to disk about once a second as MKV and becomes an MP4 when you stop. After a crash, the MKV is still there.

[docs/how-it-works.md](docs/how-it-works.md) goes through each engine and its limits.

## Install

[Download the installer](https://darzi-video.vercel.app/download) (181 MB) and run it. It installs for the current user and needs no admin rights. The installer is not signed, so Windows SmartScreen may show a warning the first time. How to use the app is in the [docs](https://darzi-video.vercel.app/docs).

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

## Contributing

Bug reports, ideas and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to send one, and the [code of conduct](CODE_OF_CONDUCT.md) applies to everyone taking part. Please report security problems the way [SECURITY.md](SECURITY.md) describes.

## More

- [Progress and test results](PROGRESS.md)

## License

Darzi's own code is released under the [PolyForm Noncommercial License 1.0.0](LICENSE). You can use, change and share it for free for noncommercial purposes. Selling it or using it commercially is not allowed. FFmpeg is a separate program under its own license. The build in the installer is GPL version 3. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) says which build it is and where its source is.
