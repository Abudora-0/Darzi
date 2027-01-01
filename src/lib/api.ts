import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Video {
  codec: string;
  width: number;
  height: number;
  rotation: number;
  fps: number;
  fpsRatio: string;
  variableFps: boolean;
  pixelFormat: string;
  hdr: boolean;
}

export interface Media {
  path: string;
  name: string;
  container: string;
  duration: number;
  size: number;
  video: Video | null;
  audio: { codec: string; sampleRate: number; channels: number } | null;
  subtitles: string[];
  chapters: number[];
  /** A photo, which has no length of its own. */
  still: boolean;
}

export interface Segment {
  start: number;
  end: number;
}

export interface CutPlan {
  start: number;
  end: number;
  shift: number;
  encoded: number;
  whole: boolean;
  reason: string | null;
}

export type CutMode = "fast" | "precise";
export type Fit = "bars" | "blur" | "crop";
export type Between = "cut" | "black" | "dissolve";

export interface Target {
  width: number;
  height: number;
  fps: string;
  fit: Fit;
  between: Between;
}

export interface Music {
  path: string;
  /** Percent of its own loudness. */
  volume: number;
  /** What is left of the sound of the clips, in percent. */
  clips: number;
}

export interface Verdict {
  copy: boolean;
  differs: string[];
  handled: string[];
  upscaled: boolean;
}

export type Kind = "video" | "audio" | "image" | "word" | "excel" | "powerpoint" | "pdf" | "unknown";

export interface Choice {
  id: string;
  label: string;
  engine: string;
  warning: string | null;
}

export interface FileInfo {
  path: string;
  name: string;
  kind: Kind;
  realType: string;
  detail: string;
  transparent: boolean;
  pages: number | null;
  choices: Choice[];
}

export interface ConvertOptions {
  background: string;
  iconSizes: number[];
  pages: string;
  dpi: number;
  gif: GifOptions;
  /** Limit for "Fit size". */
  megabytes: number;
  adjust: Adjust;
}

export interface GifOptions {
  width: number;
  fps: number;
}

