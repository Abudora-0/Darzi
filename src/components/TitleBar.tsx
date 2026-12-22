import type { KeyboardEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { SystemInfo } from "../lib/api";
import type { Tab } from "../lib/shared";
import { Cross, Gear, Logo, Minus, Square } from "./icons";

const TABS: [Tab, string][] = [
  ["cut", "Cut"],
  ["join", "Join"],
  ["convert", "Convert"],
  ["record", "Record"],
];

function engineText(system: SystemInfo | null) {
  if (!system) return "Checking encoders";
  if (!system.ffmpeg) return "FFmpeg is missing";
  const best = system.encoders[0];
  return best.id === "cpu" ? "CPU encoding" : `${best.label.replace("Intel ", "")} ready`;
}

export function TitleBar(props: { tab: Tab; onTab: (tab: Tab) => void; chip?: string; system: SystemInfo | null; recording: boolean; onSettings: () => void }) {
  const { tab, onTab, chip, system, recording, onSettings } = props;
  const appWindow = getCurrentWindow();
  const move = (event: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    const next = TABS[(TABS.findIndex(([id]) => id === tab) + step + TABS.length) % TABS.length][0];
    onTab(next);
    document.getElementById(`tab-${next}`)?.focus();
  };
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        <span className="wordmark display" data-tauri-drag-region>
          <Logo />
          Darzi
        </span>
        {chip && (
          <span className="chip clip-text" title={chip} data-tauri-drag-region>
            {chip}
          </span>
        )}
      </div>
      <div className="tabs" role="tablist" aria-label="Tools" onKeyDown={move}>
        {TABS.map(([id, name], i) => (
          <button
            key={id}
            id={`tab-${id}`}
            type="button"
            role="tab"
            aria-selected={tab === id}
            aria-controls={`screen-${id}`}
            tabIndex={tab === id ? 0 : -1}
            onClick={() => onTab(id)}
          >
            <span className="mono">0{i + 1}</span>
            {name}
            {id === "record" && recording && <i className="live" aria-label="recording" />}
          </button>
        ))}
      </div>
      <div className="right" data-tauri-drag-region>
        <span className={system ? "engine" : "engine waiting"} data-tauri-drag-region>
          <i />
          <span className="clip-text">{engineText(system)}</span>
        </span>
        <button type="button" className="window-button" aria-label="Settings" title="Settings" onClick={onSettings}>
          <Gear />
        </button>
        <button type="button" className="window-button" aria-label="Minimize" onClick={() => appWindow.minimize()}>
          <Minus />
        </button>
        <button type="button" className="window-button" aria-label="Maximize" onClick={() => appWindow.toggleMaximize()}>
          <Square />
        </button>
        <button type="button" className="window-button close" aria-label="Close" onClick={() => appWindow.close()}>
          <Cross />
        </button>
      </div>
    </header>
  );
}
