import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { Cross, Logo } from "../components/icons";
import { api } from "../lib/api";
import { useShared } from "../lib/shared";

export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const { settings, updateSettings, system } = useShared();
  const dialog = useRef<HTMLDialogElement>(null);
  const [recordings, setRecordings] = useState("");
  const [version, setVersion] = useState("");

  useEffect(() => {
    dialog.current?.showModal();
    void getVersion().then(setVersion);
  }, []);
  useEffect(() => void api.recordShelf().then((shelf) => setRecordings(shelf.folder)), [settings.recordDir]);

  const choose = async (name: "outputDir" | "recordDir") => {
    const folder = await open({ directory: true });
    if (folder) updateSettings({ [name]: folder });
  };

  return (
    <dialog ref={dialog} className="settings" aria-labelledby="settings-title" onClose={onClose} onClick={(event) => event.target === dialog.current && dialog.current.close()}>
      <div className="settings-body">
        <header className="between">
          <h2 id="settings-title" className="display">
            Settings
          </h2>
          <button type="button" className="icon-button" aria-label="Close settings" onClick={() => dialog.current?.close()}>
            <Cross />
          </button>
        </header>

        <Folder label="Cut, Join and Convert save to" value={settings.outputDir ?? "Same folder as the source"} onChange={() => choose("outputDir")} onReset={settings.outputDir ? () => updateSettings({ outputDir: null }) : undefined} />
        <Folder label="Recordings and replays save to" value={recordings} onChange={() => choose("recordDir")} onReset={settings.recordDir ? () => updateSettings({ recordDir: null }) : undefined} />

        <div className="stack">
          <span className="label">Video encoders on this PC</span>
          <ul className="encoders">
            {system?.encoders.map((encoder, i) => (
              <li key={encoder.id} className="between">
                <span>{encoder.label}</span>
                <span className="mono">{i === 0 ? "USED FIRST" : "WORKS"}</span>
              </li>
            ))}
            {!system && <li className="hint">Checking encoders</li>}
          </ul>
          <span className="hint">Each one passed a real test encode when Darzi started.</span>
        </div>

        <div className="stack">
          <span className="label">Keys in Cut</span>
          <dl className="shortcuts">
            {[
              ["Space", "Play or pause"],
              ["I, O", "Set in, set out"],
              ["S", "Split at the playhead"],
              ["P", "Play only the kept parts"],
              ["F", "Save the frame on screen as a PNG"],
              ["Left, Right", "One frame"],
              ["Shift + Left, Right", "One keyframe"],
              ["Home, End", "First and last frame"],
              ["Delete", "Remove the chosen segment"],
              ["Ctrl + Z, Ctrl + Y", "Undo, redo"],
              ["Ctrl + 1 to 4", "Change tab"],
            ].map(([key, text]) => (
              <div key={key}>
                <dt className="key">{key}</dt>
                <dd>{text}</dd>
              </div>
            ))}
          </dl>
        </div>

        <footer className="hint">
          <Logo size={20} />
          <span>Darzi {version}. Everything stays on this PC: no account, no uploads, no tracking.</span>
        </footer>
      </div>
    </dialog>
  );
}

function Folder({ label, value, onChange, onReset }: { label: string; value: string; onChange: () => void; onReset?: () => void }) {
  return (
    <div className="stack">
      <span className="label">{label}</span>
      <div className="row">
        <span className="folder-path clip-text" title={value}>
          {value}
        </span>
        <button type="button" className="button" onClick={onChange}>
          Change
        </button>
        {onReset && (
          <button type="button" className="button" onClick={onReset}>
            Reset
          </button>
        )}
      </div>
    </div>
  );
}
