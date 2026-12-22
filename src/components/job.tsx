import { useCallback, useEffect, useRef, useState } from "react";
import { api, asFailure, startJob, type Failure, type Output, type Work } from "../lib/api";
import { about } from "../lib/format";

export interface Running {
  value: number;
  message: string;
  started: number;
  cancelling: boolean;
}

export interface JobState {
  running: Running | null;
  output: Output | null;
  failure: Failure | null;
  start: (work: Work) => Promise<Output | null>;
  cancel: () => void;
  fail: (error: unknown) => void;
  clear: () => void;
}

/** One job at a time for a screen. */
export function useJob(): JobState {
  const [running, setRunning] = useState<Running | null>(null);
  const [output, setOutput] = useState<Output | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const job = useRef<ReturnType<typeof startJob> | null>(null);

  const start = useCallback(async (work: Work) => {
    if (job.current) return null;
    setOutput(null);
    setFailure(null);
    setRunning({ value: 0, message: "Starting", started: Date.now(), cancelling: false });
    job.current = startJob(work, (value, message) => setRunning((r) => r && { ...r, value: Math.max(r.value, value), message }));
    try {
      const result = await job.current.done;
      setOutput(result);
      return result;
    } catch (error) {
      const failure = asFailure(error);
      setFailure(failure.cancelled ? null : failure);
      return null;
    } finally {
      job.current = null;
      setRunning(null);
    }
  }, []);

  const cancel = useCallback(() => {
    void job.current?.cancel();
    setRunning((r) => r && { ...r, cancelling: true });
  }, []);
  const fail = useCallback((error: unknown) => setFailure(asFailure(error)), []);
  const clear = useCallback(() => {
    setOutput(null);
    setFailure(null);
  }, []);

  return { running, output, failure, start, cancel, fail, clear };
}

function timeLeft({ value, started, cancelling }: Running) {
  const passed = (Date.now() - started) / 1000;
  if (cancelling || value < 0.05 || passed < 2) return "";
  return ` · ${about((passed / value) * (1 - value))} left`;
}

export function JobProgress({ running, cancel }: { running: Running; cancel: () => void }) {
  const percent = Math.round(running.value * 100);
  return (
    <div className="job">
      <div className="between hint">
        <span className="clip-text">
          {running.cancelling ? "Cancelling" : running.message}
          {timeLeft(running)}
        </span>
        <span className="mono">{percent}%</span>
      </div>
      <div className="progress" role="progressbar" aria-label={running.message} aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}>
        <i style={{ width: `${percent}%` }} />
      </div>
      <button type="button" className="button large" onClick={cancel} disabled={running.cancelling}>
        Cancel
      </button>
    </div>
  );
}

export function FailureCard({ failure, onClose }: { failure: Failure; onClose?: () => void }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => setCopied(false), [failure]);
  const copy = async () => {
    await navigator.clipboard.writeText(failure.log);
    setCopied(true);
  };
  return (
    <div className="result failed" role="alert">
      <p>{failure.message}</p>
      <div className="row">
        {failure.log && (
          <button type="button" className="button small" onClick={copy}>
            {copied ? "Copied" : "Copy log"}
          </button>
        )}
        {onClose && (
          <button type="button" className="button small" onClick={onClose}>
            Close
          </button>
        )}
      </div>
    </div>
  );
}

const fileName = (path: string) => path.split("\\").pop() ?? path;

export function JobResult({ job }: { job: JobState }) {
  if (job.failure) return <FailureCard failure={job.failure} onClose={job.clear} />;
  if (!job.output) return null;
  const { files, notes } = job.output;
  return (
    <div className="result" role="status">
      <p>
        <strong>{files.length > 1 ? `Saved ${files.length} files` : `Saved ${fileName(files[0])}`}</strong>
      </p>
      {notes.map((note) => (
        <p key={note}>{note}</p>
      ))}
      <div className="row">
        {files.length === 1 && (
          <button type="button" className="button small" onClick={() => api.open(files[0])}>
            Open
          </button>
        )}
        <button type="button" className="button small" onClick={() => api.reveal(files[0])}>
          Show in folder
        </button>
        <button type="button" className="button small" onClick={job.clear}>
          Close
        </button>
      </div>
    </div>
  );
}
