import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Segmented, Select, Toggle } from "../components/controls";
import { HotkeyField } from "../components/HotkeyField";
import { Alert, Replay } from "../components/icons";
import { FailureCard } from "../components/job";
import { api, asFailure, on, type Display, type Failure, type Levels, type RecordStatus, type Saved, type Shelf, type Source } from "../lib/api";
import { bytes, clock, short } from "../lib/format";
import { useShared, type ScreenProps } from "../lib/shared";

type Kind = Source["kind"];
type Windows = { id: number; title: string; width: number; height: number }[];

const KINDS: { value: Kind; label: string }[] = [
  { value: "display", label: "Display" },
  { value: "window", label: "Window" },
  { value: "region", label: "Region" },
];
const SIZES = [
  { value: "screen" as const, label: "Full size" },
  { value: "1080" as const, label: "1080p" },
  { value: "720" as const, label: "720p" },
];
const QUALITIES = [
  { value: "light" as const, label: "Light" },
  { value: "balanced" as const, label: "Balanced" },
  { value: "high" as const, label: "High" },
];
const REPLAYS = [
  { value: 15, label: "15 s" },
  { value: 30, label: "30 s" },
  { value: 60, label: "1 min" },
  { value: 120, label: "2 min" },
];
const IDLE: RecordStatus = { phase: "idle", replay: false, seconds: 0, bytes: 0, markers: 0, warning: null };
const time = (seconds: number) => clock(Math.floor(seconds)).slice(0, 8);
const fileName = (path: string) => path.split("\\").pop() ?? path;

