const pad = (value: number, length = 2) => String(value).padStart(length, "0");

/** 00:04:07.000 */
export function clock(seconds: number) {
  const ms = Math.max(0, Math.round(seconds * 1000));
  return `${pad(Math.floor(ms / 3_600_000))}:${pad(Math.floor(ms / 60_000) % 60)}:${pad(Math.floor(ms / 1000) % 60)}.${pad(ms % 1000, 3)}`;
}

/** 1:12.40 */
export function mark(seconds: number) {
  const cs = Math.max(0, Math.round(seconds * 100));
  const hours = Math.floor(cs / 360_000);
  const minutes = Math.floor(cs / 6000) % 60;
  return `${hours ? `${hours}:${pad(minutes)}` : minutes}:${pad(Math.floor(cs / 100) % 60)}.${pad(cs % 100)}`;
}

/** 1:12, or 1:02:05 for long clips */
export function short(seconds: number) {
  const s = Math.max(0, Math.round(seconds));
  const hours = Math.floor(s / 3600);
  const minutes = Math.floor(s / 60) % 60;
  return `${hours ? `${hours}:${pad(minutes)}` : minutes}:${pad(s % 60)}`;
}

/** Accepts 72.4, 1:12.40 and 0:01:12.4 */
export function parseTime(text: string): number | null {
  const parts = text.trim().split(":").map(Number);
  if (!text.trim() || parts.length > 3 || parts.some((p) => !Number.isFinite(p) || p < 0)) return null;
  return parts.reduce((total, part) => total * 60 + part, 0);
}

export function bytes(size: number) {
  const mb = size / 1048576;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.max(1, Math.round(mb))} MB`;
}

export function about(seconds: number) {
  if (seconds < 50) return `about ${Math.max(1, Math.round(seconds))} s`;
  return `about ${Math.max(1, Math.round(seconds / 60))} min`;
}

export const fps = (value: number) => String(Math.round(value * 100) / 100);

const CODECS: Record<string, string> = {
  h264: "H.264", hevc: "HEVC", mpeg4: "MPEG-4", vp9: "VP9", vp8: "VP8", av1: "AV1", aac: "AAC", mp3: "MP3", opus: "Opus",
};
export const codec = (name: string) => CODECS[name] ?? name.toUpperCase();
