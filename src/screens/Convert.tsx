import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { CommitField, Segmented } from "../components/controls";
import { Alert, Arrow, Cross } from "../components/icons";
import { FailureCard } from "../components/job";
import { AdjustFields, changesNothing, GifFields, NO_CHANGE, SizeField } from "../components/options";
import { api, asFailure, startJob, type ConvertOptions, type Failure, type FileInfo, type Kind } from "../lib/api";
import { useShared, type ScreenProps } from "../lib/shared";

type State = "waiting" | "running" | "done" | "failed";

interface Item {
  id: number;
  info: FileInfo;
  to: string;
  options: ConvertOptions;
  state: State;
  value: number;
  message: string;
  seconds: number;
  files: string[];
  notes: string[];
  failure: Failure | null;
}

const ICON_SIZES = [16, 24, 32, 48, 64, 128, 256];
const GROUPS: { name: string; types: string; text: string; kinds: Kind[]; extensions: string[] }[] = [
  { name: "Video", types: "MKV MP4 MOV AVI WebM GIF", text: "Also shrinks, crops, turns, adds text", kinds: ["video"], extensions: ["mkv", "mp4", "mov", "avi", "webm", "m4v", "ts", "mts", "flv", "wmv", "mpg", "3gp", "gif"] },
  { name: "Audio", types: "MP3 WAV FLAC M4A", text: "Also pulls audio out of video", kinds: ["audio"], extensions: ["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma"] },
  { name: "Images", types: "PNG JPG WebP BMP TIFF ICO", text: "PNG to multi-size ICO", kinds: ["image"], extensions: ["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "ico"] },
  { name: "Office to PDF", types: "DOCX PPTX XLSX", text: "Uses your installed Office", kinds: ["word", "excel", "powerpoint"], extensions: ["docx", "doc", "rtf", "pptx", "ppt", "xlsx", "xls"] },
  { name: "PDF tools", types: "MERGE SPLIT TO IMAGES", text: "Images to PDF too", kinds: ["pdf"], extensions: ["pdf"] },
];

/** The most likely wish for each kind of file. */
function firstChoice(info: FileInfo) {
  const wishes = info.kind === "video" ? ["mp4", "small"] : info.kind === "audio" ? ["mp3"] : info.kind === "image" ? [info.transparent ? "ico" : "jpg", "png"] : [];
  return wishes.find((id) => info.choices.some((c) => c.id === id)) ?? info.choices[0]?.id ?? "";
}

const SUBTITLES = /\.(srt|vtt|ass|ssa)$/i;
const baseName = (path: string) => path.split("\\").pop()!.replace(/\.[^.]+$/, "").toLowerCase();

let nextId = 1;

export function Convert({ incoming, setChip }: ScreenProps) {
  const { settings, updateSettings, system, send } = useShared();
  const [items, setItems] = useState<Item[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [combining, setCombining] = useState<number | null>(null);
  const [combined, setCombined] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const running = useRef<{ id: string; cancel: () => Promise<void> } | null>(null);
  const stopping = useRef(false);
  const latest = useRef(items);
  latest.current = items;
  const chosen = useRef(selected);
  chosen.current = selected;

  const patch = useCallback((id: number, change: Partial<Item>) => setItems((old) => old.map((i) => (i.id === id ? { ...i, ...change } : i))), []);

  const add = useCallback(async (paths: string[]) => {
    setFailure(null);
    const added: Item[] = [];
    for (const path of paths.filter((p) => !SUBTITLES.test(p))) {
      try {
        const info = await api.detect(path);
        if (!info.choices.length) throw { message: `${info.name} is not a file Darzi can convert.`, log: "", cancelled: false };
        const id = nextId++;
        const options: ConvertOptions = {
          background: "#FFFFFF",
          iconSizes: ICON_SIZES,
          pages: "",
          dpi: 150,
          gif: { width: 480, fps: 15 },
          megabytes: 10,
          adjust: NO_CHANGE,
        };
        const item: Item = { id, info, to: firstChoice(info), options, state: "waiting", value: 0, message: "", seconds: 0, files: [], notes: [], failure: null };
        added.push(item);
        setItems((old) => [...old, item]);
        setSelected((old) => old ?? id);
      } catch (error) {
        setFailure(asFailure(error));
      }
    }
    // Subtitles go onto the video with the same name, or else the chosen one.
    for (const path of paths.filter((p) => SUBTITLES.test(p))) {
      const known = latest.current.filter((i) => !added.some((a) => a.id === i.id));
      const videos = [...known, ...added].filter((i) => i.info.kind === "video" && i.state !== "running");
      const video = videos.find((i) => baseName(i.info.path) === baseName(path)) ?? videos.find((i) => i.id === chosen.current) ?? videos.at(-1);
      if (!video) {
        setFailure({ message: "Add the video first, then drop its subtitles here.", log: "", cancelled: false });
        continue;
      }
      setItems((old) => old.map((i) => (i.id === video.id ? { ...i, to: "adjust", options: { ...i.options, adjust: { ...i.options.adjust, subtitles: path } }, state: "waiting", value: 0, notes: [], failure: null } : i)));
      setSelected(video.id);
    }
  }, []);

  useEffect(() => {
    if (incoming) void add(incoming.paths);
  }, [incoming, add]);
  useEffect(() => setChip(`Queue · ${items.length} ${items.length === 1 ? "file" : "files"}`), [items.length, setChip]);

  const convertOne = async (id: number) => {
    const item = latest.current.find((i) => i.id === id);
    if (!item || item.state === "running") return;
    const started = Date.now();
    patch(id, { state: "running", value: 0, message: "Starting", failure: null, notes: [] });
    const job = startJob(
      { kind: "convert", path: item.info.path, to: item.to, options: item.options, outputDir: settings.outputDir },
      (value, message) => patch(id, { value, message }),
    );
    running.current = job;
    try {
      const output = await job.done;
      patch(id, { state: "done", value: 1, seconds: (Date.now() - started) / 1000, files: output.files, notes: output.notes });
    } catch (error) {
      const failed = asFailure(error);
      patch(id, failed.cancelled ? { state: "waiting", value: 0 } : { state: "failed", failure: failed });
    } finally {
      running.current = null;
    }
  };
  const convertAll = async (ids: number[]) => {
    setBusy(true);
    stopping.current = false;
    for (const id of ids) {
      if (stopping.current) break;
      await convertOne(id);
    }
    setBusy(false);
  };
  const cancel = () => {
    stopping.current = true;
    void running.current?.cancel();
  };

  const waiting = items.filter((i) => i.state === "waiting" || i.state === "failed");
  const remove = (id: number) => {
    const index = items.findIndex((i) => i.id === id);
    if (selected === id) setSelected((items[index + 1] ?? items[index - 1])?.id ?? null);
    setItems((old) => old.filter((i) => i.id !== id));
  };
  const clearDone = () => {
    const left = items.filter((i) => i.state !== "done");
    if (!left.some((i) => i.id === selected)) setSelected(left[0]?.id ?? null);
    setItems((old) => old.filter((i) => i.state !== "done"));
  };
  const count = (state: State) => items.filter((i) => i.state === state).length;
  const summary = [count("done") && `${count("done")} done`, count("running") && `${count("running")} running`, count("waiting") && `${count("waiting")} waiting`, count("failed") && `${count("failed")} failed`]
    .filter(Boolean)
    .join(" · ");
  const current = items.find((i) => i.id === selected);
  const group = current && GROUPS.find((g) => g.kinds.includes(current.info.kind));

  /** Files of the same kind that could get the same settings as the chosen one. */
  const alike = current ? items.filter((i) => i.id !== current.id && i.info.kind === current.info.kind && i.state !== "running" && i.info.choices.some((c) => c.id === current.to)) : [];
  const useForAll = () => {
    const { to, options } = current!;
    const ids = new Set(alike.map((i) => i.id));
    // A subtitle file belongs to one video, and page ranges to one document.
    const shared = (own: ConvertOptions) => ({ ...options, pages: own.pages, adjust: { ...options.adjust, subtitles: own.adjust.subtitles } });
    setItems((old) => old.map((i) => (ids.has(i.id) ? { ...i, to, options: shared(i.options), state: "waiting", value: 0, notes: [], failure: null } : i)));
  };
  const combinable = useMemo(() => {
    const kind = current?.info.kind;
    if (kind !== "pdf" && kind !== "image") return [];
    return items.filter((i) => i.info.kind === kind);
  }, [items, current?.info.kind]);

  const combine = async () => {
    setBusy(true);
    setFailure(null);
    setCombined(null);
    setCombining(0);
    const job = startJob({ kind: "combine", paths: combinable.map((i) => i.info.path), background: current!.options.background, outputDir: settings.outputDir }, (value) => setCombining(value));
    running.current = job;
    try {
      const output = await job.done;
      setCombined(output.files[0]);
    } catch (error) {
      const failed = asFailure(error);
      if (!failed.cancelled) setFailure(failed);
    } finally {
      running.current = null;
      setCombining(null);
      setBusy(false);
    }
  };

  const browse = async (extensions?: string[]) => {
    const picked = await open({ multiple: true, filters: extensions && [{ name: "Files", extensions }] });
    if (picked) void add(picked);
  };
  const pickFolder = async () => {
    const folder = await open({ directory: true });
    if (folder) updateSettings({ outputDir: folder });
  };

  return (
    <>
      <nav className="convert-kinds" aria-label="What it converts">
        <span className="label">What it converts</span>
        {GROUPS.map((g) => (
          <button key={g.name} type="button" className={g === group ? "kind current" : "kind"} onClick={() => browse(g.extensions)} title={`Choose files: ${g.name}`}>
            <strong>{g.name}</strong>
            <span className="mono">{g.types}</span>
            <span>{g.text}</span>
          </button>
        ))}
        <div className="engines">
          <span className="label">Engines</span>
          <Engine name="FFmpeg" state={!system ? "CHECKING" : system.ffmpeg ? "READY" : "MISSING"} />
          <Engine name="Image engine" state="READY" />
          <Engine name="Microsoft Office" state={!system ? "CHECKING" : system.office ? "FOUND" : "NOT FOUND"} />
        </div>
      </nav>

      <section className="convert-main" aria-label="Queue">
        <button type="button" className="drop" onClick={() => browse()}>
          <span className="display">Drop anything here</span>
          <span>Darzi looks at each file and offers only the formats that make sense</span>
        </button>
        {failure && <FailureCard failure={failure} onClose={() => setFailure(null)} />}
        {combined && (
          <div className="result saved" role="status">
            <div>
              <strong>Saved {combined.split("\\").pop()}</strong>
            </div>
            <button type="button" className="button small" onClick={() => api.open(combined)}>
              Open
            </button>
            <button type="button" className="button small" onClick={() => api.reveal(combined)}>
              Show in folder
            </button>
            <button type="button" className="button small" onClick={() => setCombined(null)}>
              Close
            </button>
          </div>
        )}
        <div className="between">
          <span className="label">Queue</span>
          <span className="hint" aria-live="polite">
            {summary || "empty"}
          </span>
        </div>
        <ul className="queue">
          {items.map((item) => (
            <QueueRow key={item.id} item={item} selected={item.id === selected} onSelect={() => setSelected(item.id)} onRemove={() => remove(item.id)} />
          ))}
        </ul>
        <div className="panel save-bar">
          <span className="hint">Save to</span>
          <button type="button" className="folder mono clip-text" onClick={pickFolder} title="Choose another folder">
            {settings.outputDir ?? "Same folder as the source"}
          </button>
          {settings.outputDir && (
            <button type="button" className="icon-button" aria-label="Save next to the source again" title="Save next to the source again" onClick={() => updateSettings({ outputDir: null })}>
              <Cross />
            </button>
          )}
          <span className="grow" />
          {count("done") > 0 && !busy && (
            <button type="button" className="button" onClick={clearDone}>
              Clear done
            </button>
          )}
          {busy ? (
            <button type="button" className="button" onClick={cancel}>
              Cancel
            </button>
          ) : (
            <button type="button" className="button primary" disabled={!waiting.length} onClick={() => convertAll(waiting.map((i) => i.id))}>
              Convert all waiting
            </button>
          )}
        </div>
      </section>

      <aside className="panel side">
        {current ? (
          <Details
            item={current}
            busy={busy}
            combine={combinable.length > 1 ? combinable.length : 0}
            combining={combining}
            onCombine={combine}
            alike={alike.length}
            onUseForAll={useForAll}
            onChange={(change) => patch(current.id, { ...change, state: "waiting", value: 0, notes: [], failure: null })}
            onConvert={() => convertAll([current.id])}
            onSend={(tab) => send(tab, current.files)}
          />
        ) : (
          <div className="side-body empty">
            <span className="display">Nothing chosen</span>
            <span className="hint">Drop a file, then pick what it should become.</span>
          </div>
        )}
      </aside>
    </>
  );
}

function Engine({ name, state }: { name: string; state: string }) {
  return (
    <div className="between">
      <span>{name}</span>
      <span className={state === "READY" || state === "FOUND" ? "mono ready" : "mono"}>{state}</span>
    </div>
  );
}

const statusText = (item: Item) =>
  ({ waiting: "Waiting", running: `${Math.round(item.value * 100)}%`, done: item.seconds < 1 ? "Done" : `Done in ${Math.round(item.seconds)} s`, failed: "Failed" })[item.state];

function QueueRow({ item, selected, onSelect, onRemove }: { item: Item; selected: boolean; onSelect: () => void; onRemove: () => void }) {
  const { info } = item;
  const choice = info.choices.find((c) => c.id === item.to);
  return (
    <li className={selected ? "queue-row selected" : "queue-row"}>
      <button type="button" className="queue-pick" onClick={onSelect} aria-pressed={selected}>
        <span className={`tile mono ${info.kind}`}>{info.realType.slice(0, 4)}</span>
        <span className="queue-about">
          <span className="clip-text queue-name" title={info.path}>
            {info.name}
          </span>
          <span className="row">
            <span className="mono clip-text">{item.state === "running" ? item.message : choice?.engine}</span>
            <span className="progress" role="progressbar" aria-label={`Progress of ${info.name}`} aria-valuenow={Math.round(item.value * 100)} aria-valuemin={0} aria-valuemax={100}>
              <i style={{ width: `${item.value * 100}%` }} />
            </span>
          </span>
        </span>
        <Arrow />
        <span className="to mono">{choice?.label}</span>
        <span className={`status ${item.state}`}>{statusText(item)}</span>
      </button>
      <button type="button" className="icon-button" aria-label={`Remove ${info.name}`} disabled={item.state === "running"} onClick={onRemove}>
        <Cross />
      </button>
    </li>
  );
}

function Details(props: {
  item: Item;
  busy: boolean;
  combine: number;
  combining: number | null;
  onCombine: () => void;
  alike: number;
  onUseForAll: () => void;
  onChange: (change: Partial<Item>) => void;
  onConvert: () => void;
  onSend: (tab: "cut" | "join") => void;
}) {
  const { item, busy, combine, combining, onCombine, alike, onUseForAll, onChange, onConvert, onSend } = props;
  const { info, to, options } = item;
  const choice = info.choices.find((c) => c.id === to)!;
  const setOption = (change: Partial<ConvertOptions>) => onChange({ options: { ...options, ...change } });
  const needsColor = info.transparent && (to === "jpg" || to === "pdf");
  const badColor = needsColor && !/^#[0-9a-f]{6}$/i.test(options.background);
  const actions: Record<string, string> = { split: "Split the PDF", images: "Save pages as images", fit: `Make it fit in ${options.megabytes} MB`, adjust: "Save with these changes" };
  const action = actions[to] ?? `Convert to ${choice.label}`;
  const madeVideo = info.kind === "video" && ["mp4", "small", "mkv", "mov", "avi", "webm", "fit", "adjust"].includes(to);
  return (
    <>
      <div className="side-body">
        <div className="stack">
          <span className="display file-title clip-text" title={info.name}>
            {info.name}
          </span>
          <span className="mono hint">{info.detail}</span>
        </div>
        <div className="stack">
          <span className="label">Can become</span>
          <div className="choices" role="radiogroup" aria-label="Can become">
            {info.choices.map((c) => (
              <button key={c.id} type="button" role="radio" aria-checked={c.id === to} disabled={busy} onClick={() => onChange({ to: c.id })}>
                {c.label}
              </button>
            ))}
          </div>
        </div>
        {choice.warning && (
          <div className="warning">
            <Alert />
            <span>{choice.warning}</span>
          </div>
        )}
        {to === "ico" && <IconSizes path={info.path} sizes={options.iconSizes} disabled={busy} onChange={(iconSizes) => setOption({ iconSizes })} />}
        {needsColor && (
          <div className="stack">
            <span className="label">Background color</span>
            <div className="row">
              {["#FFFFFF", "#000000", "#271A15", "#D9E6E0"].map((color) => (
                <button key={color} type="button" className="swatch-button" style={{ background: color }} aria-label={`Background ${color}`} aria-pressed={options.background.toUpperCase() === color} disabled={busy} onClick={() => setOption({ background: color })} />
              ))}
              <CommitField label="Background color as hex" value={options.background} onCommit={(text) => (setOption({ background: text.startsWith("#") ? text : `#${text}` }), true)} disabled={busy} />
            </div>
            <span className="hint">{badColor ? "Write the color like #FFFFFF." : `${to.toUpperCase()} cannot be see-through, so this color goes behind the picture.`}</span>
          </div>
        )}
        {to === "gif" && <GifFields value={options.gif} disabled={busy} onChange={(gif) => setOption({ gif })} />}
        {to === "fit" && <SizeField value={options.megabytes} disabled={busy} onChange={(megabytes) => setOption({ megabytes })} />}
        {to === "adjust" && <AdjustFields path={info.path} value={options.adjust} disabled={busy} onChange={(adjust) => setOption({ adjust })} />}
        {to === "split" && (
          <div className="stack">
            <span className="label">Pages</span>
            <input className="field" aria-label="Page ranges" placeholder="Every page on its own" value={options.pages} disabled={busy} onChange={(event) => setOption({ pages: event.target.value })} />
            <span className="hint">For example 1-3, 5 makes two files. This PDF has {info.pages} pages.</span>
          </div>
        )}
        {to === "images" && (
          <div className="stack">
            <span className="label">Sharpness</span>
            <Segmented label="Sharpness" value={options.dpi} disabled={busy} onChange={(dpi) => setOption({ dpi })} options={[96, 150, 300].map((value) => ({ value, label: `${value} dpi` }))} />
          </div>
        )}
        {item.failure && <FailureCard failure={item.failure} />}
        {item.notes.map((note) => (
          <div key={note} className="note">
            {note}
          </div>
        ))}
      </div>
      <div className="side-foot">
        {to === "ico" && (
          <span className="hint">
            Transparency is kept. {options.iconSizes.length} {options.iconSizes.length === 1 ? "size" : "sizes"} will be packed into one file.
          </span>
        )}
        {item.state === "done" && (
          <div className="row">
            <button type="button" className="button" onClick={() => api.open(item.files[0])}>
              Open
            </button>
            <button type="button" className="button grow" onClick={() => api.reveal(item.files[0])}>
              Show in folder
            </button>
            {madeVideo && (
              <>
                <button type="button" className="button" onClick={() => onSend("cut")}>
                  Cut
                </button>
                <button type="button" className="button" onClick={() => onSend("join")}>
                  Join
                </button>
              </>
            )}
          </div>
        )}
        {alike > 0 && (
          <button type="button" className="button" disabled={busy} onClick={onUseForAll} title="Gives the other files of this kind the same format and settings">
            {alike === 1 ? "Same settings for the other file" : `Same settings for the other ${alike} files`}
          </button>
        )}
        {combine > 0 && (
          <button type="button" className="button large" disabled={busy} onClick={onCombine}>
            {combining !== null ? `Combining ${Math.round(combining * 100)}%` : info.kind === "pdf" ? `Merge ${combine} PDFs into one` : `Put ${combine} images in one PDF`}
          </button>
        )}
        <button type="button" className="button primary" disabled={busy || badColor || (to === "ico" && !options.iconSizes.length) || (to === "adjust" && changesNothing(options.adjust))} onClick={onConvert}>
          {item.state === "done" ? "Convert again" : action}
        </button>
      </div>
    </>
  );
}

function IconSizes({ path, sizes, disabled, onChange }: { path: string; sizes: number[]; disabled: boolean; onChange: (sizes: number[]) => void }) {
  const toggle = (size: number) => onChange(ICON_SIZES.filter((s) => (s === size ? !sizes.includes(s) : sizes.includes(s))));
  return (
    <>
      <div className="stack">
        <span className="label">Icon sizes inside one .ico</span>
        <div className="icon-sizes">
          {ICON_SIZES.map((size) => (
            <button key={size} type="button" className="mono" aria-pressed={sizes.includes(size)} disabled={disabled} onClick={() => toggle(size)}>
              {size}
            </button>
          ))}
        </div>
      </div>
      <div className="stack">
        <span className="label">Preview at real size</span>
        <div className="ladder">
          {sizes
            .filter((size) => size <= 64)
            .map((size) => (
              <div key={size}>
                <img src={convertFileSrc(path)} width={size} height={size} alt="" />
                <span className="mono">{size}</span>
              </div>
            ))}
        </div>
      </div>
    </>
  );
}
