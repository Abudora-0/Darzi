import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { CommitField, Select, Toggle } from "../components/controls";
import { Back, Cross, Forward, Loud, Muted, NextKey, Pause, Picture, Play, PreviousKey, Redo, Swap, Undo } from "../components/icons";
import { FailureCard, JobProgress, JobResult, useJob } from "../components/job";
import { GifFields } from "../components/options";
import { Finders } from "../components/Finders";
import { Timeline, type Mark } from "../components/Timeline";
import { api, asFailure, startJob, type CutMode, type CutPlan, type Failure, type Media, type Segment } from "../lib/api";
import { about, clock, codec, fps, mark as markText, parseTime, short } from "../lib/format";
import { useHistory } from "../lib/history";
import { forgetVideo, recallCuts, recentVideos, rememberCuts, rememberVideo } from "../lib/remember";
import { belongsToControl, useRemembered, useShared, type ScreenProps } from "../lib/shared";

const VIDEO_TYPES = ["mp4", "mkv", "mov", "avi", "webm", "m4v", "ts", "mts", "m2ts", "flv", "wmv", "mpg", "mpeg", "3gp"];

const FORMATS = [
  { value: "mp4", label: "MP4 (same codec as source)" },
  { value: "mkv", label: "MKV" },
  { value: "mov", label: "MOV" },
  { value: "gif", label: "GIF (no sound)" },
  { value: "mp3", label: "Sound only, MP3" },
  { value: "m4a", label: "Sound only, M4A" },
  { value: "wav", label: "Sound only, WAV" },
  { value: "flac", label: "Sound only, FLAC" },
];
const SOUNDS = ["mp3", "m4a", "wav", "flac"];
const SPEEDS = [1, 1.5, 2, 0.5];
const GIF_LIMIT = 120;

let nextId = 1;
const toMarks = (segments: Segment[]): Mark[] => segments.map(({ start, end }) => ({ id: nextId++, start, end }));

