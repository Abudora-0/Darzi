import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { api, type Segment } from "../lib/api";
import { clock, short } from "../lib/format";
import { belongsToControl } from "../lib/shared";
import { Minus, Plus } from "./icons";

export interface Mark extends Segment {
  id: number;
}

type KeyEvent = globalThis.KeyboardEvent;

interface View {
  from: number;
  to: number;
}

interface Props {
  active: boolean;
  path: string;
  duration: number;
  fps: number;
  keys: number[];
  chapters: number[];
  time: number;
  marks: Mark[];
  selected: number | null;
  onSeek: (time: number) => void;
  onSelect: (id: number) => void;
  /** Moves one edge. Snapping is up to the caller. */
  onEdge: (id: number, edge: "start" | "end", time: number) => void;
}

const STEPS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200];
const TILE = 95;

const Thumbs = memo(function Thumbs({ path, view, width, duration }: { path: string; view: View; width: number; duration: number }) {
  const [images, setImages] = useState<Record<string, string>>({});
  const count = Math.max(1, Math.round(width / TILE));
  const times = useMemo(() => {
    const step = (view.to - view.from) / count;
    return Array.from({ length: count }, (_, i) => Math.min(view.from + step * (i + 0.5), Math.max(0, duration - 0.1)));
  }, [view, count, duration]);

  useEffect(() => setImages({}), [path]);
  useEffect(() => {
    let live = true;
    const timer = setTimeout(async () => {
      for (const time of times) {
        if (!live) return;
        const url = await api.thumbnail(path, Math.round(time * 10) / 10).catch(() => null);
        if (live && url) setImages((old) => ({ ...old, [time.toFixed(1)]: url }));
      }
    }, 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [path, times]);

  return (
    <div className="thumbs">
      {times.map((time, i) => {
        const url = images[time.toFixed(1)];
        return <span key={i} style={url ? { backgroundImage: `url("${url}")` } : undefined} />;
      })}
    </div>
  );
});

const Wave = memo(function Wave({ path, view, width, keys }: { path: string; view: View; width: number; keys: number[] }) {
  const [wave, setWave] = useState<{ per_second: number; peaks: number[] } | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    let live = true;
    setWave(null);
    api.waveform(path).then((w) => live && setWave(w), () => undefined);
    return () => {
      live = false;
    };
  }, [path]);

  useLayoutEffect(() => {
    const element = canvas.current;
    if (!element || !width) return;
    const height = element.clientHeight;
    const ratio = window.devicePixelRatio;
    element.width = width * ratio;
    element.height = height * ratio;
    const pen = element.getContext("2d")!;
    pen.scale(ratio, ratio);
    const perPixel = (view.to - view.from) / width;

    if (wave?.peaks.length) {
      pen.fillStyle = getComputedStyle(element).color;
      const middle = height / 2;
      for (let x = 0; x < width; x += 6) {
        const first = Math.floor((view.from + x * perPixel) * wave.per_second);
        const last = Math.max(first + 1, Math.ceil((view.from + (x + 6) * perPixel) * wave.per_second));
        let peak = 0;
        for (let i = first; i < last; i++) peak = Math.max(peak, wave.peaks[i] ?? 0);
        const bar = Math.max(2, (peak / 255) * (height - 4));
        pen.beginPath();
        pen.roundRect(x, middle - bar / 2, 4, bar, 2);
        pen.fill();
      }
    }
  }, [wave, view, width]);

  const visible = useMemo(() => {
    const inside = keys.filter((k) => k >= view.from && k <= view.to);
    return inside.length * 3 < width ? inside : [];
  }, [keys, view, width]);

  return (
    <>
      <div className="key-ticks">
        {visible.map((key) => (
          <i key={key} style={{ left: `${((key - view.from) / (view.to - view.from)) * 100}%` }} />
        ))}
      </div>
      <canvas ref={canvas} className="wave" aria-hidden="true" />
      {wave && !wave.peaks.length && <span className="no-sound hint">This video has no sound</span>}
    </>
  );
});

