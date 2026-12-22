# Darzi

Personal Windows desktop app that cuts, joins, converts and records video. Local, offline, no accounts, no telemetry.

## Stack
- Tauri 2 (Rust in `src-tauri`), React + TypeScript + Vite (`src`)
- FFmpeg and ffprobe as sidecars in `src-tauri/binaries` (not in git, run `scripts/setup-ffmpeg.ps1`)
- Plain CSS with variables in `src/styles`. No UI kit. Fonts are local in `public/fonts`.
- The approved UI is in `design/`. Its names, durations and sizes are sample data: never hardcode them.

## Rules
- Never overwrite or modify a source file. Write to a temp folder, validate, then rename. On a name clash add a number.
- Every job has real progress, cancel, and a readable error with a copy log button. Cancel kills FFmpeg and removes temp files.
- Check free disk space before big jobs.
- Paths may hold spaces, Urdu text and very long names. Pass arguments as arrays, never through a shell string.
- Default output: MP4, H.264, AAC, in the source folder.
- Encoder order: Intel Quick Sync, then any other hardware encoder that passes a real test encode, then libx264 veryfast.
- Low idle CPU and RAM. No background work unless instant replay is on.
- Recording uses Windows display capture only. Never inject into or hook a game. The UI says "No game injection" and never promises anti-cheat safety.
- Office automation opens files read-only and hidden, has a timeout, and never closes or changes Office windows the user has open.
- PDF to Word is out of scope.
- Keyboard focus visible, labels on icon buttons, respect reduced motion.
- Native controls must match the theme.
- No em dashes anywhere: code, comments, UI text, docs, commits.
- No AI author, co-author or attribution in commits.
- Record red #D8344B is for recording only.

## Commands
- `npm run tauri dev` runs the app
- `npm run tauri build` makes the installer
- `npm run testdata` generates the test clips into `testdata/`
- `cargo test --manifest-path src-tauri/Cargo.toml` runs the engine tests against those clips
- Keep `CARGO_BUILD_JOBS` low on this machine (8 GB RAM). Progress is tracked in `PROGRESS.md`.
