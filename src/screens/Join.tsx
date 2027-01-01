import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { CommitField, Segmented, Select, Slider } from "../components/controls";
import { Alert, Cross, Grip, Note } from "../components/icons";
import { FailureCard, JobProgress, JobResult, useJob } from "../components/job";
import { api, asFailure, type Between, type Failure, type Fit, type Media, type Music, type Target, type Verdict } from "../lib/api";
import { about, codec, fps as fpsText, short } from "../lib/format";
import { useRemembered, useShared, type ScreenProps } from "../lib/shared";

interface Clip {
  id: number;
  media: Media;
  still: string | null;
}

const SIZES = [
  { value: "3840x2160", label: "3840x2160" },
  { value: "1920x1080", label: "1920x1080" },
  { value: "1280x720", label: "1280x720" },
  { value: "custom", label: "Custom" },
];
const RATES = [
  { value: "24", label: "24" },
  { value: "30", label: "30" },
  { value: "60", label: "60" },
  { value: "match", label: "Match first" },
];
const FORMATS = ["mp4", "mkv", "mov"].map((value) => ({ value, label: value.toUpperCase() }));
const FITS: { value: Fit; label: string }[] = [
  { value: "bars", label: "Bars" },
  { value: "blur", label: "Blur fill" },
  { value: "crop", label: "Crop to fill" },
];

const BETWEEN: { value: Between; label: string }[] = [
  { value: "cut", label: "Straight cut" },
  { value: "dissolve", label: "Dissolve" },
  { value: "black", label: "Through black" },
];
/** Seconds that two clips share in a dissolve. */
const BLEND = 0.6;
const PHOTO_SECONDS = [2, 3, 4, 6, 10].map((value) => ({ value, label: `${value} s` }));
const VIDEOS = ["mp4", "mkv", "mov", "avi", "webm", "m4v", "ts", "mts", "m2ts", "flv", "wmv", "mpg", "mpeg", "3gp"];
const PHOTOS = ["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"];
const MUSIC = ["mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma"];

let nextId = 1;
const number = (index: number) => String(index + 1).padStart(2, "0");

/** Small names for common shapes, exact numbers for the rest. */
function shape(width: number, height: number) {
  const known: [string, number][] = [["16:9", 16 / 9], ["9:16", 9 / 16], ["4:3", 4 / 3], ["3:4", 3 / 4], ["1:1", 1], ["21:9", 64 / 27]];
  const ratio = width / height;
  return known.find(([, r]) => Math.abs(r - ratio) / r < 0.01)?.[0] ?? `${ratio.toFixed(2)}:1`;
}