/** The part of the picture to keep, in shares of its width and height. */
export interface Crop {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Adjust {
  crop: Crop | null;
  /** Degrees to the right. */
  turn: number;
  speed: number;
  sound: "keep" | "even" | "mute";
  /** Percent, 100 being the loudness of the source. */
  volume: number;
  /** Seconds. */
  fadeIn: number;
  fadeOut: number;
  title: { text: string; place: "top" | "middle" | "bottom"; size: "small" | "medium" | "large" };
  /** Path of a subtitle file to draw on the picture. */
  subtitles: string | null;
}

export interface RecordSettings {
  size: "screen" | "1080" | "720";
  fps: number;
  encoder: string;
  quality: "light" | "balanced" | "high";
  systemSound: boolean;
  microphone: boolean;
  cues: boolean;
  replaySeconds: number;
}

export type Source =
  | { kind: "display"; id: string }
  | { kind: "window"; id: number; title: string }
  | { kind: "region"; display: string; x: number; y: number; width: number; height: number };

export type Theme = "system" | "light" | "dark";

export interface Settings {
  theme: Theme;
  outputDir: string | null;
  recordDir: string | null;
  recordSource: Source | null;
  record: RecordSettings;
  hotkeys: { toggle: string; replay: string; marker: string };
  captureTested: boolean;
}

export interface Display {
  id: string;
  name: string;
  width: number;
  height: number;
  main: boolean;
}

export interface RecordStatus {
  phase: "idle" | "starting" | "recording" | "saving";
  replay: boolean;
  seconds: number;
  bytes: number;
  markers: number;
  warning: string | null;
}

export interface Recording {
  name: string;
  path: string;
  size: number;
  seconds: number;
}

export interface Shelf {
  folder: string;
  free: number | null;
  recent: Recording[];
  megabytesPerMinute: number | null;
}

export interface Saved {
  replay: boolean;
  file: string | null;
  notes: string[];
  failure: Failure | null;
}

export interface Levels {
  system: number | null;
  microphone: number | null;
}

export interface SystemInfo {
  encoders: { id: string; label: string }[];
  office: boolean;
  ffmpeg: boolean;
}

export interface Output {
  files: string[];
  notes: string[];
}

export interface Failure {
  message: string;
  log: string;
  cancelled: boolean;
}

export type Work =
  | { kind: "cut"; path: string; segments: Segment[]; mode: CutMode; format: string; gif: GifOptions; joined: boolean; outputDir: string | null }
  | { kind: "join"; paths: string[]; photoSeconds: number; music: Music | null; target: Target; format: string; name: string; outputDir: string | null }
  | { kind: "convert"; path: string; to: string; options: ConvertOptions; outputDir: string | null }
  | { kind: "combine"; paths: string[]; background: string; outputDir: string | null }
  | { kind: "frame"; path: string; time: number; outputDir: string | null }
  | { kind: "preview"; path: string; encode: boolean };

export const api = {
  systemInfo: () => invoke<SystemInfo>("system_info"),
  openClip: (path: string) => invoke<{ media: Media; keys: number[] }>("open_clip", { path }),
  probe: (path: string) => invoke<Media>("probe_media", { path }),
  cutPlan: (path: string, segments: Segment[], mode: CutMode) => invoke<CutPlan[]>("cut_plan", { path, segments, mode }),
  joinVerdicts: (paths: string[], target: Target) => invoke<Verdict[]>("join_verdicts", { paths, target }),
  detect: (path: string) => invoke<FileInfo>("detect_file", { path }),
  thumbnail: (path: string, time: number) => invoke<string>("thumbnail", { path, time }).then(convertFileSrc),
  still: (path: string, time: number) => invoke<string>("still_frame", { path, time }).then(convertFileSrc),
  /** A JPG of one picture with the changes applied. */
  adjustLook: (path: string, adjust: Adjust, time: number) => invoke<ArrayBuffer>("adjust_look", { path, adjust, time }),
  waveform: (path: string) => invoke<{ per_second: number; peaks: number[] }>("waveform", { path }),
  cancel: (id: string) => invoke<void>("cancel_job", { id }),
  hasJobs: () => invoke<boolean>("has_jobs"),
  settings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  reveal: (path: string) => invoke<void>("reveal", { path }),
  open: (path: string) => invoke<void>("open_file", { path }),
  recordSources: () => invoke<{ displays: Display[]; windows: { id: number; title: string; width: number; height: number }[] }>("record_sources"),
  sourcePreview: (source: Source) => invoke<ArrayBuffer>("source_preview", { source }),
  recordToggle: () => invoke<void>("record_toggle"),
  recordStatus: () => invoke<RecordStatus>("record_status"),
  recordShelf: () => invoke<Shelf>("record_shelf"),
  setReplay: (on: boolean) => invoke<void>("set_replay", { on }),
  saveReplay: () => invoke<void>("save_replay"),
  addMarker: () => invoke<void>("add_marker"),
  testCapture: () => invoke<{ smooth: boolean; fps: number }>("test_capture"),
  watchLevels: (on: boolean) => invoke<void>("watch_levels", { on }),
  pauseHotkeys: (paused: boolean) => invoke<void>("pause_hotkeys", { paused }),
  pickRegion: (display: string) => invoke<void>("pick_region", { display }),
  regionPicked: (area: { x: number; y: number; width: number; height: number } | null) => invoke<void>("region_picked", { area }),
  freeSpace: (path: string) => invoke<number | null>("free_space", { path }),
};

/** Subscribes to an app event and returns the function that stops it. */
export function on<T>(event: string, handle: (payload: T) => void) {
  const stop = listen<T>(event, ({ payload }) => handle(payload));
  return () => void stop.then((off) => off());
}

let count = 0;

type OnProgress = (value: number, message: string) => void;

/** Starts a job. `done` rejects with a Failure. */
export const startJob = (work: Work, onProgress: OnProgress) => track(work.kind, (id) => invoke<Output>("run_job", { id, work }), onProgress);

/** Finds the parts of a video that are not silent. */
export const findSound = (path: string, below: number, gap: number, onProgress: OnProgress) =>
  track("listen", (id) => invoke<Segment[]>("find_sound", { id, path, below, gap }), onProgress);

/** Finds where one shot ends and the next begins. */
export const findScenes = (path: string, change: number, onProgress: OnProgress) =>
  track("scenes", (id) => invoke<Segment[]>("find_scenes", { id, path, change }), onProgress);

function track<T>(kind: string, start: (id: string) => Promise<T>, onProgress: OnProgress) {
  const id = `${kind}-${Date.now()}-${count++}`;
  const run = async () => {
    const stop = await listen<{ id: string; value: number; message: string }>("progress", ({ payload }) => {
      if (payload.id === id) onProgress(payload.value, payload.message);
    });
    try {
      return await start(id);
    } finally {
      stop();
    }
  };
  return { id, done: run(), cancel: () => api.cancel(id) };
}

export function asFailure(error: unknown): Failure {
  if (error && typeof error === "object" && "message" in error) {
    return { log: "", cancelled: false, ...(error as Partial<Failure>), message: String(error.message) };
  }
  return { message: "Something went wrong.", log: String(error), cancelled: false };
}