export function Record({ active, setChip }: ScreenProps) {
  const { settings, updateSettings, system, send } = useShared();
  const [status, setStatus] = useState(IDLE);
  const [displays, setDisplays] = useState<Display[]>([]);
  const [windows, setWindows] = useState<Windows>([]);
  const [kind, setKind] = useState<Kind>(settings.recordSource?.kind ?? "display");
  const [shelf, setShelf] = useState<Shelf | null>(null);
  const [saved, setSaved] = useState<Saved | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [taken, setTaken] = useState<string[]>([]);
  const [testing, setTesting] = useState(false);
  const [tested, setTested] = useState("");

  const { record, hotkeys } = settings;
  const recording = status.phase === "recording";
  const busy = status.phase !== "idle";
  const main = displays[0];
  const source = useMemo<Source>(() => settings.recordSource ?? { kind: "display", id: main?.id ?? "" }, [settings.recordSource, main?.id]);
  const setRecord = (change: Partial<typeof record>) => updateSettings({ record: { ...record, ...change } });

  const refresh = useCallback(async () => {
    const found = await api.recordSources();
    setDisplays(found.displays);
    setWindows(found.windows);
  }, []);
  const refreshShelf = useCallback(() => void api.recordShelf().then(setShelf, () => undefined), []);

  useEffect(() => {
    void api.recordStatus().then(setStatus);
    const stops = [
      on<RecordStatus>("record-status", (next) => {
        setStatus(next);
        if (next.phase !== "starting") return;
        setSaved(null);
        setFailure(null);
      }),
      on<string[]>("hotkeys-taken", setTaken),
      on<Saved>("record-saved", (result) => {
        setSaved(result.file ? result : null);
        setFailure(result.failure);
        refreshShelf();
      }),
      on<Source>("region", (region) => {
        setKind("region");
        updateSettings({ recordSource: region });
      }),
    ];
    return () => stops.forEach((stop) => stop());
  }, [refreshShelf, updateSettings]);

  useEffect(() => {
    setChip(recording ? `Recording ${time(status.seconds)}` : status.phase === "saving" ? "Saving" : status.replay ? "Replay on" : "Ready to record");
  }, [recording, status.phase, status.replay, status.seconds, setChip]);

  // Live parts run only while someone can see them.
  useEffect(() => {
    if (!active) return;
    let watching = false;
    const watch = (visible: boolean) => {
      if (visible === watching) return;
      watching = visible;
      void api.watchLevels(visible);
      if (visible) {
        void refresh();
        refreshShelf();
      }
    };
    const onVisible = () => watch(!document.hidden);
    onVisible();
    const timer = setInterval(() => !document.hidden && void refresh(), 5000);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      clearInterval(timer);
      watch(false);
    };
  }, [active, refresh, refreshShelf]);

  useEffect(() => {
    if (active) refreshShelf();
  }, [active, record, source, settings.recordDir, refreshShelf]);

  const test = useCallback(async () => {
    setTesting(true);
    setFailure(null);
    try {
      const result = await api.testCapture();
      setTested(
        result.smooth
          ? `This PC keeps up with 60 fps, so 60 fps and Balanced are set.`
          : `This PC managed ${Math.round(result.fps)} of 60 frames a second, so 30 fps and Light are set.`,
      );
    } catch (error) {
      setFailure(asFailure(error));
    } finally {
      setTesting(false);
    }
  }, []);

  // The first visit measures the PC once and picks the defaults from that.
  const asked = useRef(false);
  useEffect(() => {
    if (!active || settings.captureTested || asked.current || !system?.ffmpeg) return;
    asked.current = true;
    void test();
  }, [active, settings.captureTested, system, test]);

  const pick = (next: Source) => updateSettings({ recordSource: next });
  const changeKind = (next: Kind) => {
    setKind(next);
    if (next === "display") pick({ kind: "display", id: main?.id ?? "" });
  };

  const sourceSize = (() => {
    if (source.kind === "region") return source;
    if (source.kind === "window") return windows.find((w) => w.id === source.id);
    return displays.find((d) => d.id === source.id) ?? main;
  })();
  const sourceName =
    source.kind === "region" ? "Region" : source.kind === "window" ? source.title : (displays.find((d) => d.id === source.id) ?? main)?.name ?? "Display";
  const locked = busy || status.replay;
  const span = record.replaySeconds < 60 ? `${record.replaySeconds} seconds` : record.replaySeconds === 60 ? "minute" : `${record.replaySeconds / 60} minutes`;
  const encoder = system?.encoders.find((e) => e.id === record.encoder) ?? system?.encoders[0];

  return (
    <>
      <section className="record-source" aria-label="Capture">
        <span className="label">Capture</span>
        <div className="kind-switch">
          <Segmented label="What to capture" value={kind} options={KINDS} onChange={changeKind} disabled={locked} />
        </div>
        <div className="sources">
          {kind === "display" &&
            displays.map((d) => (
              <SourceCard key={d.id} name={d.name} detail={`${d.width}x${d.height}${d.main ? " · main screen" : ""}`} on={source.kind === "display" && d === sourceSize} disabled={locked} onPick={() => pick({ kind: "display", id: d.id })} />
            ))}
          {kind === "window" &&
            windows.map((w) => (
              <SourceCard key={w.id} name={w.title} detail={`${w.width}x${w.height}`} on={source.kind === "window" && source.id === w.id} disabled={locked} onPick={() => pick({ kind: "window", id: w.id, title: w.title })} />
            ))}
          {kind === "window" && !windows.length && <span className="hint">Open the window you want to record first.</span>}
          {kind === "region" && (
            <>
              {source.kind === "region" && <SourceCard name="Your region" detail={`${source.width}x${source.height} at ${source.x}, ${source.y}`} on disabled={locked} onPick={() => undefined} />}
              {displays.map((d) => (
                <SourceCard key={d.id} name={source.kind === "region" ? "Draw a new region" : "Draw a region"} detail={displays.length > 1 ? `on ${d.name}` : "drag on the screen"} on={false} disabled={locked} onPick={() => api.pickRegion(d.id).catch((e) => setFailure(asFailure(e)))} />
              ))}
            </>
          )}
        </div>
        <span className="label">Audio</span>
        <div className="switch-row">
          <span>System sound</span>
          <Toggle label="Record system sound" on={record.systemSound} disabled={locked} onChange={(systemSound) => setRecord({ systemSound })} />
        </div>
        <div className="switch-row">
          <span>Microphone</span>
          <Toggle label="Record the microphone" on={record.microphone} disabled={locked} onChange={(microphone) => setRecord({ microphone })} />
        </div>
        <div className="promise">
          <span className="label">No game injection</span>
          <span>Darzi records what Windows shows on the screen. It never hooks into a game. If a game records as black, set it to borderless windowed.</span>
        </div>
      </section>

      <section className="record-main" aria-label="Recorder">
        <div className="monitor">
          <Preview source={source} active={active && !testing} />
          <span className="mono tag top clip-text">{sourceName}</span>
          {recording && (
            <span className="rec">
              <i />
              <span className="mono">REC {time(status.seconds)}</span>
            </span>
          )}
          <span className="mono tag bottom clip-text">
            {sourceSize ? `${sourceSize.width}x${sourceSize.height} · ` : ""}
            {record.fps} fps · {encoder?.id === "cpu" ? "CPU" : "hardware"} encode
            {shelf?.free ? ` · ${bytes(shelf.free)} free` : ""}
          </span>
        </div>

        <div className="panel recorder">
          <button type="button" className={recording ? "record-button on" : "record-button"} aria-label={recording ? "Stop recording" : "Start recording"} disabled={testing || status.phase === "starting" || status.phase === "saving"} onClick={() => api.recordToggle()}>
            <i />
          </button>
          <div className="record-state">
            <strong aria-live="polite">{testing ? "Testing this PC" : { idle: "Start recording", starting: "Starting", recording: "Stop recording", saving: "Saving" }[status.phase]}</strong>
            <span className="hint">
              {recording ? (
                `${bytes(status.bytes)}${status.markers ? ` · ${status.markers} ${status.markers === 1 ? "marker" : "markers"}` : ""}`
              ) : (
                <>
                  hotkey <span className="key">{hotkeys.toggle}</span>
                </>
              )}
            </span>
          </div>
          <Meters active={active} system={record.systemSound} microphone={record.microphone} />
          {recording && (
            <button type="button" className="button" onClick={() => api.addMarker()}>
              Marker <span className="key">{hotkeys.marker}</span>
            </button>
          )}
        </div>

        {status.warning && (
          <div className="warning" role="status">
            <Alert />
            <span>{status.warning}</span>
          </div>
        )}
        {failure && <FailureCard failure={failure} onClose={() => setFailure(null)} />}
        {saved?.file && (
          <div className="result saved" role="status">
            <div>
              <strong>Saved {fileName(saved.file)}</strong>
              {saved.notes.map((note) => (
                <p key={note}>{note}</p>
              ))}
            </div>
            <button type="button" className="button small" onClick={() => api.open(saved.file!)}>
              Open
            </button>
            <button type="button" className="button small" onClick={() => api.reveal(saved.file!)}>
              Show in folder
            </button>
            <button type="button" className="button small" onClick={() => setSaved(null)}>
              Close
            </button>
          </div>
        )}

        <div className="replay-bar on-dark">
          <Replay />
          <div>
            <strong>Instant replay is {status.replay ? "on" : "off"}</strong>
            <span>{status.replay ? `Darzi keeps the last ${span}. Press ${hotkeys.replay} after the moment and it is saved.` : `Turn it on and Darzi keeps the last ${span}, ready to save.`}</span>
          </div>
          {status.replay && (
            <button type="button" className="button small" onClick={() => api.saveReplay()}>
              Save now <span className="key">{hotkeys.replay}</span>
            </button>
          )}
          <Toggle label="Instant replay" on={status.replay} disabled={busy || testing} onChange={(next) => api.setReplay(next)} />
        </div>

        <span className="label">Recent</span>
        <ul className="recent">
          {shelf?.recent.map((file) => (
            <li key={file.path}>
              <button type="button" className="recent-name clip-text" title="Show in folder" onClick={() => api.reveal(file.path)}>
                {file.name}
              </button>
              <span className="mono">
                {short(file.seconds)} · {bytes(file.size)}
              </span>
              <button type="button" className="button small" onClick={() => send("cut", [file.path])}>
                Cut
              </button>
              <button type="button" className="button small" onClick={() => send("join", [file.path])}>
                Join
              </button>
              <button type="button" className="button small" onClick={() => send("convert", [file.path])}>
                {file.name.toLowerCase().endsWith(".mkv") ? "To MP4" : "Convert"}
              </button>
            </li>
          ))}
          {shelf && !shelf.recent.length && <li className="hint">Recordings will show up here. They are saved in {shelf.folder}</li>}
        </ul>
      </section>

      <aside className="panel side">
        <div className="side-body">
          <div className="stack">
            <span className="label">Size</span>
            <Segmented label="Size" value={record.size} options={SIZES} disabled={locked} onChange={(size) => setRecord({ size })} />
          </div>
          <div className="stack">
            <span className="label">Frame rate</span>
            <Segmented label="Frame rate" value={record.fps} options={[30, 60].map((value) => ({ value, label: String(value) }))} disabled={locked} onChange={(fps) => setRecord({ fps })} />
          </div>
          <div className="stack">
            <span className="label">Encoder</span>
            <Select
              label="Encoder"
              value={record.encoder}
              disabled={locked}
              onChange={(encoder) => setRecord({ encoder })}
              options={[
                { value: "auto", label: encoder && system?.encoders[0].id !== "cpu" ? "Automatic: use the GPU" : "Automatic" },
                ...(system?.encoders ?? []).map((e) => ({ value: e.id, label: e.id === "cpu" ? "CPU (slower, any machine)" : e.label })),
              ]}
            />
          </div>
          <div className="stack">
            <span className="label">Quality</span>
            <Segmented label="Quality" value={record.quality} options={QUALITIES} disabled={locked} onChange={(quality) => setRecord({ quality })} />
            <span className="hint">
              {shelf?.megabytesPerMinute ? `Up to about ${Math.round(shelf.megabytesPerMinute)} MB per minute. ` : ""}
              Light keeps games running smoothly on a modest laptop.
            </span>
          </div>
          <div className="stack">
            <span className="label">Instant replay keeps</span>
            <Segmented label="Instant replay keeps" value={record.replaySeconds} options={REPLAYS} disabled={locked} onChange={(replaySeconds) => setRecord({ replaySeconds })} />
          </div>
          <div className="stack">
            <button type="button" className="button" disabled={testing || locked} onClick={test}>
              {testing ? "Testing for 3 seconds" : "Test this PC at 60 fps"}
            </button>
            {tested && <span className="hint">{tested}</span>}
          </div>
          <div className="stack">
            <span className="label">Hotkeys</span>
            {(
              [
                ["toggle", "Start or stop"],
                ["replay", "Save replay"],
                ["marker", "Drop a marker"],
              ] as const
            ).map(([name, label]) => (
              <HotkeyField
                key={name}
                label={label}
                value={hotkeys[name]}
                others={Object.entries(hotkeys).flatMap(([n, key]) => (n === name ? [] : [key]))}
                taken={taken.includes(hotkeys[name])}
                onChange={(key) => updateSettings({ hotkeys: { ...hotkeys, [name]: key } })}
              />
            ))}
            <div className="switch-row">
              <span>Tone when a hotkey works</span>
              <Toggle label="Play a tone when a hotkey works" on={record.cues} onChange={(cues) => setRecord({ cues })} />
            </div>
          </div>
          <div className="note">
            <strong>Crash-safe saving</strong>
            <span>Records to MKV so a crash loses nothing, then turns it into MP4 when you stop. Markers become chapters.</span>
          </div>
        </div>
      </aside>
    </>
  );
}

