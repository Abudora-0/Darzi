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
}

export type CutMode = "fast" | "precise";
export type Fit = "bars" | "blur" | "crop";

export interface Target {
  width: number;
  height: number;
  fps: string;
  fit: Fit;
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
}

export interface RecordSettings {
  size: "screen" | "1080" | "720";
  fps: number;
  encoder: string;
  quality: "light" | "balanced" | "high";
  systemSound: boolean;
  microphone: boolean;
}

export interface Settings {
  outputDir: string | null;
  recordDir: string | null;
  record: RecordSettings;
  hotkeys: { toggle: string; replay: string; marker: string };
  captureTested: boolean;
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
  | { kind: "cut"; path: string; segments: Segment[]; mode: CutMode; format: string; joined: boolean; outputDir: string | null }
  | { kind: "join"; paths: string[]; target: Target; format: string; name: string; outputDir: string | null }
  | { kind: "convert"; path: string; to: string; options: ConvertOptions; outputDir: string | null }
  | { kind: "combine"; paths: string[]; background: string; outputDir: string | null }
  | { kind: "preview"; path: string };

export const api = {
  systemInfo: () => invoke<SystemInfo>("system_info"),
  openClip: (path: string) => invoke<{ media: Media; keys: number[] }>("open_clip", { path }),
  probe: (path: string) => invoke<Media>("probe_media", { path }),
  cutPlan: (path: string, segments: Segment[], mode: CutMode) => invoke<CutPlan[]>("cut_plan", { path, segments, mode }),
  joinVerdicts: (paths: string[], target: Target) => invoke<Verdict[]>("join_verdicts", { paths, target }),
  detect: (path: string) => invoke<FileInfo>("detect_file", { path }),
  thumbnail: (path: string, time: number) => invoke<string>("thumbnail", { path, time }).then(convertFileSrc),
  still: (path: string, time: number) => invoke<string>("still_frame", { path, time }).then(convertFileSrc),
  waveform: (path: string) => invoke<{ per_second: number; peaks: number[] }>("waveform", { path }),
  cancel: (id: string) => invoke<void>("cancel_job", { id }),
  hasJobs: () => invoke<boolean>("has_jobs"),
  settings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  reveal: (path: string) => invoke<void>("reveal", { path }),
  freeSpace: (path: string) => invoke<number | null>("free_space", { path }),
};

let count = 0;

/** Starts a job. `done` rejects with a Failure. */
export function startJob(work: Work, onProgress: (value: number, message: string) => void) {
  const id = `${work.kind}-${Date.now()}-${count++}`;
  const run = async () => {
    const stop = await listen<{ id: string; value: number; message: string }>("progress", ({ payload }) => {
      if (payload.id === id) onProgress(payload.value, payload.message);
    });
    try {
      return await invoke<Output>("run_job", { id, work });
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
