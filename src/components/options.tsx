import type { Adjust, GifOptions } from "../lib/api";
import { CommitField, Segmented, Select } from "./controls";

const WIDTHS = [320, 480, 640, 960].map((value) => ({ value, label: String(value) }));
const RATES = [10, 15, 25].map((value) => ({ value, label: `${value} fps` }));

export function GifFields({ value, onChange, disabled }: { value: GifOptions; onChange: (value: GifOptions) => void; disabled: boolean }) {
  return (
    <>
      <div className="stack">
        <span className="label">GIF width</span>
        <Segmented label="GIF width" value={value.width} options={WIDTHS} disabled={disabled} onChange={(width) => onChange({ ...value, width })} />
      </div>
      <div className="stack">
        <span className="label">GIF motion</span>
        <Segmented label="GIF motion" value={value.fps} options={RATES} disabled={disabled} onChange={(fps) => onChange({ ...value, fps })} />
        <span className="hint">Smaller and slower keeps the file light. A GIF has no sound.</span>
      </div>
    </>
  );
}

const SIZES = [10, 16, 25, 50];

export function SizeField({ value, onChange, disabled }: { value: number; onChange: (value: number) => void; disabled: boolean }) {
  const commit = (text: string) => {
    const size = Number(text.replace(/mb/i, "").trim());
    if (!(size >= 1)) return false;
    onChange(Math.round(size * 10) / 10);
    return true;
  };
  return (
    <div className="stack">
      <span className="label">Stay under</span>
      <div className="row">
        <div className="grow">
          <Segmented label="Stay under this many MB" value={value} options={SIZES.map((size) => ({ value: size, label: String(size) }))} disabled={disabled} onChange={onChange} />
        </div>
        <CommitField className="field size-field" label="Other size in MB" value={`${value} MB`} onCommit={commit} disabled={disabled} />
      </div>
      <span className="hint">For mail and chat limits. Darzi lowers the picture size only as far as it has to, so this takes two passes.</span>
    </div>
  );
}

const TURNS = [
  { value: 0, label: "None" },
  { value: 270, label: "Left" },
  { value: 90, label: "Right" },
  { value: 180, label: "180°" },
];
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2, 4].map((value) => ({ value: String(value), label: value === 1 ? "Normal" : `${value}x` }));
const SOUNDS = [
  { value: "keep" as const, label: "Keep" },
  { value: "even" as const, label: "Even out" },
  { value: "mute" as const, label: "Mute" },
];

export const changesNothing = (adjust: Adjust) => adjust.turn === 0 && adjust.speed === 1 && adjust.sound === "keep";

export function AdjustFields({ value, video, onChange, disabled }: { value: Adjust; video: boolean; onChange: (value: Adjust) => void; disabled: boolean }) {
  const copied = video && value.turn === 0 && value.speed === 1;
  return (
    <>
      {video && (
        <div className="stack">
          <span className="label">Turn</span>
          <Segmented label="Turn" value={value.turn} options={TURNS} disabled={disabled} onChange={(turn) => onChange({ ...value, turn })} />
        </div>
      )}
      <div className="stack">
        <span className="label">Speed</span>
        <Select label="Speed" value={String(value.speed)} options={SPEEDS} disabled={disabled} onChange={(speed) => onChange({ ...value, speed: Number(speed) })} />
      </div>
      <div className="stack">
        <span className="label">Sound</span>
        <Segmented label="Sound" value={value.sound} options={video ? SOUNDS : SOUNDS.slice(0, 2)} disabled={disabled} onChange={(sound) => onChange({ ...value, sound })} />
        <span className="hint">
          {changesNothing(value)
            ? "Pick at least one change. Even out brings quiet and loud parts to one level."
            : copied
              ? "Only the sound changes, so the picture is copied without quality loss when its format allows."
              : "Voices keep their pitch at any speed."}
        </span>
      </div>
    </>
  );
}