function SourceCard({ name, detail, on: chosen, disabled, onPick }: { name: string; detail: string; on: boolean; disabled: boolean; onPick: () => void }) {
  return (
    <button type="button" className="source" aria-pressed={chosen} disabled={disabled} onClick={onPick}>
      <strong className="clip-text">{name}</strong>
      <span className="mono">{detail}</span>
    </button>
  );
}

/** A small picture of the source, once a second. */
function Preview({ source, active }: { source: Source; active: boolean }) {
  /** undefined while the first picture is on its way */
  const [url, setUrl] = useState<string | null>();
  useEffect(() => {
    if (!active) return;
    let live = true;
    let shown: string | null = null;
    let timer = 0;
    const draw = async () => {
      if (!document.hidden) {
        const data = await api.sourcePreview(source).catch(() => null);
        if (!live) return;
        const next = data?.byteLength ? URL.createObjectURL(new Blob([data], { type: "image/jpeg" })) : null;
        setUrl(next);
        if (shown) URL.revokeObjectURL(shown);
        shown = next;
      }
      timer = window.setTimeout(draw, 1000);
    };
    void draw();
    return () => {
      live = false;
      clearTimeout(timer);
      if (shown) URL.revokeObjectURL(shown);
      setUrl(undefined);
    };
  }, [source, active]);
  if (url === undefined) return null;
  return url ? <img src={url} alt="Live preview of the source" draggable={false} /> : <span className="stage-wait">No preview. The window may be minimized.</span>;
}

