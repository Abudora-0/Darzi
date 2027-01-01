import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask } from "@tauri-apps/plugin-dialog";
import { TitleBar } from "./components/TitleBar";
import { api, on, type RecordStatus, type Settings, type SystemInfo } from "./lib/api";
import { SharedContext, type ScreenProps, type Tab } from "./lib/shared";
import { Convert } from "./screens/Convert";
import { Cut } from "./screens/Cut";
import { Join } from "./screens/Join";
import { Record } from "./screens/Record";
import { SettingsDialog } from "./screens/SettingsDialog";

const TABS: Tab[] = ["cut", "join", "convert", "record"];
const SCREENS = { cut: Cut, join: Join, convert: Convert, record: Record };

type Incoming = Partial<{ [T in Tab]: ScreenProps["incoming"] }>;

export function App() {
  const [tab, setTab] = useState<Tab>("cut");
  const [chips, setChips] = useState<Partial<{ [T in Tab]: string }>>({});
  const [incoming, setIncoming] = useState<Incoming>({});
  const [system, setSystem] = useState<SystemInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [dropping, setDropping] = useState(false);
  const [recording, setRecording] = useState(false);

  useEffect(() => {
    void api.settings().then(setSettings, () => getCurrentWindow().show());
    void api.systemInfo().then(setSystem);
  }, []);
  const ready = settings !== null;
  useEffect(() => {
    if (ready) void getCurrentWindow().show();
  }, [ready]);
  useEffect(() => on<Settings>("settings", setSettings), []);
  useEffect(() => on<RecordStatus>("record-status", (status) => setRecording(status.phase === "recording")), []);

  const theme = settings?.theme;
  useEffect(() => {
    if (!theme) return;
    const windows = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && windows.matches);
      document.documentElement.dataset.theme = dark ? "dark" : "light";
      // Shows at the edges while the window is resized.
      void getCurrentWindow().setBackgroundColor(getComputedStyle(document.documentElement).getPropertyValue("--ground").trim());
    };
    apply();
    windows.addEventListener("change", apply);
    return () => windows.removeEventListener("change", apply);
  }, [theme]);

  const send = useCallback((target: Tab, paths: string[]) => {
    setIncoming((old) => ({ ...old, [target]: { paths, at: Date.now() } }));
    setTab(target);
  }, []);

  const latest = useRef(settings);
  latest.current = settings;
  const saving = useRef(Promise.resolve());
  const updateSettings = useCallback((change: Partial<Settings>) => {
    const next = { ...latest.current!, ...change };
    latest.current = next;
    setSettings(next);
    // One after another, so an older save never lands last.
    saving.current = saving.current.then(() => api.saveSettings(next)).catch(() => undefined);
  }, []);

  useEffect(() => {
    const stop = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setDropping(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop" && payload.paths.length) send(tab === "record" ? "cut" : tab, payload.paths);
    });
    return () => void stop.then((off) => off());
  }, [tab, send]);

  useEffect(() => {
    const stop = getCurrentWindow().onCloseRequested(async (event) => {
      if (!(await api.hasJobs())) return;
      const leave = await ask(recording ? "A recording is running. Closing Darzi stops and saves it." : "A job is still running. Closing Darzi stops it and removes its unfinished files.", {
        title: "Close Darzi?",
        kind: "warning",
        okLabel: "Stop and close",
        cancelLabel: "Keep working",
      });
      if (!leave) event.preventDefault();
    });
    return () => void stop.then((off) => off());
  }, [recording]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const index = "1234".indexOf(event.key);
      if (event.ctrlKey && index >= 0 && event.key && !document.querySelector("dialog[open]")) {
        event.preventDefault();
        setTab(TABS[index]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // A mouse click should not leave focus on a button, or Space would press it again instead of playing.
  useEffect(() => {
    const onMouseDown = (event: MouseEvent) => {
      const button = (event.target as HTMLElement).closest("button");
      if (!button || button.matches("[role=combobox]")) return;
      event.preventDefault();
      (document.activeElement as HTMLElement | null)?.blur();
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, []);

  const setChip = useMemo(() => {
    const make = (t: Tab) => (text: string) => setChips((old) => (old[t] === text ? old : { ...old, [t]: text }));
    return { cut: make("cut"), join: make("join"), convert: make("convert"), record: make("record") };
  }, []);

  const shared = useMemo(
    () => settings && { system, settings, updateSettings, send },
    [system, settings, updateSettings, send],
  );
  if (!shared) return null;

  return (
    <SharedContext value={shared}>
      <div className={dropping ? "app dropping" : "app"}>
        <TitleBar tab={tab} onTab={setTab} chip={chips[tab]} system={system} recording={recording} onSettings={() => setShowSettings(true)} />
        {TABS.map((name) => {
          const Screen = SCREENS[name];
          return (
            <main key={name} id={`screen-${name}`} role="tabpanel" aria-labelledby={`tab-${name}`} className={`screen ${name}`} hidden={tab !== name}>
              <Screen active={tab === name} incoming={incoming[name] ?? null} setChip={setChip[name]} />
            </main>
          );
        })}
        {showSettings && <SettingsDialog onClose={() => setShowSettings(false)} />}
      </div>
    </SharedContext>
  );
}