export function Join({ incoming, setChip }: ScreenProps) {
  const { settings, system } = useShared();
  const [clips, setClips] = useState<Clip[]>([]);
  const [verdicts, setVerdicts] = useState<Record<string, Verdict>>({});
  const [size, setSize] = useRemembered("join.size", "1920x1080");
  const [custom, setCustom] = useRemembered("join.custom", { width: 1920, height: 1080 });
  const [rate, setRate] = useRemembered("join.rate", "30");
  const [fit, setFit] = useRemembered<Fit>("join.fit", "blur");
  const [format, setFormat] = useRemembered("join.format", "mp4");
  const [between, setBetween] = useRemembered<Between>("join.between", "cut");
  const [photoSeconds, setPhotoSeconds] = useRemembered("join.photo", 4);
  const [music, setMusic] = useState<Music | null>(null);
  const [name, setName] = useState("Joined video");
  const [focus, setFocus] = useState<number | null>(null);
  const [reading, setReading] = useState(0);
  const [failure, setFailure] = useState<Failure | null>(null);
  const job = useJob();
  const clearJob = job.clear;
  const busy = job.running !== null;

  const add = useCallback(
    async (paths: string[]) => {
      clearJob();
      setFailure(null);
      setReading((n) => n + paths.length);
      for (const path of paths) {
        try {
          const media = await api.probe(path);
          if (!media.video) throw { message: `${media.name} has no picture, so it cannot be a clip. Add it as music instead.`, log: "", cancelled: false };
          const id = nextId++;
          setClips((old) => [...old, { id, media, still: null }]);
          void api.still(path, Math.min(1, media.duration / 2)).then(
            (still) => setClips((old) => old.map((c) => (c.id === id ? { ...c, still } : c))),
            () => undefined,
          );
        } catch (error) {
          setFailure(asFailure(error));
        } finally {
          setReading((n) => n - 1);
        }
      }
    },
    [clearJob],
  );

  useEffect(() => {
    if (incoming) void add(incoming.paths);
  }, [incoming, add]);
  useEffect(() => setChip(clips.length ? `${name} · ${clips.length} ${clips.length === 1 ? "clip" : "clips"}` : "No clips yet"), [clips.length, name, setChip]);

  const first = clips.find((c) => !c.media.still)?.media.video;
  const target = useMemo<Target>(() => {
    const [width, height] = size === "custom" ? [custom.width, custom.height] : size.split("x").map(Number);
    return { width, height, fps: rate === "match" ? (first?.fpsRatio ?? "30") : rate, fit, between };
  }, [size, custom, rate, first?.fpsRatio, fit, between]);

  const paths = useMemo(() => [...new Set(clips.map((c) => c.media.path))], [clips]);
  const pathKey = paths.join("\n");
  useEffect(() => {
    if (!pathKey) return;
    let live = true;
    const list = pathKey.split("\n");
    api.joinVerdicts(list, target).then(
      (result) => live && setVerdicts(Object.fromEntries(list.map((path, i) => [path, result[i]]))),
      (error) => live && setFailure(asFailure(error)),
    );
    return () => {
      live = false;
    };
  }, [pathKey, target]);

  const move = (from: number, to: number) => {
    if (to < 0 || to >= clips.length || from === to) return;
    setClips((old) => {
      const next = [...old];
      next.splice(to, 0, ...next.splice(from, 1));
      return next;
    });
  };
  const browse = async () => {
    const picked = await open({ multiple: true, filters: [{ name: "Videos and photos", extensions: [...VIDEOS, ...PHOTOS] }] });
    if (picked) void add(picked);
  };

  const pickMusic = async () => {
    const path = await open({ filters: [{ name: "Music", extensions: [...MUSIC, ...VIDEOS] }] });
    if (path) setMusic((old) => ({ volume: 40, clips: 100, ...old, path }));
  };

  const length = (media: Media) => (media.still ? photoSeconds : media.duration);
  const judged = clips.map((c) => ({ ...c, verdict: verdicts[c.media.path] as Verdict | undefined }));
  const normalize = judged.filter((c) => c.verdict && !c.verdict.copy);
  const copied = judged.flatMap((c, i) => (c.verdict?.copy ? [number(i)] : []));
  const small = judged.flatMap((c, i) => (c.verdict?.upscaled ? [{ number: number(i), video: c.media.video! }] : []));
  const total = clips.reduce((sum, c) => sum + length(c.media), 0) - (between === "dissolve" ? BLEND * Math.max(0, clips.length - 1) : 0);
  const rateNumber = target.fps.split("/").map(Number).reduce((a, b) => a / b);
  const work = normalize.reduce((sum, c) => {
    const v = c.media.video!;
    return sum + length(c.media) * ((c.media.still ? 0 : v.width * v.height * v.fps) + target.width * target.height * rateNumber);
  }, 0);
  const gpu = system?.encoders[0]?.id !== "cpu";
  const estimate = 3 + total * 0.03 + work / (gpu ? 1.6e8 : 0.9e8);

  const shown =
    judged.find((c) => c.id === focus) ?? judged.find((c) => c.verdict?.differs.includes("shape")) ?? judged[0];
  const badSize = target.width % 2 !== 0 || target.height % 2 !== 0 || target.width < 16 || target.height < 16;

  const run = () =>
    job.start({ kind: "join", paths: clips.map((c) => c.media.path), photoSeconds, music, target, format, name, outputDir: settings.outputDir });

  return (
    <>
      <section className="join-clips" aria-label="Clips">
        <div className="between join-head">
          <span className="label">Clips · in join order</span>
          <button type="button" className="button small" onClick={browse} disabled={busy}>
            + Add clips
          </button>
        </div>
        <ClipList clips={judged} length={length} disabled={busy} focus={shown?.id} onFocus={setFocus} onMove={move} onRemove={(id) => setClips((old) => old.filter((c) => c.id !== id))} />
        <button type="button" className={clips.length ? "drop" : "drop first"} onClick={browse} disabled={busy}>
          {clips.length === 0 && <span className="display">Drop clips to join</span>}
          <span>{reading > 0 ? `Reading ${reading} ${reading === 1 ? "clip" : "clips"}` : clips.length ? "Drop more clips or photos here" : "Videos and photos of any size, rate or format"}</span>
        </button>
        {failure && <FailureCard failure={failure} onClose={() => setFailure(null)} />}
      </section>

      <section className="panel join-target" aria-label="Target">
        <div className="stack">
          <span className="label">Target size</span>
          <Segmented label="Target size" value={size} options={SIZES} onChange={setSize} disabled={busy} />
          {size === "custom" && (
            <div className="row">
              {(["width", "height"] as const).map((side) => (
                <NumberField key={side} label={side === "width" ? "Width" : "Height"} value={custom[side]} min={16} max={7680} step={2} onChange={(value) => setCustom((old) => ({ ...old, [side]: value }))} />
              ))}
            </div>
          )}
        </div>
        <div className="stack">
          <span className="label">Frame rate</span>
          <Segmented label="Frame rate" value={rate} options={RATES} onChange={setRate} disabled={busy} />
        </div>
        <div className="stack">
          <span className="label">When the shape does not match</span>
          <div className="fits" role="radiogroup" aria-label="When the shape does not match">
            {FITS.map((option) => (
              <button key={option.value} type="button" role="radio" aria-checked={fit === option.value} disabled={busy} onClick={() => setFit(option.value)}>
                <i className={option.value} />
                {option.label}
              </button>
            ))}
          </div>
        </div>
        <div className="stack">
          <span className="label">Between clips</span>
          <Segmented label="Between clips" value={between} options={BETWEEN} onChange={setBetween} disabled={busy} />
        </div>
        {clips.some((c) => c.media.still) && (
          <div className="stack">
            <span className="label">Each photo stays for</span>
            <Segmented label="Each photo stays for" value={photoSeconds} options={PHOTO_SECONDS} onChange={setPhotoSeconds} disabled={busy} />
          </div>
        )}
        <div className="stack">
          <span className="label">Music under the video</span>
          <div className="row">
            <button type="button" className="button grow" onClick={pickMusic} disabled={busy} title={music?.path}>
              <Note />
              <span className="clip-text">{music ? music.path.split("\\").pop() : "Choose a song"}</span>
            </button>
            {music && (
              <button type="button" className="button" onClick={() => setMusic(null)} disabled={busy}>
                Remove
              </button>
            )}
          </div>
          {music && (
            <div className="levels">
              <span className="hint">Music</span>
              <Slider label="Volume of the music in percent" value={music.volume} min={0} max={150} step={5} disabled={busy} onChange={(volume) => setMusic({ ...music, volume })} />
              <span className="mono percent">{music.volume}%</span>
              <span className="hint">Clips</span>
              <Slider label="Volume of the clips in percent" value={music.clips} min={0} max={150} step={5} disabled={busy} onChange={(clips) => setMusic({ ...music, clips })} />
              <span className="mono percent">{music.clips}%</span>
              <span className="hint wide">A short song starts over, and it fades out at the end.</span>
            </div>
          )}
        </div>
        <Preview clip={shown} index={judged.findIndex((c) => c.id === shown?.id)} target={target} />
        <div className="note">
          <strong>Handled for you</strong>
          <span>Phone clips stored sideways play upright. Clips with no sound get silence so the audio never drifts.</span>
          <span>Mixed frame rates are converted to one, so the joined file plays smoothly everywhere.</span>
        </div>
      </section>

      <aside className="panel side join-plan">
        <div className="side-body">
          <span className="label">The plan</span>
          <Step n={1} done={clips.length > 0} title="Probe" text={clips.length ? `${clips.length} ${clips.length === 1 ? "clip" : "clips"} read. Sizes, rates, codecs and rotation found.` : "Add clips to read their size, rate, codec and rotation."} />
          <Step
            n={2}
            active
            title={normalize.length ? `Normalize ${normalize.length} ${normalize.length === 1 ? "clip" : "clips"}` : "Nothing to normalize"}
            text={`${normalize.length ? `Re-encoded to ${target.width}x${target.height} at ${fpsText(rateNumber)} fps on the ${gpu ? "GPU" : "CPU"}.` : ""}${
              copied.length ? ` ${copied.length === 1 ? `Clip ${copied[0]} already matches and is` : `Clips ${copied.join(", ")} already match and are`} left alone.` : ""
            }`}
          />
          <Step n={3} title="Join, lossless" text="Clips are stitched by copying streams, no second quality loss. Sound becomes one 48 kHz track. Every join is checked." />
          {small.length > 0 && (
            <div className="warning">
              <Alert />
              <span>
                {small.length === 1
                  ? `Clip ${small[0].number} is ${small[0].video.width}x${small[0].video.height}. Scaling it up to ${target.height}p will look soft.`
                  : `Clips ${small.map((s) => s.number).join(", ")} are smaller than the target. Scaling them up will look soft.`}
              </span>
            </div>
          )}
        </div>
        <div className="side-foot">
          <JobResult job={job} />
          {job.running ? (
            <JobProgress running={job.running} cancel={job.cancel} />
          ) : (
            <>
              <div className="row">
                <CommitField label="File name" value={name} onCommit={(text) => (setName(text.replace(/[\\/:*?"<>|]/g, " ").trim() || "Joined video"), true)} />
                <div className="join-format">
                  <Select label="Format" value={format} options={FORMATS} onChange={setFormat} />
                </div>
              </div>
              <dl className="facts">
                <dt>Total length</dt>
                <dd className="mono">{short(total)}</dd>
                <dt>Estimated time</dt>
                <dd className="mono">{clips.length > 1 ? about(estimate) : "-"}</dd>
                <dt>Output</dt>
                <dd className="mono">{format.toUpperCase()} · H.264</dd>
              </dl>
              {badSize && <span className="hint">Width and height must be even numbers of at least 16.</span>}
              <button type="button" className="button primary" disabled={clips.length < 2 || badSize || reading > 0} onClick={run}>
                {normalize.length || clips.length < 2 ? "Normalize and join" : "Join"}
              </button>
            </>
          )}
        </div>
      </aside>
    </>
  );
}

type Judged = Clip & { verdict?: Verdict };

function ClipList(props: { clips: Judged[]; length: (media: Media) => number; disabled: boolean; focus?: number; onFocus: (id: number) => void; onMove: (from: number, to: number) => void; onRemove: (id: number) => void }) {
  const { clips, length, disabled, focus, onFocus, onMove, onRemove } = props;
  const list = useRef<HTMLUListElement>(null);
  const [drag, setDrag] = useState<{ index: number; dy: number } | null>(null);

  const grab = (event: PointerEvent, index: number) => {
    if (disabled || event.button !== 0) return;
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const rows = [...list.current!.children] as HTMLElement[];
    const pitch = rows.length > 1 ? rows[1].offsetTop - rows[0].offsetTop : 1;
    const start = event.clientY;
    let dy = 0;
    setDrag({ index, dy: 0 });
    const move = (e: globalThis.PointerEvent) => {
      dy = Math.max(-index * pitch, Math.min((clips.length - 1 - index) * pitch, e.clientY - start));
      setDrag({ index, dy });
    };
    const stop = (e: globalThis.PointerEvent) => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", stop);
      handle.removeEventListener("pointercancel", stop);
      setDrag(null);
      if (e.type === "pointerup") onMove(index, index + Math.round(dy / pitch));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", stop);
    handle.addEventListener("pointercancel", stop);
  };
  const onKey = (event: KeyboardEvent, index: number) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!step || disabled) return;
    event.preventDefault();
    onMove(index, index + step);
  };

  return (
    <ul className="clips" ref={list}>
      {clips.map(({ id, media, still, verdict }, i) => {
        const video = media.video!;
        const style: CSSProperties | undefined = drag?.index === i ? { transform: `translateY(${drag.dy}px)`, zIndex: 2 } : undefined;
        const why = verdict && (verdict.copy ? "Matches the target" : `Differs: ${verdict.differs.map((d) => (d === "shape" ? `shape (${shape(video.width, video.height)})` : d)).join(", ")}`);
        return (
          <li key={id} className={id === focus ? "clip focus" : "clip"} style={style} onClick={() => onFocus(id)}>
            <button type="button" className="grip" aria-label={`Move clip ${number(i)}, use the up and down keys`} onPointerDown={(event) => grab(event, i)} onKeyDown={(event) => onKey(event, i)}>
              <Grip />
            </button>
            <span className="frame">{still && <img src={still} alt="" draggable={false} />}</span>
            <span className="about">
              <span className="clip-name clip-text" title={media.name}>
                <span className="mono">{number(i)}</span>
                {media.name}
              </span>
              <span className="mono clip-text">
                {video.width}x{video.height} · {media.still ? "photo" : `${fpsText(video.fps)} fps${video.variableFps ? " variable" : ""} · ${codec(video.codec)}`}
              </span>
              <span className="hint clip-text" title={why}>
                {[why, ...(verdict?.handled ?? [])].filter(Boolean).join(", ")}
              </span>
            </span>
            <span className="state">
              <span className="mono">{short(length(media))}</span>
              {verdict && <span className={verdict.copy ? "badge copy" : "badge"}>{verdict.copy ? "Copy" : "Normalize"}</span>}
            </span>
            <button type="button" className="icon-button" aria-label={`Remove clip ${number(i)}`} disabled={disabled} onClick={(event) => (event.stopPropagation(), onRemove(id))}>
              <Cross />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function previewNote(video: { width: number; height: number }, target: Target) {
  const clip = video.width / video.height;
  const wanted = target.width / target.height;
  if (Math.abs(clip - wanted) / wanted < 0.01) return "Same shape, fills the frame";
  const sides = clip < wanted ? "left and right" : "top and bottom";
  if (target.fit === "bars") return `Black bars ${sides}`;
  if (target.fit === "blur") return `Blurred copy fills the ${clip < wanted ? "sides" : "top and bottom"}`;
  return clip < wanted ? `Keeps ${Math.round((clip / wanted) * 100)}% of the height` : `Keeps ${Math.round((wanted / clip) * 100)}% of the width`;
}

function Preview({ clip, index, target }: { clip?: Judged; index: number; target: Target }) {
  const video = clip?.media.video;
  return (
    <div className="stack">
      <span className="label clip-text">
        Preview{video && ` · clip ${number(index)} (${shape(video.width, video.height)}) in `}
        {video && <span className="plain">{`${target.width}x${target.height}`}</span>}
      </span>
      <div className="fit-preview">
        <div className="fit-frame" style={{ aspectRatio: `${target.width} / ${target.height}` }}>
          {clip?.still && target.fit === "blur" && <img className="back" src={clip.still} alt="" />}
          {clip?.still && <img className={target.fit === "crop" ? "cover" : "contain"} src={clip.still} alt={`Clip ${number(index)} in the target frame`} />}
        </div>
        {video && <span className="mono">{previewNote(video, target)}</span>}
      </div>
    </div>
  );
}

function Step({ n, title, text, done, active }: { n: number; title: string; text: string; done?: boolean; active?: boolean }) {
  return (
    <div className="step">
      <span className={`mono ${done ? "done" : active ? "active" : ""}`}>{n}</span>
      <div>
        <strong>{title}</strong>
        <span>{text}</span>
      </div>
    </div>
  );
}

export function NumberField(props: { label: string; value: number; min: number; max: number; step: number; onChange: (value: number) => void }) {
  const { label, value, min, max, step, onChange } = props;
  const set = (next: number) => onChange(Math.min(max, Math.max(min, next)));
  return (
    <div className="number-field">
      <button type="button" aria-label={`Less ${label.toLowerCase()}`} onClick={() => set(value - step)}>
        -
      </button>
      <CommitField
        label={label}
        value={String(value)}
        className="mono"
        onCommit={(text) => {
          const next = text.trim() ? Number(text) : NaN;
          if (Number.isFinite(next)) set(Math.round(next / step) * step);
          return Number.isFinite(next);
        }}
      />
      <button type="button" aria-label={`More ${label.toLowerCase()}`} onClick={() => set(value + step)}>
        +
      </button>
    </div>
  );
}