const BARS = 24;

/** Draws straight to the page, so ten updates a second never rerender the screen. */
function Meters({ active, system, microphone }: { active: boolean; system: boolean; microphone: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!active) return;
    const held: Record<string, number> = { system: 0, microphone: 0 };
    return on<Levels>("levels", (levels) => {
      for (const name of ["system", "microphone"] as const) {
        const peak = levels[name] ?? 0;
        const bars = peak > 0.001 ? Math.round(((20 * Math.log10(peak) + 60) / 60) * BARS) : 0;
        held[name] = Math.max(bars, held[name] - 1.5);
        root.current?.querySelectorAll(`[data-meter=${name}] i`).forEach((bar, i) => bar.classList.toggle("lit", i < held[name]));
      }
    });
  }, [active]);
  const row = (name: string, label: string, enabled: boolean) => (
    <div className="meter" data-meter={name}>
      <span>{label}</span>
      {enabled ? (
        <div>
          {Array.from({ length: BARS }, (_, i) => (
            <i key={i} />
          ))}
        </div>
      ) : (
        <em>off</em>
      )}
    </div>
  );
  return (
    <div className="meters" ref={root} aria-hidden="true">
      {row("system", "System", system)}
      {row("microphone", "Mic", microphone)}
    </div>
  );
}
