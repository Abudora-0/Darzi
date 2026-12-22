// Test clips. Each has a white flash and a 1 kHz beep in the first 0.1 s of every second, so A/V sync can be measured.
import { execFile } from "node:child_process";
import { mkdirSync, existsSync, writeFileSync } from "node:fs";
import { promisify } from "node:util";
import { docx, pptx, xlsx } from "./office-files.mjs";

const run = promisify(execFile);
mkdirSync("testdata", { recursive: true });

const flash = "drawbox=c=white:t=fill:enable='lt(mod(t,1),0.1)'";
const video = (size, rate, seconds) => ["-f", "lavfi", "-i", `testsrc2=s=${size}:r=${rate}:d=${seconds},${flash}`];
const audio = (seconds, rate = 48000) => ["-f", "lavfi", "-i", `aevalsrc='0.5*sin(2*PI*1000*t)*lt(mod(t,1),0.1)':s=${rate}:d=${seconds}`];
const x264 = (gop) => ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", String(gop), "-sc_threshold", "0", "-threads", "2"];
const aac = ["-c:a", "aac", "-b:a", "128k"];

const clips = {
  "4k60_hevc.mkv": [...video("3840x2160", 60, 4), ...audio(4), "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-x265-params", "log-level=error:pools=2", ...aac],
  "1080p30_h264.mp4": [...video("1920x1080", 30, 12), ...audio(12), ...x264(60), ...aac],
  "portrait_1080x1920.mp4": [...video("1080x1920", 30, 5), ...audio(5), ...x264(60), ...aac],
  "720p60.mkv": [...video("1280x720", 60, 6), ...audio(6, 44100), ...x264(120), ...aac],
  "old_360p25.avi": [...video("640x360", 25, 5), ...audio(5), "-c:v", "mpeg4", "-q:v", "4", "-c:a", "libmp3lame"],
  "no_audio.mp4": [...video("1920x1080", 30, 4), ...x264(60)],
  "اردو ویڈیو clip 01.mp4": [...video("1280x720", 30, 5), ...audio(5), ...x264(45), ...aac],
  "vfr.mp4": [...video("1280x720", 60, 6), ...audio(6), "-vf", "select='if(lt(t,3),1,not(mod(n,3)))'", "-fps_mode", "vfr", ...x264(120), ...aac],
  "hdr10.mkv": [...video("1920x1080", 30, 3), ...audio(3), "-vf", "format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc", "-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error:pools=2", "-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc", ...aac],
};

const ffmpeg = async (name, args) => {
  if (existsSync(`testdata/${name}`)) return;
  await run("ffmpeg", ["-hide_banner", "-loglevel", "error", "-n", ...args, `testdata/${name}`]);
  console.log("made", name);
};

// Two at a time keeps an 8 GB laptop usable.
const queue = Object.entries(clips);
await Promise.all([0, 1].map(async () => {
  for (let next = queue.shift(); next; next = queue.shift()) await ffmpeg(...next);
}));
await ffmpeg("rotated_phone.mp4", ["-display_rotation", "90", "-i", "testdata/1080p30_h264.mp4", "-t", "5", "-c", "copy"]);

writeFileSync("testdata/report.docx", docx());
writeFileSync("testdata/sheet.xlsx", xlsx());
writeFileSync("testdata/slides.pptx", pptx());
