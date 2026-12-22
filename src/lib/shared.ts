import { createContext, useContext, useEffect, useState } from "react";
import type { Settings, SystemInfo } from "./api";

export type Tab = "cut" | "join" | "convert" | "record";

export interface Shared {
  system: SystemInfo | null;
  settings: Settings;
  updateSettings: (change: Partial<Settings>) => void;
  /** Opens files in another tab. */
  send: (tab: Tab, paths: string[]) => void;
}

export const SharedContext = createContext<Shared | null>(null);

export function useShared() {
  const shared = useContext(SharedContext);
  if (!shared) throw new Error("SharedContext is missing");
  return shared;
}

export interface ScreenProps {
  active: boolean;
  /** Files dropped on this tab or sent from another one. */
  incoming: { paths: string[]; at: number } | null;
  setChip: (text: string) => void;
}

/** State that is still there the next time Darzi starts. */
export function useRemembered<T>(key: string, initial: T) {
  const [value, setValue] = useState<T>(() => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? "") as T;
    } catch {
      return initial;
    }
  });
  useEffect(() => localStorage.setItem(key, JSON.stringify(value)), [key, value]);
  return [value, setValue] as const;
}

/** True when a key press belongs to the focused control, so screen shortcuts must leave it alone. */
export function belongsToControl(event: KeyboardEvent) {
  const target = event.target as HTMLElement;
  if (target.closest("input, textarea, [role=combobox]") || document.querySelector("dialog[open]")) return true;
  const moves = event.key === " " || event.key === "Enter" || event.key.startsWith("Arrow");
  return moves && target.closest("button, [role=slider]") !== null;
}
