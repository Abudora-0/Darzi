import { useEffect, useState, type PointerEvent } from "react";
import { api } from "../lib/api";

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Fills one display. Drag to draw a region, Esc to leave. */
export function RegionPicker() {
  const [box, setBox] = useState<Box | null>(null);
  const [start, setStart] = useState<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") void api.regionPicked(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Regions are in real pixels, and video needs even sizes.
  const pixels = (value: number) => Math.round(value * window.devicePixelRatio);
  const even = (value: number) => pixels(value) & ~1;

  const down = (event: PointerEvent) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    setStart({ x: event.clientX, y: event.clientY });
    setBox(null);
  };
  const move = (event: PointerEvent) => {
    if (!start) return;
    const x = Math.max(0, Math.min(event.clientX, window.innerWidth));
    const y = Math.max(0, Math.min(event.clientY, window.innerHeight));
    setBox({ x: Math.min(x, start.x), y: Math.min(y, start.y), width: Math.abs(x - start.x), height: Math.abs(y - start.y) });
  };
  const up = () => {
    setStart(null);
    if (!box || even(box.width) < 64 || even(box.height) < 64) return setBox(null);
    void api.regionPicked({ x: pixels(box.x), y: pixels(box.y), width: even(box.width), height: even(box.height) });
  };

  return (
    <div className="picker" onPointerDown={down} onPointerMove={move} onPointerUp={up}>
      {box ? (
        <div className="picker-box" style={{ left: box.x, top: box.y, width: box.width, height: box.height }}>
          <span className="mono">
            {even(box.width)}x{even(box.height)}
          </span>
        </div>
      ) : (
        <p className="picker-hint">
          <span className="display">Drag to draw the region</span>
          <span>Press Esc to go back</span>
        </p>
      )}
    </div>
  );
}
