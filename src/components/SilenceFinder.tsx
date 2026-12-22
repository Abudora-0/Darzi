import { useEffect, useRef, useState } from "react";
import { asFailure, startListening, type Failure, type Segment } from "../lib/api";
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

interface Props {
  path: string;
  disabled: boolean;
  onFound: (parts: Segment[], gap: number) => void;
}

export function SilenceFinder({ path, disabled, onFound }: Props) {
  const [open, setOpen] = useState(false);
  const [below, setBelow] = useState(28);
  const [gap, setGap] = useState(1);
  const [running, setRunning] = useState<Running | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const job = useRef<ReturnType<typeof startListening> | null>(null);

  useEffect(() => {
    setFailure(null);
    return () => void job.current?.cancel();
  }, [path]);

  const find = async () => {
    setFailure(null);
    setRunning({ value: 0, message: "Listening for silence", started: Date.now(), cancelling: false });
    const started = startListening(path, below, gap, (value, message) => setRunning((r) => r && { ...r, value, message }));
    job.current = started;
    try {
      const parts = await started.done;
      onFound(parts, gap);
      setOpen(false);
    } catch (error) {
      const failed = asFailure(error);
      if (!failed.cancelled) setFailure(failed);
    } finally {
      job.current = null;
      setRunning(null);
    }
  };
  const cancel = () => {
    void job.current?.cancel();
    setRunning((r) => r && { ...r, cancelling: true });
  };

  if (!open) {
    return (
      <button type="button" className="button" disabled={disabled} onClick={() => setOpen(true)}>
        Skip silent parts
      </button>
    );
  }
  return (
    <div className="silence" role="group" aria-label="Skip silent parts">
      <div className="between">
        <strong>Skip silent parts</strong>
        <button type="button" className="icon-button" aria-label="Close" disabled={running !== null} onClick={() => setOpen(false)}>
          <Cross />
        </button>
      </div>
      {running ? (
        <JobProgress running={running} cancel={cancel} />
      ) : (
        <>
          <span className="hint">Background noise</span>
          <Segmented label="Background noise" value={below} options={NOISE} onChange={setBelow} />
          <span className="hint">Drop pauses longer than</span>
          <Segmented label="Drop pauses longer than" value={gap} options={GAPS} onChange={setGap} />
          <button type="button" className="button" disabled={disabled} onClick={find}>
            Find and mark the rest
          </button>
        </>
      )}
      {failure && <FailureCard failure={failure} onClose={() => setFailure(null)} />}
    </div>
  );
}
