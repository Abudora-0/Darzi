import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, asFailure, type Adjust, type GifOptions, type Media } from "../lib/api";
import { short } from "../lib/format";
import { CommitField, Segmented, Select, Slider } from "./controls";
import { CropDialog } from "./CropDialog";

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
const FADES = [0, 0.5, 1, 2, 3].map((value) => ({ value, label: value ? `${value} s` : "None" }));
const PLACES = [
  { value: "top" as const, label: "Top" },
  { value: "middle" as const, label: "Middle" },
  { value: "bottom" as const, label: "Bottom" },
];

const SIZES_OF_TEXT = [
  { value: "small" as const, label: "Small" },
  { value: "medium" as const, label: "Medium" },
  { value: "large" as const, label: "Large" },
];

export const NO_CHANGE: Adjust = { crop: null, turn: 0, speed: 1, sound: "keep", volume: 100, fadeIn: 0, fadeOut: 0, title: { text: "", place: "bottom", size: "medium" }, subtitles: null };

const keepsPicture = (a: Adjust) => !a.crop && a.turn === 0 && a.speed === 1 && !a.fadeIn && !a.fadeOut && !a.title.text.trim() && !a.subtitles;
export const changesNothing = (a: Adjust) => keepsPicture(a) && a.sound === "keep" && a.volume === 100;

interface AdjustProps {
  path: string;
  value: Adjust;
  onChange: (value: Adjust) => void;
  disabled: boolean;
}

export function AdjustFields({ path, value, onChange, disabled }: AdjustProps) {
  const [media, setMedia] = useState<Media | null>(null);
  const [cropping, setCropping] = useState(false);
  const set = (change: Partial<Adjust>) => onChange({ ...value, ...change });
  const video = media?.video;

  useEffect(() => {
    let live = true;
    setMedia(null);
    api.probe(path).then((m) => live && setMedia(m), () => undefined);
    return () => {
      live = false;
    };
  }, [path]);

  const pickSubtitles = async () => {
    const file = await open({ filters: [{ name: "Subtitles", extensions: ["srt", "vtt", "ass", "ssa"] }] });
    if (file) set({ subtitles: file });
  };
  if (!media) return <span className="hint">Reading the file</span>;
  return (
    <>
      {video && <Look media={media} adjust={value} />}
      {video && (
        <>
          <div className="stack">
            <span className="label">Crop</span>
            <div className="row">
              <button type="button" className="button grow" disabled={disabled} onClick={() => setCropping(true)}>
                {value.crop ? `${Math.round((value.crop.width * video.width) / 2) * 2}x${Math.round((value.crop.height * video.height) / 2) * 2}` : "Choose the part to keep"}
              </button>
              {value.crop && (
                <button type="button" className="button" disabled={disabled} onClick={() => set({ crop: null })}>
                  Reset
                </button>
              )}
            </div>
          </div>
          <div className="stack">
            <span className="label">Turn</span>
            <Segmented label="Turn" value={value.turn} options={TURNS} disabled={disabled} onChange={(turn) => set({ turn })} />
          </div>
          <div className="stack">
            <span className="label">Text on the picture</span>
            <textarea className="field" aria-label="Text on the picture" rows={2} dir="auto" placeholder="Shown from start to end" value={value.title.text} disabled={disabled} onChange={(event) => set({ title: { ...value.title, text: event.target.value } })} />
            {value.title.text.trim() && (
              <>
                <Segmented label="Place of the text" value={value.title.place} options={PLACES} disabled={disabled} onChange={(place) => set({ title: { ...value.title, place } })} />
                <Segmented label="Size of the text" value={value.title.size} options={SIZES_OF_TEXT} disabled={disabled} onChange={(size) => set({ title: { ...value.title, size } })} />
              </>
            )}
          </div>
          <div className="stack">
            <span className="label">Subtitles on the picture</span>
            <div className="row">
              <button type="button" className="button grow" disabled={disabled} onClick={pickSubtitles} title={value.subtitles ?? undefined}>
                <span className="clip-text">{value.subtitles?.split("\\").pop() ?? "Choose an SRT, VTT or ASS file"}</span>
              </button>
              {value.subtitles && (
                <button type="button" className="button" disabled={disabled} onClick={() => set({ subtitles: null })}>
                  Remove
                </button>
              )}
            </div>
          </div>
        </>
      )}
      <div className="stack">
        <span className="label">Speed</span>
        <Select label="Speed" value={String(value.speed)} options={SPEEDS} disabled={disabled} onChange={(speed) => set({ speed: Number(speed) })} />
      </div>
      {media.audio && (
        <div className="stack">
          <span className="label">Sound</span>
          <Segmented label="Sound" value={value.sound} options={video ? SOUNDS : SOUNDS.slice(0, 2)} disabled={disabled} onChange={(sound) => set({ sound })} />
          {value.sound !== "mute" && (
            <div className="row">
              <span className="hint">Volume</span>
              <Slider label="Volume in percent" value={value.volume} min={0} max={300} step={5} disabled={disabled} onChange={(volume) => set({ volume })} />
              <span className="mono percent">{value.volume}%</span>
            </div>
          )}
        </div>
      )}
      <div className="stack">
        <span className="label">Fade in</span>
        <Segmented label="Fade in" value={value.fadeIn} options={FADES} disabled={disabled} onChange={(fadeIn) => set({ fadeIn })} />
      </div>
      <div className="stack">
        <span className="label">Fade out</span>
        <Segmented label="Fade out" value={value.fadeOut} options={FADES} disabled={disabled} onChange={(fadeOut) => set({ fadeOut })} />
      </div>
      <span className="hint">
        {changesNothing(value)
          ? "Pick at least one change. Even out brings quiet and loud parts to one level."
          : video && keepsPicture(value)
            ? "Only the sound changes, so the picture is copied without quality loss when its format allows."
            : value.speed !== 1
              ? "Voices keep their pitch at any speed."
              : "The source file is never changed. This makes a new one."}
      </span>
      {cropping && <CropDialog media={media} value={value.crop} onDone={(crop) => set({ crop })} onClose={() => setCropping(false)} />}
    </>
  );
}

/** One picture of the result, made by the engine with the same filters as the export. */
function Look({ media, adjust }: { media: Media; adjust: Adjust }) {
  const [time, setTime] = useState(Math.min(1, media.duration / 2));
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState("");
  const { crop, turn, title, subtitles } = adjust;
  const key = JSON.stringify({ crop, turn, title, subtitles });

  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      api.adjustLook(media.path, { ...NO_CHANGE, ...(JSON.parse(key) as Partial<Adjust>) }, time).then(
        (data) => {
          if (!live) return;
          setUrl(URL.createObjectURL(new Blob([data], { type: "image/jpeg" })));
          setFailed("");
        },
        (error) => live && setFailed(asFailure(error).message),
      );
    }, 300);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [media.path, key, time]);
  useEffect(() => () => void (url && URL.revokeObjectURL(url)), [url]);

  return (
    <div className="stack look-top">
      <div className="look">{failed ? <span>{failed}</span> : url && <img src={url} alt="How the result will look" />}</div>
      {media.duration > 1 && (
        <div className="row">
          <Slider label="Time of the shown picture" value={time} min={0} max={media.duration} step={0.1} onChange={setTime} />
          <span className="mono">{short(time)}</span>
        </div>
      )}
    </div>
  );
}
