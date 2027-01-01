import { useEffect, useRef, useState, type ReactNode } from "react";
import { asFailure, findScenes, findSound, type Failure, type Segment } from "../lib/api";
import { Segmented } from "./controls";
import { Cross } from "./icons";
import { FailureCard, JobProgress, type Running } from "./job";

/** How many dB under the loud parts still count as sound. */
const NOISE = [
  { value: 36, label: "None" },
  { value: 28, label: "Some" },
  { value: 20, label: "A lot" },
];
const GAPS = [0.5, 1, 2, 4].map((value) => ({ value, label: `${value} s` }));
/** How different two pictures must be to count as a new shot. */
const CHANGES = [
  { value: 6, label: "Small" },
  { value: 10, label: "Normal" },
  { value: 20, label: "Big" },
];

type Search = (onProgress: (value: number, message: string) => void) => { done: Promise<Segment[]>; cancel: () => Promise<void> };

/** Runs one search at a time and stops it when another video opens. */
function useSearch(path: string) {
  const [running, setRunning] = useState<Running | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const job = useRef<ReturnType<Search> | null>(null);

  useEffect(() => {
    setFailure(null);
    return () => void job.current?.cancel();
  }, [path]);

  const run = async (search: Search) => {
    setFailure(null);
    setRunning({ value: 0, message: "Starting", started: Date.now(), cancelling: false });
    job.current = search((value, message) => setRunning((r) => r && { ...r, value, message }));
    try {
      return await job.current.done;
    } catch (error) {
      const failed = asFailure(error);
      if (!failed.cancelled) setFailure(failed);
      return null;
    } finally {
      job.current = null;
      setRunning(null);
    }
  };
  const cancel = () => {
    void job.current?.cancel();
    setRunning((r) => r && { ...r, cancelling: true });
  };
  return { running, failure, run, cancel, forget: () => setFailure(null) };
}

interface Props {
  path: string;
  sound: boolean;
  disabled: boolean;
  onSound: (parts: Segment[], gap: number) => void;
  onScenes: (parts: Segment[]) => void;
}

/** Marks segments by listening for pauses or by looking for scene changes. */
export function Finders({ path, sound, disabled, onSound, onScenes }: Props) {
  const [open, setOpen] = useState<"silence" | "scenes" | null>(null);
  const [below, setBelow] = useState(28);
  const [gap, setGap] = useState(1);
  const [change, setChange] = useState(10);
  const { running, failure, run, cancel, forget } = useSearch(path);

  const listen = async () => {
    const parts = await run((progress) => findSound(path, below, gap, progress));
    if (!parts) return;
    onSound(parts, gap);
    setOpen(null);
  };
  const look = async () => {
    const parts = await run((progress) => findScenes(path, change, progress));
    if (!parts) return;
    onScenes(parts);
    setOpen(null);
  };
  const panel = (title: string, fields: ReactNode) => (
    <div className="silence" role="group" aria-label={title}>
      <div className="between">
        <strong>{title}</strong>
        <button type="button" className="icon-button" aria-label="Close" disabled={running !== null} onClick={() => setOpen(null)}>
          <Cross />
        </button>
      </div>
      {running ? <JobProgress running={running} cancel={cancel} /> : fields}
      {failure && <FailureCard failure={failure} onClose={forget} />}
    </div>
  );

  if (open === "silence")
    return panel(
      "Skip silent parts",
      <>
        <span className="hint">Background noise</span>
        <Segmented label="Background noise" value={below} options={NOISE} onChange={setBelow} />
        <span className="hint">Drop pauses longer than</span>
        <Segmented label="Drop pauses longer than" value={gap} options={GAPS} onChange={setGap} />
        <button type="button" className="button" disabled={disabled} onClick={listen}>
          Find and mark the rest
        </button>
      </>,
    );
  if (open === "scenes")
    return panel(
      "Split at scenes",
      <>
        <span className="hint">How big a change starts a new scene</span>
        <Segmented label="How big a change starts a new scene" value={change} options={CHANGES} onChange={setChange} />
        <button type="button" className="button" disabled={disabled} onClick={look}>
          Find and mark each scene
        </button>
      </>,
    );
  return (
    <div className="row">
      {sound && (
        <button type="button" className="button grow" disabled={disabled} onClick={() => setOpen("silence")}>
          Skip silent parts
        </button>
      )}
      <button type="button" className="button grow" disabled={disabled} onClick={() => setOpen("scenes")}>
        Split at scenes
      </button>
    </div>
  );
}
