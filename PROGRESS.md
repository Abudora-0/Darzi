# Progress

Version 1.0.0, 22 December 2026. All parts of the brief are built. Installer: `src-tauri/target/release/bundle/nsis/Darzi_1.0.0_x64-setup.exe` (179 MB).

## Automatic tests

| Suite | Result |
| --- | --- |
| Cut | 7 of 7 pass |
| Join | 3 of 3 pass |
| Convert, images, PDF, Office, cut-off recordings | 8 of 8 pass |
| Record, replay, speed test, missing source | 4 of 4 pass |
| Sound buffer | 1 of 1 passes |

## Checked in the installed app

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

- Microphone recording. The code path is the same as for system sound, but no microphone was recorded.
- Recording a real game, two displays, other graphics cards, and a PC without Office.
- Recordings longer than about half a minute.

## Known on the test PC

- 60 fps at 1080p gave 32 to 56 frames a second depending on what else was running, so the app picked 30 fps and Light.
- The installer is not signed, so SmartScreen may warn.