export function Timeline({ active, path, duration, fps, keys, chapters, time, marks, selected, onSeek, onSelect, onEdge }: Props) {
  const area = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [view, setView] = useState<View>({ from: 0, to: duration });
  const [pointed, setPointed] = useState<number | null>(null);

  useEffect(() => setView({ from: 0, to: duration }), [path, duration]);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => setWidth(Math.round(entry.contentRect.width)));
    observer.observe(area.current!);
    return () => observer.disconnect();
  }, []);

  const span = view.to - view.from;
  const zoom = useCallback(
    (factor: number, around: number) =>
      setView((old) => {
        const length = Math.min(duration, Math.max(Math.min(1, duration), (old.to - old.from) * factor));
        const share = (around - old.from) / (old.to - old.from);
        const from = Math.max(0, Math.min(duration - length, around - length * share));
        return { from, to: from + length };
      }),
    [duration],
  );
  const pan = useCallback(
    (seconds: number) =>
      setView((old) => {
        const length = old.to - old.from;
        const from = Math.max(0, Math.min(duration - length, old.from + seconds));
        return { from, to: from + length };
      }),
    [duration],
  );

  // Keep the playhead on screen while playing or stepping.
  useEffect(() => {
    setView((old) => {
      if (time >= old.from && time <= old.to) return old;
      const length = old.to - old.from;
      const from = Math.max(0, Math.min(duration - length, time - length * 0.1));
      return { from, to: from + length };
    });
  }, [time, duration]);

  useEffect(() => {
    const element = area.current!;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const box = element.getBoundingClientRect();
      if (event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
        pan(((event.deltaX || event.deltaY) / box.width) * span);
      } else {
        zoom(event.deltaY > 0 ? 1.25 : 0.8, view.from + ((event.clientX - box.left) / box.width) * span);
      }
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  }, [pan, zoom, span, view.from]);

  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyEvent) => {
      if (belongsToControl(event) || event.ctrlKey || event.altKey || event.metaKey) return;
      if (event.key === "+" || event.key === "=") zoom(0.625, time);
      if (event.key === "-") zoom(1.6, time);
      if (event.key === "0") setView({ from: 0, to: duration });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, zoom, time, duration]);

  const timeAt = (clientX: number) => {
    const box = area.current!.getBoundingClientRect();
    return Math.max(0, Math.min(duration, view.from + ((clientX - box.left) / box.width) * span));
  };
  const drag = (event: PointerEvent, move: (time: number) => void, atOnce = true) => {
    if (event.button !== 0) return;
    event.stopPropagation();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    if (atOnce) move(timeAt(event.clientX));
    const onMove = (e: globalThis.PointerEvent) => move(timeAt(e.clientX));
    const stop = () => {
      target.removeEventListener("pointermove", onMove);
      target.removeEventListener("pointerup", stop);
      target.removeEventListener("pointercancel", stop);
    };
    target.addEventListener("pointermove", onMove);
    target.addEventListener("pointerup", stop);
    target.addEventListener("pointercancel", stop);
  };
  const nudge = (event: KeyboardEvent, mark: Mark, edge: "start" | "end") => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    event.stopPropagation();
    onEdge(mark.id, edge, mark[edge] + (step * (event.shiftKey ? 10 : 1)) / fps);
  };

  const place = (t: number) => `${((t - view.from) / span) * 100}%`;
  const step = STEPS.find((s) => (s / span) * width >= 80) ?? STEPS[STEPS.length - 1];
  const ticks: number[] = [];
  for (let t = Math.ceil(view.from / step) * step; t <= view.to; t += step) ticks.push(t);

  return (
    <section className="timeline on-dark" aria-label="Timeline">
      <div className="between timeline-head">
        <span className="label">
          Timeline · {marks.length} {marks.length === 1 ? "segment" : "segments"} kept
        </span>
        <div className="legend">
          <span>
            <i className="swatch" />
            Kept
          </span>
          <span>
            <i className="tick" />
            Keyframe
          </span>
          <button type="button" className="icon-button" aria-label="Zoom out" title="Zoom out (-)" onClick={() => zoom(1.6, time)}>
            <Minus />
          </button>
          <button type="button" className="icon-button" aria-label="Zoom in" title="Zoom in (+)" onClick={() => zoom(0.625, time)}>
            <Plus />
          </button>
        </div>
      </div>

      <div className="timeline-area" ref={area} onPointerDown={(event) => drag(event, onSeek)} onPointerMove={(event) => setPointed(timeAt(event.clientX))} onPointerLeave={() => setPointed(null)}>
        <div className="ruler">
          {ticks.map((t) => (
            <span key={t} className="mono" style={{ left: place(t) }}>
              {step < 1 ? `${short(Math.floor(t + 1e-6))}.${Math.round((t % 1) * 10) % 10}` : short(t)}
            </span>
          ))}
          {chapters.map((at, i) =>
            at < view.from || at > view.to ? null : (
              <button key={at} type="button" className="flag" style={{ left: place(at) }} aria-label={`Go to marker ${i + 1} at ${short(at)}`} title={`Marker ${i + 1}`} onPointerDown={(event) => event.stopPropagation()} onClick={() => onSeek(at)} />
            ),
          )}
        </div>
        {pointed !== null && (
          <span className="mono pointed" style={{ left: place(pointed) }}>
            {clock(pointed)}
          </span>
        )}
        <div className="tracks">
          <Thumbs path={path} view={view} width={width} duration={duration} />
          <Wave path={path} view={view} width={width} keys={keys} />
          {marks.map((mark, i) =>
            mark.end < view.from || mark.start > view.to ? null : (
              <div
                key={mark.id}
                className={mark.id === selected ? "mark selected" : "mark"}
                style={{ left: place(mark.start), width: `${((mark.end - mark.start) / span) * 100}%` }}
                onPointerDown={() => onSelect(mark.id)}
              >
                {(["start", "end"] as const).map((edge) => (
                  <span
                    key={edge}
                    className={`edge ${edge}`}
                    role="slider"
                    tabIndex={0}
                    aria-label={`${edge === "start" ? "Start" : "End"} of segment ${i + 1}`}
                    aria-valuemin={0}
                    aria-valuemax={duration}
                    aria-valuenow={mark[edge]}
                    aria-valuetext={short(mark[edge])}
                    onKeyDown={(event) => nudge(event, mark, edge)}
                    onPointerDown={(event) => {
                      onSelect(mark.id);
                      // A click beside the exact edge must not move it, only a drag may.
                      const offset = mark[edge] - timeAt(event.clientX);
                      drag(event, (t) => onEdge(mark.id, edge, t + offset), false);
                    }}
                  />
                ))}
                <span className="mono name">S{i + 1}</span>
              </div>
            ),
          )}
          {time >= view.from && time <= view.to && <div className="playhead" style={{ left: place(time) }} />}
        </div>
      </div>
      <Scroller view={view} duration={duration} onPan={pan} />
    </section>
  );
}

function Scroller({ view, duration, onPan }: { view: View; duration: number; onPan: (seconds: number) => void }) {
  const bar = useRef<HTMLDivElement>(null);
  const whole = view.to - view.from >= duration - 0.001;
  const onPointerDown = (event: PointerEvent) => {
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    let last = event.clientX;
    const move = (e: globalThis.PointerEvent) => {
      onPan(((e.clientX - last) / bar.current!.clientWidth) * duration);
      last = e.clientX;
    };
    const stop = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", stop);
      target.removeEventListener("pointercancel", stop);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", stop);
    target.addEventListener("pointercancel", stop);
  };
  return (
    <div className="timeline-scroll" ref={bar} aria-hidden="true">
      {!whole && (
        <i onPointerDown={onPointerDown} style={{ left: `${(view.from / duration) * 100}%`, width: `${((view.to - view.from) / duration) * 100}%` }} />
      )}
    </div>
  );
}
