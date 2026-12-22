# How it works

React draws the screens. Rust does the work and starts FFmpeg and ffprobe as child processes with arguments passed as a list, never through a shell.

## Jobs

Every job runs through `job.rs`.

- Output is written to a temporary `.darzi-...` folder next to the destination, checked, then renamed into place. If the name is taken, a number is added.
- Cancel kills FFmpeg and removes that folder.
- All child processes belong to a Windows job object, so none survives if Darzi is closed or crashes.
- Free disk space is checked before big jobs.
- An error shows one readable sentence and a button that copies the full log.

## Encoders

At start Darzi runs a short real encode with each hardware encoder. The order is Intel Quick Sync, then any other hardware encoder that passed, then x264 on the CPU.

## Cut

Fast copies packets from the keyframe at or before the mark. Precise encodes the frames before the first keyframe and after the last one, copies the middle, and stitches the parts on an exact frame grid. This is used for H.264 sources, where it is reliable. For other codecs the whole segment is encoded.

A file the built-in player cannot show gets a small cached preview. Exports always read the original.

## Join

A clip is copied only if codec, parameters, size, rate, pixel format and rotation match the target. All others are normalized. Sound from every clip is cut to the exact length of its picture and encoded once as one track, so it cannot drift from clip to clip.

## Office

Darzi starts its own hidden Office process, opens the file read-only, exports the PDF and closes only that process. There is a timeout. Office windows you have open are left alone.

## Record

- Displays and regions use the Windows desktop duplication API, windows use Windows Graphics Capture. Both are built into FFmpeg. Nothing is loaded into another program.
- Sound is read from WASAPI in Rust, placed on the same clock as the pictures and mixed into one track.
- The recording is an MKV that is written to disk about once a second. After you stop, it is copied into an MP4, and the MKV is removed only once the MP4 has been checked. After a crash the MKV stays in the recordings folder and can be cut, joined or converted.
- Instant replay writes short pieces to disk and deletes the old ones. Saving puts the last pieces together without encoding again.

## Known limits

- PDF to Word is not supported.
- A game in exclusive full screen may record as black. Borderless windowed works.
- Windows that draw only when something changes give fewer frames, which are repeated to keep a steady rate.
- Subtitles that MP4 cannot hold are dropped, with a warning before you start.
- The interface is in English.