export function Cut({ active, incoming, setChip }: ScreenProps) {
  const { settings, send } = useShared();
  const [media, setMedia] = useState<Media | null>(null);
  const [keys, setKeys] = useState<number[]>([]);
  const [opening, setOpening] = useState(false);
  const [openFailure, setOpenFailure] = useState<Failure | null>(null);
  const [preview, setPreview] = useState<{ url: string } | { value: number } | { failed: Failure } | null>(null);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [encode, setEncode] = useState(false);
  const { value: marks, change: setMarks, undo, redo, reset: resetMarks, canUndo, canRedo } = useHistory<Mark[]>([]);
  /** Where the present segments came from, when the user did not set them by hand. */
  const [origin, setOrigin] = useState<{ text: string; marks: Mark[] } | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [pendingIn, setPendingIn] = useState<number | null>(null);
  const [tip, setTip] = useState("");
  const [snap, setSnap] = useRemembered("cut.snap", true);
  const [mode, setMode] = useRemembered<CutMode>("cut.mode", "fast");
  const [wantedFormat, setFormat] = useRemembered("cut.format", "mp4");
  // A silent video cannot be saved as sound, whatever the last one was saved as.
  const format = media && !media.audio && SOUNDS.includes(wantedFormat) ? "mp4" : wantedFormat;
  const [muted, setMuted] = useRemembered("cut.muted", false);
  const [speed, setSpeed] = useState(1);
  const [recent, setRecent] = useState(recentVideos);
  const [gif, setGif] = useRemembered("cut.gif", { width: 480, fps: 15 });
  const [joined, setJoined] = useState(false);
  const [plans, setPlans] = useState<CutPlan[]>([]);
  const video = useRef<HTMLVideoElement>(null);
  /** True while playback skips everything that is not kept. */
  const onlyKept = useRef(false);
  const opened = useRef(0);
  const job = useJob();
  const clearJob = job.clear;
  const frameJob = useJob();
  const { start: startFrame, clear: clearFrame, output: savedFrame } = frameJob;

  const duration = media?.duration ?? 0;
  const rate = media?.video?.fps || 30;
  const frame = 1 / rate;

  const load = useCallback(
    async (path: string) => {
      const turn = ++opened.current;
      setOpening(true);
      setOpenFailure(null);
      clearJob();
      clearFrame();
      try {
        const clip = await api.openClip(path);
        // A video dropped in the meantime wins.
        if (turn !== opened.current) return;
        setMedia(clip.media);
        setKeys(clip.keys);
        setEncode(false);
        const known = toMarks(recallCuts(clip.media));
        resetMarks(known);
        setOrigin(known.length ? { text: known.length === 1 ? "Your segment from last time is back." : `Your ${known.length} segments from last time are back.`, marks: known } : null);
        setSelected(null);
        setPendingIn(null);
        setTime(0);
        setPlaying(false);
        rememberVideo(clip.media);
      } catch (error) {
        if (turn !== opened.current) return;
        setOpenFailure(asFailure(error));
        forgetVideo(path);
        setRecent(recentVideos());
      } finally {
        if (turn === opened.current) setOpening(false);
      }
    },
    [clearJob, clearFrame, resetMarks],
  );

  useEffect(() => {
    if (!incoming?.paths[0]) return;
    void load(incoming.paths[0]);
    if (incoming.paths.length > 1) setTip("Cut opens one video at a time. Join takes them all.");
  }, [incoming, load]);
  useEffect(() => {
    if (!tip) return;
    const timer = setTimeout(() => setTip(""), 5000);
    return () => clearTimeout(timer);
  }, [tip]);
  useEffect(() => setChip(media?.name ?? "No video open"), [media, setChip]);

  useEffect(() => {
    if (media) rememberCuts(media, marks);
  }, [media, marks]);

  const saveFrame = useCallback(() => {
    if (!media) return;
    video.current?.pause();
    // The player knows best which frame is on screen.
    const at = video.current?.currentTime ?? time + frame * 0.3;
    void startFrame({ kind: "frame", path: media.path, time: at, outputDir: settings.outputDir });
  }, [media, time, frame, startFrame, settings.outputDir]);
  useEffect(() => {
    if (!savedFrame) return;
    const timer = setTimeout(clearFrame, 8000);
    return () => clearTimeout(timer);
  }, [savedFrame, clearFrame]);

  // The preview may need a remux or a small copy. Exports always read the original.
  useEffect(() => {
    if (!media) return;
    setPreview({ value: 0 });
    let live = true;
    const run = startJob({ kind: "preview", path: media.path, encode }, (value) => live && setPreview({ value }));
    run.done.then(
      (output) => live && setPreview({ url: convertFileSrc(output.files[0]) }),
      (error) => live && setPreview({ failed: asFailure(error) }),
    );
    return () => {
      live = false;
      void run.cancel();
    };
  }, [media, encode]);

  useEffect(() => {
    if (!active) video.current?.pause();
  }, [active]);

  useEffect(() => {
    if (!playing) return;
    let request = 0;
    const tick = () => {
      const player = video.current;
      if (player && onlyKept.current) {
        const at = player.currentTime;
        if (!marks.some((m) => at >= m.start - frame && at < m.end - frame / 2)) {
          const next = marks.find((m) => m.start > at);
          if (next) player.currentTime = next.start + frame * 0.3;
          else player.pause();
        }
      }
      if (player) setTime(player.currentTime);
      request = requestAnimationFrame(tick);
    };
    request = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(request);
  }, [playing, marks, frame]);

  const seek = useCallback(
    (to: number) => {
      const next = Math.max(0, Math.min(Math.max(0, duration - frame), to));
      setTime(next);
      // Aim inside the frame: its exact start can show the one before it.
      if (video.current) video.current.currentTime = next + frame * 0.3;
    },
    [duration, frame],
  );
  const step = useCallback(
    (frames: number) => {
      video.current?.pause();
      seek((Math.round(time * rate) + frames) / rate);
    },
    [seek, time, rate],
  );
  const previousKey = useMemo(() => keys.findLast((k) => k <= time + frame / 2) ?? 0, [keys, time, frame]);
  const jumpKey = useCallback(
    (direction: 1 | -1) => {
      const target = direction > 0 ? keys.find((k) => k > time + frame / 2) : keys.findLast((k) => k < time - frame / 2);
      if (target !== undefined) seek(target);
    },
    [keys, seek, time, frame],
  );
  const togglePlay = useCallback(() => {
    const player = video.current;
    if (!player) return;
    onlyKept.current = false;
    if (player.paused) void player.play();
    else player.pause();
  }, []);
  const playKept = useCallback(() => {
    const player = video.current;
    if (!player) return;
    if (!marks.length) return setTip("Mark a part to keep first.");
    if (onlyKept.current && !player.paused) return player.pause();
    onlyKept.current = true;
    const at = player.currentTime;
    if (!marks.some((m) => m.end - frame > at)) player.currentTime = marks[0].start + frame * 0.3;
    void player.play();
  }, [marks, frame]);

  const toKey = useCallback(
    (at: number) => {
      if (!snap || !keys.length) return at;
      return keys.reduce((best, key) => (Math.abs(key - at) < Math.abs(best - at) ? key : best), keys[0]);
    },
    [snap, keys],
  );
  const setEdge = useCallback(
    (id: number, edge: "start" | "end", at: number) =>
      setMarks((old) => {
        const mark = old.find((m) => m.id === id);
        if (!mark) return old;
        const to = edge === "start" ? Math.max(0, Math.min(at, mark.end - frame)) : Math.min(duration, Math.max(at, mark.start + frame));
        if (to === mark[edge]) return old;
        return old.map((m) => (m === mark ? { ...m, [edge]: to } : m)).sort((a, b) => a.start - b.start);
      }, `${id} ${edge}`),
    [duration, frame, setMarks],
  );
  const add = useCallback((start: number, end: number) => {
    const id = nextId++;
    setMarks((old) => [...old, { id, start, end }].sort((a, b) => a.start - b.start));
    setSelected(id);
    setPendingIn(null);
  }, [setMarks]);

  const setIn = useCallback(() => {
    const at = toKey(time);
    const current = marks.find((m) => m.id === selected);
    if (current && at > current.start - frame && at < current.end) setEdge(current.id, "start", at);
    else setPendingIn(at);
  }, [toKey, time, marks, selected, setEdge, frame]);

  const setOut = useCallback(() => {
    const current = marks.find((m) => m.id === selected);
    if (pendingIn !== null && time > pendingIn) add(pendingIn, time);
    else if (current && time > current.start) setEdge(current.id, "end", time);
    else if (!marks.length && time > 0) add(0, time);
    else setTip(pendingIn === null ? "Press I where the next part starts, then O where it ends." : "Move past the start first, then press O.");
  }, [marks, selected, pendingIn, time, add, setEdge]);

  const split = useCallback(() => {
    const at = toKey(time);
    const inside = marks.find((m) => at > m.start && at < m.end);
    const id = nextId++;
    if (inside) {
      setMarks((old) => old.flatMap((m) => (m.id === inside.id ? [{ ...m, end: at }, { id, start: at, end: m.end }] : [m])));
      setSelected(id);
    } else if (!marks.length && at > 0 && at < duration) {
      const second = nextId++;
      setMarks(() => [
        { id, start: 0, end: at },
        { id: second, start: at, end: duration },
      ]);
    } else {
      setTip(snap && at !== time ? "The nearest keyframe is not inside a kept part. Turn snapping off to split right here." : "Move the playhead into a kept part to split it.");
    }
  }, [toKey, time, marks, duration, snap, setMarks]);

  /** Keeps what was left out and drops what was kept. */
  const swap = useCallback(() => {
    const edges = [0, ...marks.flatMap((m) => [m.start, m.end]), duration];
    const gaps: Segment[] = [];
    let end = 0;
    for (let i = 0; i < edges.length; i += 2) {
      end = Math.max(end, edges[i]);
      if (edges[i + 1] - end >= frame) gaps.push({ start: end, end: edges[i + 1] });
    }
    if (!gaps.length) return setTip("The segments cover the whole video, so nothing would be left.");
    const next = toMarks(gaps);
    setMarks(() => next);
    setSelected(null);
  }, [marks, duration, frame, setMarks]);

  const remove = useCallback((id: number) => setMarks((old) => (old.some((m) => m.id === id) ? old.filter((m) => m.id !== id) : old)), [setMarks]);

  const keepSound = (parts: Segment[], gap: number) => {
    const kept = parts.reduce((sum, p) => sum + p.end - p.start, 0);
    if (duration - kept < 0.1) return setOrigin({ text: `No pause longer than ${gap} s was found. Your segments are unchanged.`, marks });
    const next = toMarks(parts);
    setMarks(() => next);
    setSelected(null);
    // A fast cut would start at the keyframe before each part and bring the silence back.
    setMode("precise");
    setJoined(next.length > 1);
    setOrigin({ text: `Marked ${next.length} ${next.length === 1 ? "part" : "parts"} with sound and skipped ${short(duration - kept)} of silence. Precise mode is on, so the pauses stay out.`, marks: next });
  };

  const keepScenes = (parts: Segment[]) => {
    if (parts.length < 2) return setOrigin({ text: "No scene change was found. Try the Small setting.", marks });
    const next = toMarks(parts);
    setMarks(() => next);
    setSelected(null);
    // A fast cut would start each scene with the end of the one before.
    setMode("precise");
    setJoined(false);
    setOrigin({ text: `Marked ${next.length} scenes. Remove the ones you do not want. Precise mode is on, so each starts on its first frame.`, marks: next });
  };

  useEffect(() => {
    if (video.current) video.current.playbackRate = speed;
  }, [speed, preview]);

  useEffect(() => {
    if (!active || !media) return;
    const onKey = (event: KeyboardEvent) => {
      if (belongsToControl(event) || event.altKey || event.metaKey) return;
      if (event.ctrlKey) {
        const key = event.key.toLowerCase();
        if (key !== "z" && key !== "y") return;
        event.preventDefault();
        return key === "y" || event.shiftKey ? redo() : undo();
      }
      const actions: Record<string, () => void> = {
        i: setIn,
        o: setOut,
        s: split,
        p: playKept,
        f: saveFrame,
        " ": togglePlay,
        k: togglePlay,
        j: () => seek(time - 5),
        l: () => seek(time + 5),
        m: () => setMuted((old) => !old),
        arrowleft: () => (event.shiftKey ? jumpKey(-1) : step(-1)),
        arrowright: () => (event.shiftKey ? jumpKey(1) : step(1)),
        home: () => seek(0),
        end: () => seek(duration),
        delete: () => selected !== null && remove(selected),
      };
      const action = actions[event.key.toLowerCase()];
      if (!action) return;
      event.preventDefault();
      action();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, media, setIn, setOut, split, togglePlay, playKept, saveFrame, jumpKey, step, seek, time, duration, selected, remove, undo, redo, setMuted]);

  // Ask the engine what each cut will really do, so the numbers match the export.
  useEffect(() => {
    if (!media || !marks.length) return setPlans([]);
    let live = true;
    const timer = setTimeout(() => {
      api.cutPlan(media.path, marks.map(({ start, end }) => ({ start, end })), mode).then((p) => live && setPlans(p), () => undefined);
    }, 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [media, marks, mode]);

  const browse = async () => {
    const path = await open({ filters: [{ name: "Video", extensions: VIDEO_TYPES }] });
    if (path) void load(path);
  };
  const run = (asOne: boolean) =>
    job.start({
      kind: "cut",
      path: media!.path,
      segments: marks.map(({ start, end }) => ({ start, end })),
      mode,
      format,
      gif,
      joined: asOne,
      outputDir: settings.outputDir,
    });
  const sendToJoin = async () => {
    const output = await run(false);
    if (output) send("join", output.files);
  };

  if (!media) {
    return (
      <div className="drop grow">
        <span className="display">{opening ? "Reading the video" : "Drop a video to cut"}</span>
        <span>MKV, MP4, MOV, AVI, WebM and more</span>
        <button type="button" className="button" onClick={browse} disabled={opening}>
          Open a video
        </button>
        {recent.length > 0 && !opening && (
          <div className="recent-videos">
            <span className="label">Opened last</span>
            {recent.map((item) => (
              <button key={item.path} type="button" onClick={() => load(item.path)} title={item.path}>
                <span className="clip-text">{item.name}</span>
                <span className="mono">{short(item.duration)}</span>
              </button>
            ))}
          </div>
        )}
        {openFailure && <FailureCard failure={openFailure} onClose={() => setOpenFailure(null)} />}
      </div>
    );
  }

  const details = media.video!;
  const total = marks.reduce((sum, m) => sum + m.end - m.start, 0);
  const encoded = plans.reduce((sum, p) => sum + p.encoded, 0);
  const isGif = format === "gif";
  const isSound = SOUNDS.includes(format);
  const formats = media.audio ? FORMATS : FORMATS.filter((f) => !SOUNDS.includes(f.value));
  const longest = joined && marks.length > 1 ? total : Math.max(0, ...marks.map((m) => m.end - m.start));
  const tooLong = isGif && longest > GIF_LIMIT;
  const estimate = isSound ? 1 + total / 60 : isGif ? 1 + (total * details.width * details.height * rate) / 1e8 : mode === "fast" ? 1 + (media.size * (total / duration)) / 150e6 : 2 + encoded * ((details.width * details.height * rate) / 1.2e8) + marks.length;
  const busy = job.running !== null;

  return (
    <>
      <div className="cut-main">
        <div className="stage on-dark">
          {preview && "url" in preview ? (
            <video
              ref={video}
              src={preview.url}
              preload="auto"
              muted={muted}
              onPlay={() => setPlaying(true)}
              onPause={() => {
                onlyKept.current = false;
                setPlaying(false);
              }}
              onLoadedData={(event) => (event.currentTarget.currentTime = time)}
              onClick={togglePlay}
              onError={() => (encode ? setPreview({ failed: { message: "The preview cannot play this video. Cutting still works.", log: "", cancelled: false } }) : setEncode(true))}
            />
          ) : preview && "failed" in preview ? (
            <FailureCard failure={preview.failed} />
          ) : (
            <span className="stage-wait">
              Preparing a preview {preview && "value" in preview && preview.value > 0 && <span className="mono">{Math.round(preview.value * 100)}%</span>}
            </span>
          )}
          <span className="mono stage-spec">
            {details.width}x{details.height} · {fps(details.fps)} fps · {codec(details.codec)}
            {media.audio ? ` · ${codec(media.audio.codec)}` : " · no sound"}
          </span>
          <div className="stage-frame">
            {media.audio && (
              <button type="button" aria-label={muted ? "Sound on" : "Mute the preview"} title={`${muted ? "Sound on" : "Mute the preview"} (M). Exports keep their sound.`} onClick={() => setMuted(!muted)}>
                {muted ? <Muted /> : <Loud />}
              </button>
            )}
            <button type="button" className="mono" aria-label={`Preview speed ${speed}x`} title="Speed of the preview. Exports are not changed." onClick={() => setSpeed(SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.length])}>
              {speed}x
            </button>
            {savedFrame && (
              <button type="button" className="clip-text" onClick={() => api.reveal(savedFrame.files[0])} title={savedFrame.files[0]}>
                Saved. Show in folder
              </button>
            )}
            <button type="button" onClick={saveFrame} disabled={frameJob.running !== null} title="Save this frame as a PNG (F)">
              <Picture />
              {frameJob.running ? "Saving" : "Save frame"}
            </button>
          </div>
          <span className="stage-tip" role="status">
            {tip || (pendingIn !== null && `In at ${markText(pendingIn)}. Move on and press O.`)}
          </span>
          <div className="stage-time">
            <span className="mono now">{clock(time)}</span>
            <span className="mono">of {clock(duration).slice(0, 8)}</span>
          </div>
          <div className="stage-key mono">
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
              <path d="M5 0l5 5-5 5-5-5z" fill="currentColor" />
            </svg>
            keyframe {clock(previousKey)}
          </div>
        </div>

        <div className="transport">
          <button type="button" className="button round" aria-label="Previous keyframe" title="Previous keyframe (Shift + Left)" onClick={() => jumpKey(-1)}>
            <PreviousKey />
          </button>
          <button type="button" className="button round" aria-label="Previous frame" title="Previous frame (Left)" onClick={() => step(-1)}>
            <Back />
          </button>
          <button type="button" className="button round main" aria-label={playing ? "Pause" : "Play"} title="Play or pause (Space)" onClick={togglePlay}>
            {playing ? <Pause /> : <Play />}
          </button>
          <button type="button" className="button round" aria-label="Next frame" title="Next frame (Right)" onClick={() => step(1)}>
            <Forward />
          </button>
          <button type="button" className="button round" aria-label="Next keyframe" title="Next keyframe (Shift + Right)" onClick={() => jumpKey(1)}>
            <NextKey />
          </button>
          <span className="divider" />
          <button type="button" className="button" onClick={setIn}>
            Set in <span className="key">I</span>
          </button>
          <button type="button" className="button" onClick={setOut}>
            Set out <span className="key">O</span>
          </button>
          <button type="button" className="button" onClick={split}>
            Split here <span className="key">S</span>
          </button>
          <button type="button" className="button" title="Plays the kept parts one after another" onClick={playKept}>
            Play kept <span className="key">P</span>
          </button>
          <span className="grow" />
          <span className="hint snap-text">
            Snap <span>to keyframes</span>
          </span>
          <Toggle label="Snap to keyframes" on={snap} onChange={setSnap} />
        </div>

        <Timeline
          active={active}
          path={media.path}
          duration={duration}
          fps={rate}
          keys={keys}
          chapters={media.chapters}
          time={time}
          marks={marks}
          selected={selected}
          onSeek={seek}
          onSelect={setSelected}
          onEdge={(id, edge, at) => setEdge(id, edge, edge === "start" ? toKey(at) : at)}
        />
      </div>

      <aside className="panel side">
        <div className="side-body">
          <div className="stack" role="radiogroup" aria-label="Cut mode">
            <span className="label">Cut mode</span>
            <ModeCard
              on={mode === "fast"}
              onPick={() => setMode("fast")}
              name="Fast"
              tag="INSTANT"
              text="Copies the stream. Each start moves back to the previous keyframe, no quality loss."
              disabled={busy || isGif || isSound}
            />
            <ModeCard
              on={mode === "precise"}
              onPick={() => setMode("precise")}
              name="Precise"
              tag="FRAME-EXACT"
              text="Re-encodes only the few frames at each edge. The rest is copied."
              disabled={busy || isGif || isSound}
            />
          </div>

          <div className="stack">
            <div className="between">
              <span className="label">Segments</span>
              <span className="hint segments-total">
                total {short(total)}
                <button type="button" className="icon-button" aria-label="Keep the other parts instead" title="Swap: keep the other parts instead" disabled={!marks.length || busy} onClick={swap}>
                  <Swap />
                </button>
                <button type="button" className="icon-button" aria-label="Undo" title="Undo (Ctrl + Z)" disabled={!canUndo || busy} onClick={undo}>
                  <Undo />
                </button>
                <button type="button" className="icon-button" aria-label="Redo" title="Redo (Ctrl + Y)" disabled={!canRedo || busy} onClick={redo}>
                  <Redo />
                </button>
              </span>
            </div>
            {origin?.marks === marks && (
              <span className="hint" role="status">
                {origin.text}
              </span>
            )}
            {marks.map((m, i) => (
              <SegmentRow
                key={m.id}
                index={i}
                mark={m}
                selected={m.id === selected}
                disabled={busy}
                onSelect={() => {
                  setSelected(m.id);
                  seek(m.start);
                }}
                onEdge={(edge, at) => setEdge(m.id, edge, at)}
                onRemove={() => remove(m.id)}
              />
            ))}
            <button type="button" className="button dashed" disabled={busy} onClick={() => add(toKey(time), Math.min(duration, toKey(time) + 5))}>
              + Add segment at playhead
            </button>
            <Finders path={media.path} sound={media.audio !== null} disabled={busy} onSound={keepSound} onScenes={keepScenes} />
          </div>

          <div className="stack">
            <span className="label">Output</span>
            <Select label="Container" value={format} options={formats} onChange={setFormat} disabled={busy} />
            <label className="check">
              <input type="checkbox" checked={joined} disabled={busy || marks.length < 2} onChange={(event) => setJoined(event.target.checked)} />
              Join kept segments into one file
            </label>
          </div>
          {isGif && <GifFields value={gif} onChange={setGif} disabled={busy} />}

          {isSound && <span className="hint">Only the sound is saved, cut exactly on your marks.</span>}
          {plans.length > 0 && !isGif && !isSound && (
            <div className="note">
              <strong>What this does to your marks</strong>
              <ShiftNote mode={mode} plans={plans} />
            </div>
          )}
        </div>
        <div className="side-foot">
          <JobResult job={job} />
          {job.running ? (
            <JobProgress running={job.running} cancel={job.cancel} />
          ) : (
            <>
              <span className="hint">
                {tooLong ? "A GIF can be up to 2 minutes long. Shorten the segment or pick MP4." : marks.length ? `Estimated time: ${about(estimate)}` : "Mark a part to keep with I and O, or split with S."}
              </span>
              <button type="button" className="button primary" disabled={!marks.length || tooLong} onClick={() => run(joined)}>
                Export {marks.length || ""} {marks.length === 1 ? "segment" : "segments"}
              </button>
              <div className="row">
                <button type="button" className="button large grow" disabled={!marks.length || isGif || isSound} onClick={sendToJoin} title="Exports the segments, then opens them in Join">
                  Send to Join
                </button>
                <button type="button" className="button large" onClick={browse}>
                  Open
                </button>
              </div>
            </>
          )}
          {openFailure && <FailureCard failure={openFailure} onClose={() => setOpenFailure(null)} />}
          {frameJob.failure && <FailureCard failure={frameJob.failure} onClose={clearFrame} />}
        </div>
      </aside>
    </>
  );
}

function ModeCard(props: { on: boolean; onPick: () => void; name: string; tag: string; text: string; disabled: boolean }) {
  return (
    <button type="button" role="radio" aria-checked={props.on} className="mode" onClick={props.onPick} disabled={props.disabled}>
      <span className="between">
        <strong>{props.name}</strong>
        <span className="mono">{props.tag}</span>
      </span>
      <span>{props.text}</span>
    </button>
  );
}

function SegmentRow(props: {
  index: number;
  mark: Mark;
  selected: boolean;
  disabled: boolean;
  onSelect: () => void;
  onEdge: (edge: "start" | "end", at: number) => void;
  onRemove: () => void;
}) {
  const { index, mark, selected, disabled, onSelect, onEdge, onRemove } = props;
  const commit = (edge: "start" | "end") => (text: string) => {
    const at = parseTime(text);
    if (at !== null) onEdge(edge, at);
    return at !== null;
  };
  const number = String(index + 1).padStart(2, "0");
  return (
    <div className={selected ? "segment selected" : "segment"}>
      <button type="button" className="number mono" onClick={onSelect} aria-label={`Go to segment ${number}`}>
        {number}
      </button>
      <CommitField className="time" label={`Start of segment ${number}`} value={markText(mark.start)} onCommit={commit("start")} disabled={disabled} />
      <span aria-hidden="true">-</span>
      <CommitField className="time" label={`End of segment ${number}`} value={markText(mark.end)} onCommit={commit("end")} disabled={disabled} />
      <span className="mono length">{(mark.end - mark.start).toFixed(1)}s</span>
      <button type="button" className="icon-button" aria-label={`Remove segment ${number}`} onClick={onRemove} disabled={disabled}>
        <Cross />
      </button>
    </div>
  );
}

function ShiftNote({ mode, plans }: { mode: CutMode; plans: CutPlan[] }) {
  if (mode === "precise") {
    const encoded = plans.reduce((sum, p) => sum + p.encoded, 0);
    const reason = plans.find((p) => p.whole)?.reason;
    return (
      <span>
        Every cut lands exactly on your marks. {encoded.toFixed(1)} s of video is re-encoded
        {reason ? `, because ${reason}.` : ", the rest is copied."}
      </span>
    );
  }
  const moved = plans.map((plan, i) => ({ plan, i })).filter(({ plan }) => plan.shift > 0.001);
  if (!moved.length) return <span>Every start is already on a keyframe. Nothing moves.</span>;
  return (
    <>
      {moved.map(({ plan, i }) => (
        <span key={i}>
          Segment {String(i + 1).padStart(2, "0")} starts at the keyframe at {markText(plan.start)}, {plan.shift.toFixed(2)} s before your mark.
        </span>
      ))}
    </>
  );
}
