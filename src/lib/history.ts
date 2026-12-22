import { useCallback, useRef, useState } from "react";

const STEPS = 100;

/** State with undo and redo. */
export function useHistory<T>(initial: T) {
  const [state, setState] = useState<{ past: T[]; now: T; next: T[] }>({ past: [], now: initial, next: [] });
  const last = useRef({ key: "", at: 0 });

  /** Changes with the same key in quick succession, such as a drag, become one step. */
  const change = useCallback((update: (old: T) => T, key = "") => {
    const at = Date.now();
    const goesOn = key !== "" && key === last.current.key && at - last.current.at < 800;
    last.current = { key, at };
    setState((old) => {
      const now = update(old.now);
      if (now === old.now) return old;
      return { past: goesOn ? old.past : [...old.past, old.now].slice(-STEPS), now, next: [] };
    });
  }, []);
  const undo = useCallback(() => {
    last.current.key = "";
    setState((old) => (old.past.length ? { past: old.past.slice(0, -1), now: old.past[old.past.length - 1], next: [old.now, ...old.next] } : old));
  }, []);
  const redo = useCallback(() => {
    last.current.key = "";
    setState((old) => (old.next.length ? { past: [...old.past, old.now], now: old.next[0], next: old.next.slice(1) } : old));
  }, []);
  /** Starts over with a new value and nothing to undo. */
  const reset = useCallback((now: T) => setState({ past: [], now, next: [] }), []);

  return { value: state.now, change, undo, redo, reset, canUndo: state.past.length > 0, canRedo: state.next.length > 0 };
}
