import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { api, type Crop, type Media } from "../lib/api";
import { short } from "../lib/format";
import { Segmented, Slider } from "./controls";
import { Cross } from "./icons";

const SHAPES = [
  { value: 0, label: "Free" },
  { value: 16 / 9, label: "16:9" },
  { value: 9 / 16, label: "9:16" },
  { value: 1, label: "1:1" },
  { value: 4 / 5, label: "4:5" },
  { value: 4 / 3, label: "4:3" },
];
const WHOLE: Crop = { x: 0, y: 0, width: 1, height: 1 };
const LEAST = 0.05;
const CORNERS = ["nw", "ne", "sw", "se"] as const;
type Corner = (typeof CORNERS)[number];

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/** The largest box of this shape in the middle of the old one. `shape` compares shares, not pixels. */
function shaped(box: Crop, shape: number): Crop {
  if (!shape) return box;
  const width = Math.min(1, Math.max(box.width, box.height * shape), shape);
  const height = width / shape;
  return {
    width,
    height,
    x: clamp(box.x + (box.width - width) / 2, 0, 1 - width),
    y: clamp(box.y + (box.height - height) / 2, 0, 1 - height),
  };
}

function resized(box: Crop, corner: Corner, x: number, y: number, shape: number): Crop {
  const west = corner.endsWith("w");
  const north = corner.startsWith("n");
  // The opposite corner stays where it is.
  const fixedX = west ? box.x + box.width : box.x;
  const fixedY = north ? box.y + box.height : box.y;
  const roomX = west ? fixedX : 1 - fixedX;
  const roomY = north ? fixedY : 1 - fixedY;
  let width = clamp(west ? fixedX - x : x - fixedX, LEAST, roomX);
  let height = clamp(north ? fixedY - y : y - fixedY, LEAST, roomY);
  if (shape) {
    width = Math.min(Math.max(width, height * shape), roomX, roomY * shape);
    height = width / shape;
  }
  return { width, height, x: west ? fixedX - width : fixedX, y: north ? fixedY - height : fixedY };
}

export function CropDialog({ media, value, onDone, onClose }: { media: Media; value: Crop | null; onDone: (crop: Crop | null) => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState(value ?? WHOLE);
  const [aspect, setAspect] = useState(0);
  const [time, setTime] = useState(Math.min(1, media.duration / 2));
  const [still, setStill] = useState<string | null>(null);
  const video = media.video!;
  const shape = aspect * (video.height / video.width);

  useEffect(() => dialog.current?.showModal(), []);
  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => api.still(media.path, Math.round(time * 10) / 10).then((url) => live && setStill(url), () => undefined), 150);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [media.path, time]);

  const follow = (event: PointerEvent, change: (x: number, y: number) => void) => {
    if (event.button !== 0) return;
    event.stopPropagation();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    const frame = area.current!.getBoundingClientRect();
    const move = (e: globalThis.PointerEvent) => change((e.clientX - frame.left) / frame.width, (e.clientY - frame.top) / frame.height);
    const stop = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", stop);
      target.removeEventListener("pointercancel", stop);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", stop);
    target.addEventListener("pointercancel", stop);
  };
  const shift = (from: Crop, dx: number, dy: number) => setBox({ ...from, x: clamp(from.x + dx, 0, 1 - from.width), y: clamp(from.y + dy, 0, 1 - from.height) });
  const grab = (event: PointerEvent) => {
    const frame = area.current!.getBoundingClientRect();
    const start = { x: (event.clientX - frame.left) / frame.width, y: (event.clientY - frame.top) / frame.height };
    follow(event, (x, y) => shift(box, x - start.x, y - start.y));
  };
  const onKey = (event: KeyboardEvent) => {
    const [dx, dy] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key] ?? [0, 0];
    if (!dx && !dy) return;
    event.preventDefault();
    if (event.shiftKey) setBox(resized(box, "se", box.x + box.width + dx * 0.01, box.y + box.height + dy * 0.01, shape));
    else shift(box, dx * 0.01, dy * 0.01);
  };
  const pick = (next: number) => {
    setAspect(next);
    setBox((old) => shaped(old, next * (video.height / video.width)));
  };
  const even = (share: number, whole: number) => Math.round((share * whole) / 2) * 2;
  const done = () => {
    onDone(box.width > 0.999 && box.height > 0.999 ? null : box);
    dialog.current?.close();
  };
  const percent = (share: number) => `${share * 100}%`;

  return (
    <dialog ref={dialog} className="settings crop" aria-labelledby="crop-title" onClose={onClose}>
      <div className="settings-body">
        <header className="between">
          <h2 id="crop-title" className="display">
            Crop
          </h2>
          <button type="button" className="icon-button" aria-label="Close without cropping" onClick={() => dialog.current?.close()}>
            <Cross />
          </button>
        </header>
        <div className="crop-stage on-dark">
          <div ref={area} className="crop-area" style={{ aspectRatio: `${video.width} / ${video.height}`, width: `min(100%, 52vh * ${video.width / video.height})` }}>
            {still && <img src={still} alt="" draggable={false} />}
            <div
              className="crop-box"
              role="group"
              tabIndex={0}
              aria-label="Part to keep. Arrow keys move it, Shift and arrow keys change its size."
              style={{ left: percent(box.x), top: percent(box.y), width: percent(box.width), height: percent(box.height) }}
              onPointerDown={grab}
              onKeyDown={onKey}
            >
              {CORNERS.map((corner) => (
                <i key={corner} className={corner} onPointerDown={(event) => follow(event, (x, y) => setBox(resized(box, corner, x, y, shape)))} />
              ))}
            </div>
          </div>
        </div>
        {media.duration > 1 && (
          <div className="row">
            <span className="hint">Show</span>
            <Slider label="Time of the shown picture" value={time} min={0} max={Math.max(0, media.duration - 0.3)} step={0.1} onChange={setTime} />
            <span className="mono">{short(time)}</span>
          </div>
        )}
        <Segmented label="Shape" value={aspect} options={SHAPES} onChange={pick} />
        <footer>
          <span className="mono grow">
            {even(box.width, video.width)}x{even(box.height, video.height)}
          </span>
          <button type="button" className="button" onClick={() => (setAspect(0), setBox(WHOLE))}>
            Whole picture
          </button>
          <button type="button" className="button primary" onClick={done}>
            Use this crop
          </button>
        </footer>
      </div>
    </dialog>
  );
}
