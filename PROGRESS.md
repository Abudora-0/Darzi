# Progress

Version 1.3.0, released 2 January 2027. Installer: `src-tauri/target/release/bundle/nsis/Darzi_1.3.0_x64-setup.exe` (181 MB). Publish a release on GitHub before deploying the site, because its download link points at the release file.

## New in 1.3.0

- New colors in the app, logo, icons, installer and site, and a dark theme (Settings, Look).
- Cut: split at scenes, save only the sound (MP3, M4A, WAV, FLAC), swap kept and dropped parts, mute and speed for the preview, more keys, recent videos.
- Join: photos, dissolve and fade through black, music under the video.
- Convert, Adjust: crop, text, subtitles, volume, fades, and a picture of the result. The same settings can go to every file of a kind.
- Fixed: joining a tall phone clip with Blur fill gave green sides when the graphics card decoded it. 1.2.2 has this fault, and earlier versions probably too.
- Fixed: recordings, and HD videos without color labels in Join and Save frame, came out with slightly wrong colors.
- Fixed: removing a file in Convert left nothing chosen, previews of interlaced video had combed edges, the site named the wrong license.

## New in 1.2.2

- Fixed: recording a window that stands still gave an empty or short file, and instant replay of one could not be saved. Affected 1.2.1 and 1.2.0, probably all earlier versions too.
- Fixed: a file with no recording in it was reported as saved.
- FFmpeg is now the git build `2026-12-21-git-2d91dece3c`, because no release up to 9.1 repeats the picture of a still window. Move to a release once one lists `dup_frames` in `ffmpeg -h filter=gfxcapture`.

## New in 1.2.1

- The installer and uninstaller use the Darzi colors, fonts and logo. The app itself is the same as 1.2.0, so its tests were not run again.
- The site has a guide at https://darzi-video.vercel.app/docs.

Checked with a test copy of the installer that used another name and small dummy files: every install page, the reinstall page, uninstall, silent install and silent uninstall, all at 125% screen scale. The real 1.2.1 installer was opened to its first page and closed. It was later installed over 1.2.0: version, settings, FFmpeg files and one start and close were checked. The buttons and checkboxes in the installer are the standard Windows ones.

## New in 1.2.0

- Cut: skip silent parts, save the frame on screen as PNG, GIF export, undo and redo buttons, segments remembered per file.
- Convert: Fit size, Adjust (turn, speed, sound), GIF.
- Record: replay length of 15 s, 30 s, 1 min or 2 min.
- Cuts with more than 8 segments open the source once. 200 segments in one export work.

## New in 1.1.0

- Cut: undo and redo, P plays only the kept parts, hints when a key can do nothing, the true reason when a whole segment is re-encoded, a second try for videos the player rejects.
- Convert: Small MP4 up to 1080p. PDFs protected only against changes can be saved as images. JPGs go into a PDF without a second compression.
- Record: a tone when a hotkey works, a window is found again by its title, the screen stays on while recording.
- App: only one Darzi at a time, progress on the taskbar, no sleep during jobs, Open buttons on results, choices in Cut and Join are remembered.
- Fixed: a click on a segment edge moved it, two hotkey fields could listen at once, a running preview caused a false warning on close, chosen buttons turned unreadable on hover, previews were slow on a busy PC, the speed test could measure the encoder starting instead of the recording.

## Automatic tests

| Suite | Result |
| --- | --- |
| Cut | 7 of 7 pass |
| Crop, text, subtitles, fades, scenes, sound only, photos, transitions, music | 8 of 8 pass |
| Join, colors of tall and unlabelled clips | 5 of 5 pass |
| Convert, images, PDF, Office, cut-off recordings | 8 of 8 pass |
| Odd files: false frame rates, late sound, protected PDFs, VP8, Small MP4 | 9 of 9 pass |
| Frames, GIF, silence, many segments, Fit size, Adjust | 9 of 9 pass |
| Record, replay and its length, still windows, speed test, missing source, colors | 8 of 8 pass |
| Sound buffer, safe names, never replacing a file, silence levels, picture sizes, text files | 15 of 15 pass |

## Checked in a test copy of 1.3.0

Run in the real window with its own identifier, so the installed app and its settings were not touched: every tab in both themes at the normal and the smallest size, scenes, sound only, crop, text, subtitles, photos, music, transitions, recording preview, and exports from Cut, Adjust and Join. The 1.3.0 installer was then run silently over the installed 1.2.2: version, settings, the entry in Windows, and one start and close were checked.

## Checked in the installed 1.2.2

| Check | Result |
| --- | --- |
| Silent upgrade from 1.2.1, start | Works, settings are kept |
| Record a window that stands still for 6 s | 6.2 s with sound, 30 fps |
| Record a window that changes every 2 s | Changes at 2.03, 4.03, 6.03 and 8.03 s |
| Record a moving window and the display | 5.1 s and 4.4 s with sound |
| Instant replay of a window that stands still | Saved with sound |

All five files decode without errors.

## Checked in the installed 1.2.0, not repeated

| Check | Result |
| --- | --- |
| Silent upgrade from 1.1.0, start | Works, settings are kept |
| Skip silent parts on a clip with an Urdu name, then MP4 and GIF | 24.9 of 40 s kept, both decode without errors, the source is unchanged |
| Save frame, undo, redo, segments after a restart | Work |
| Fit size at 5 MB, Adjust at twice the speed | 4.7 MB, 20.0 s, both decode without errors |
| Instant replay set to 1 minute | Saved 61.8 s with sound, decodes without errors |

## Checked in the installed 1.1.0, not repeated

| Check | Result |
| --- | --- |
| Silent upgrade from 1.0.0, start, silent uninstall | Works, leaves no program files or registry entry |
| Precise cut, join of a wide and an upright clip, Small MP4 | Saved and decode without errors, the source is unchanged |
| Undo, play kept parts, chosen button on hover | Work |
| Start and stop a recording with F9 | Saved as MP4 with sound, decodes without errors |
| Start Darzi a second time | The second one leaves, the first comes forward |
| Idle | About 1% of one CPU core, 231 MB of memory, with the PC busy |

## Checked in the installed 1.0.0, not repeated

| Check | Result |
| --- | --- |
| Silent install, start, silent uninstall | Works, leaves no program files or registry entry |
| Record the screen while a flash and beep clip plays | Sound and picture within one frame (0 to 35 ms) over 10 s |
| Precise cut, join of 4 different clips, one with an Urdu name | Saved and decode without errors |
| 4K HEVC in Cut | Plays through the cached preview |
| Cancel a running conversion | No file and no FFmpeg process left |
| Close the app during a recording | Recording is saved as MP4 |
| Idle on the Convert tab | 0% CPU, 220 MB of memory |
| Instant replay on, 1080p 30 fps, Record tab open | About 0.9 of one CPU core, 440 MB of memory |

Killing the app during a recording and closing a recorded window were checked in the development build. Both leave a usable file.

## Not tested

- Skip silent parts on a real talk with room noise, only on generated clips.
- Saving a replay of 2 minutes.
- Uninstalling 1.2.2 or 1.3.0.
- The new FFmpeg on Nvidia and AMD cards. Only its option names were compared.
- Microphone recording. The code path is the same as for system sound, but no microphone was recorded.
- Recording a real game, two displays, other graphics cards, and a PC without Office.
- Recordings longer than about half a minute.

## Known on the test PC

- 60 fps at 1080p gave 32 to 56 frames a second depending on what else was running, so the app picked 30 fps and Light.
- The installer is not signed, so SmartScreen may warn.
