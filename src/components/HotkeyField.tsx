import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";

const MODIFIERS = ["Control", "Shift", "Alt", "Meta"];

/** Names a key press the way the global shortcut parser reads it, or gives null when it would clash with typing. */
function nameOf(event: KeyboardEvent) {
  const parts = [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift"].filter(Boolean);
  const key = event.code.replace(/^(Key|Digit)/, "");
  const functionKey = /^F\d{1,2}$/.test(key);
  if (!functionKey && !event.ctrlKey && !event.altKey) return null;
  return [...parts, key].join("+");
}

export function HotkeyField(props: { label: string; value: string; others: string[]; taken: boolean; onChange: (value: string) => void }) {
  const { label, value, others, taken, onChange } = props;
  const [listening, setListening] = useState(false);
  const [problem, setProblem] = useState("");
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!listening) return;
    void api.pauseHotkeys(true);
    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (MODIFIERS.includes(event.key)) return;
      if (event.key === "Escape") return setListening(false);
      const name = nameOf(event);
      if (!name) return setProblem("Use F1 to F12, or add Ctrl or Alt");
      if (others.includes(name)) return setProblem(`${name} is already used here`);
      onChange(name);
      setListening(false);
    };
    const stop = () => setListening(false);
    const onPointerDown = (event: PointerEvent) => {
      if (!button.current?.contains(event.target as Node)) stop();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("blur", stop);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("blur", stop);
      setProblem("");
      void api.pauseHotkeys(false);
    };
  }, [listening]);

  return (
    <div className="hotkey">
      <div className="between">
        <span>{label}</span>
        <button ref={button} type="button" className="key" aria-label={`${label}, ${value}. Change`} title="Click, then press a key" onClick={() => setListening(!listening)}>
          {listening ? "Press a key" : value}
        </button>
      </div>
      {(problem || taken) && <span className="hint">{problem || "This key is taken by another program or cannot be used. Pick a different one."}</span>}
    </div>
  );
}
