# How it works

React draws the screens. Rust does the work and starts FFmpeg and ffprobe as child processes with arguments passed as a list, never through a shell.

## Jobs

Every job runs through `job.rs`.

- Output is written to a temporary `.darzi-...` folder next to the destination, checked, then renamed into place. If the name is taken, a number is added.
- Cancel kills FFmpeg and removes that folder.
- All child processes belong to a Windows job object, so none survives if Darzi is closed or crashes.
- Free disk space is checked before big jobs.
- An error shows one readable sentence and a button that copies the full log.
- Exports run at a lower priority so other programs stay responsive. Previews do not, because you are waiting for them.
- The PC does not go to sleep during a job, and the taskbar button shows the progress.

Only one Darzi runs at a time. Starting it again brings the open window forward.

## Encoders

At start Darzi runs a short real encode with each hardware encoder. The order is Intel Quick Sync, then any other hardware encoder that passed, then x264 on the CPU.

## Cut

Fast copies packets from the keyframe at or before the mark. Precise encodes the frames before the first keyframe and after the last one, copies the middle, and stitches the parts on an exact frame grid. This is used for H.264 sources with a constant frame rate, where it is reliable. For other codecs, variable frame rates and interlaced video the whole segment is encoded, and the note beside the segments gives the reason.

With more than 8 segments the source is opened once instead of once per segment, and the filter graph goes to FFmpeg in a file, because a long one does not fit on a Windows command line.

Skip silent parts measures loudness in slices of 20 ms against the loud parts of the same video, so quiet recordings work too. Each kept part gets 0.12 s of room on both sides. It turns on Precise mode, because a fast cut starts at the keyframe before the mark and would bring the pause back.

Split at scenes compares every picture with the one before it at a height of 180 pixels (the `scdet` filter of FFmpeg). Two changes less than half a second apart count as one. It turns on Precise too, or each scene would start with the end of the last one.

Sound only is cut to the sample with the same filters as the sound of a Precise cut and encoded once.

A GIF is made in two passes, one to choose 256 colors and one to draw. A single pass would keep every frame in memory.

A file the built-in player cannot show gets a small cached preview. It is copied if the player accepts the codec and encoded if not. Exports always read the original.

## Join

A clip is copied only if codec, parameters, size, rate, pixel format and rotation match the target. All others are normalized. Sound from every clip is cut to the exact length of its picture and encoded once as one track, so it cannot drift from clip to clip.

A dissolve is a short piece of its own, 0.6 s long, made from the end of one clip and the start of the next. The rest of both clips stays a plain piece, so only two files are ever open at once. The sound of the clips is crossed over for the same number of samples. A video gets shorter by 0.6 s for each dissolve. With a dissolve or a fade through black every clip is normalized, because a copied picture cannot be changed.

A photo is one picture repeated at the target rate. Music is mixed under the finished sound in the last step, with a limiter so that the sum cannot crackle.

## Fit size and Adjust

Fit size works out how many bits the limit leaves, picks the largest picture those bits are enough for, and encodes in two passes with x264. Hardware encoders miss a wanted size by too much. The result is measured, and encoded again with fewer bits if it is over the limit.

Adjust makes all its changes in one encode, in this order: crop, turn, subtitles, text, speed, fades. The picture shown beside the options comes from the same filters. Text and subtitles are drawn by libass, which joins Urdu and Arabic letters as it should. Subtitles are first copied as UTF-8 into the temporary folder, since old files use other encodings. When only the sound changes, the picture is copied.

## Office

Darzi starts its own hidden Office process, opens the file read-only, exports the PDF and closes only that process. There is a timeout. Office windows you have open are left alone.

## Record

- Displays and regions use the Windows desktop duplication API, windows use Windows Graphics Capture. Both are built into FFmpeg. Nothing is loaded into another program.
- Windows sends no picture while a window stands still. FFmpeg then repeats the last one (`dup_frames`), so the file keeps its length. Builds without that option record nothing, and `setup-ffmpeg.ps1` refuses them.
- Sound is read from WASAPI in Rust, placed on the same clock as the pictures and mixed into one track.
- The recording is an MKV that is written to disk about once a second. After you stop, it is copied into an MP4, and the MKV is removed only once the MP4 has been checked. After a crash the MKV stays in the recordings folder and can be cut, joined or converted.
- Instant replay writes short pieces to disk and deletes the old ones. Saving puts the last pieces together without encoding again.

## PDF

A PDF that is only protected against changes can still be saved as images. Merging and splitting it is refused, as is any PDF locked with a password. JPG files go into a PDF as they are, without a second compression.

## Known limits

- Precise cuts and joins keep only the first sound track of a video that has more than one. Fast cuts keep them all. After a cut, Darzi says when a sound track or subtitles were left out.
- PDF to Word is not supported.
- A game in exclusive full screen may record as black. Borderless windowed works.
- Windows that draw only when something changes give fewer frames, which are repeated to keep a steady rate.
- Subtitles that MP4 cannot hold are dropped, with a warning before you start.
- The interface is in English.
