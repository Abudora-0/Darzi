import type { Media, Segment } from "./api";

const STORE = "cut.segments";
const LIMIT = 100;
const RECENT = "cut.recent";
const SHOWN = 6;

type Kept = Record<string, { size: number; at: number; segments: Segment[] }>;

function read(): Kept {
  try {
    return JSON.parse(localStorage.getItem(STORE) ?? "{}") as Kept;
  } catch {
    return {};
  }
}

/** Segments marked in this file the last time it was open. */
export function recallCuts(media: Media): Segment[] {
  const kept = read()[media.path];
  return kept?.size === media.size ? kept.segments.filter((s) => s.start < s.end && s.end <= media.duration + 0.1) : [];
}

export function rememberCuts(media: Media, segments: Segment[]) {
  const all = read();
  delete all[media.path];
  if (segments.length) all[media.path] = { size: media.size, at: Date.now(), segments: segments.map(({ start, end }) => ({ start, end })) };
  const newest = Object.entries(all).sort(([, a], [, b]) => b.at - a.at).slice(0, LIMIT);
  localStorage.setItem(STORE, JSON.stringify(Object.fromEntries(newest)));
}

export interface Recent {
  path: string;
  name: string;
  duration: number;
}

/** Videos opened last, newest first. */
export function recentVideos(): Recent[] {
  try {
    return JSON.parse(localStorage.getItem(RECENT) ?? "[]") as Recent[];
  } catch {
    return [];
  }
}

export function rememberVideo({ path, name, duration }: Media) {
  localStorage.setItem(RECENT, JSON.stringify([{ path, name, duration }, ...recentVideos().filter((v) => v.path !== path)].slice(0, SHOWN)));
}

export function forgetVideo(path: string) {
  localStorage.setItem(RECENT, JSON.stringify(recentVideos().filter((v) => v.path !== path)));
}
