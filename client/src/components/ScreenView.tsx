import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import { codecOf, parseFrame } from "../lib/h264";
import { CloseIcon, FullscreenIcon, SpeakerIcon } from "./VoiceIcons";
import { Slider } from "./Slider";

interface Props {
  bridge: Bridge;
  /** Whose screen. */
  member: string;
  name: string;
  sound: boolean;
  /** Where it goes on the call screen. Without one it's small, in the corner. */
  stage: HTMLElement | null;
  volume: number;
  muted: boolean;
  onVolume: (volume: number) => void;
  onMute: (muted: boolean) => void;
  /** Back to the call, from the small one. */
  onOpen: () => void;
  onClose: () => void;
}

/** More than this waiting to be decoded: skip to the next full picture. */
const TOO_MANY = 20;
/** Nothing came out this long (ms) after the first one went in: it doesn't work. */
const NOTHING_AFTER = 3000;

/** Who decodes the video, and with what. */
interface Way {
  /** The app, instead of this window. */
  app?: true;
  by: "GPU" | "CPU";
}

/**
 * The first one that works. WebView2 says whether it can use the graphics card.
 * WebKitGTK says yes even without one, so there the app tries it.
 */
const WAYS: Way[] = navigator.userAgent.includes("Chrome/")
  ? [{ by: "GPU" }, { by: "CPU" }, { app: true, by: "CPU" }]
  : [{ app: true, by: "GPU" }, { by: "CPU" }, { app: true, by: "CPU" }];

/** A friend's shared screen. Stays open, small, while you're in another channel. */
export function ScreenView(props: Props) {
  const { bridge, member, name, sound, stage, volume, muted, onVolume, onMute, onOpen, onClose } = props;
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  const [playing, setPlaying] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [full, setFull] = useState(false);
  const [idle, setIdle] = useState(false);
  /** What's playing, like "1920×1080, 60 FPS, GPU". */
  const [facts, setFacts] = useState("");

  useEffect(() => {
    let open = true;
    let decoder: VideoDecoder | null = null;
    let codec = "";
    let waiting = true;
    let failures = 0;
    let shown = 0;
    let handled = 0;
    let counted = 0;
    let way = 0;
    let round = 0;
    let nothing: ReturnType<typeof setTimeout> | undefined;

    const drop = () => {
      if (decoder && decoder.state !== "closed") decoder.close();
      decoder = null;
      waiting = true;
    };
    const start = () => {
      // What still comes from before doesn't count, its end neither.
      const now = ++round;
      const { app, by } = WAYS[way];
      const receiveNow = (message: ArrayBuffer) => {
        if (open && now === round) receive(message);
      };
      bridge
        .screenWatch(member, app ? (by === "GPU" ? "gpu" : "cpu") : null, receiveNow)
        .catch((e) => open && now === round && setProblem(errorText(e)));
    };
    const next = () => {
      drop();
      clearTimeout(nothing);
      nothing = undefined;
      if (way + 1 >= WAYS.length) {
        setProblem("This computer can't play the video.");
        return;
      }
      way += 1;
      failures = shown = handled = 0;
      start();
    };
    const failed = (e?: unknown) => {
      if (!open) return;
      console.warn("Couldn't decode the video:", e);
      failures += 1;
      if (shown > 0 && failures < 3) drop();
      else next();
    };
    const show = (frame: VideoFrame) => {
      const el = canvas.current;
      if (open && el) {
        if (el.width !== frame.displayWidth || el.height !== frame.displayHeight) {
          el.width = frame.displayWidth;
          el.height = frame.displayHeight;
        }
        el.getContext("2d")?.drawImage(frame, 0, 0, el.width, el.height);
        shown += 1;
        counted += 1;
        if (shown === 1) {
          clearTimeout(nothing);
          setPlaying(true);
          setProblem(null);
        }
        if (shown % 100 === 0) failures = 0;
      }
      frame.close();
    };

    const receive = (message: ArrayBuffer) => {
      if (message.byteLength === 1) {
        next();
        return;
      }
      const frame = parseFrame(message);
      if (!frame) {
        close.current();
        return;
      }
      if (frame.size) {
        try {
          show(
            new VideoFrame(frame.data, {
              format: "I420",
              codedWidth: frame.size.width,
              codedHeight: frame.size.height,
              timestamp: frame.at,
              colorSpace: { primaries: "bt709", transfer: "bt709", matrix: "bt709", fullRange: false },
            }),
          );
        } catch (e) {
          setProblem(`This computer can't show the video. (${errorText(e)})`);
        }
        handled += 1;
        bridge.screenShown(handled).catch(() => undefined);
        return;
      }
      try {
        if (frame.key) {
          const now = codecOf(frame.data) ?? codec;
          if (!decoder || now !== codec) {
            drop();
            codec = now;
            const made: VideoDecoder = new VideoDecoder({ output: show, error: (e) => decoder === made && failed(e) });
            decoder = made;
            const hardwareAcceleration = WAYS[way].by === "GPU" ? "prefer-hardware" : "no-preference";
            decoder.configure({ codec, optimizeForLatency: true, hardwareAcceleration });
          }
          waiting = false;
        }
        if (waiting || !decoder) return;
        if (decoder.decodeQueueSize > TOO_MANY) {
          waiting = true;
          return;
        }
        if (shown === 0) nothing ??= setTimeout(() => failed("nothing came out"), NOTHING_AFTER);
        decoder.decode(
          new EncodedVideoChunk({ type: frame.key ? "key" : "delta", timestamp: frame.at, data: frame.data }),
        );
      } catch (e) {
        failed(e);
      }
    };

    start();
    const count = setInterval(() => {
      const el = canvas.current;
      if (!el || !shown) return;
      // Nothing is sent while nothing moves.
      const rate = counted > 0 ? `, ${counted} FPS` : "";
      counted = 0;
      setFacts(`${el.width}×${el.height}${rate}, ${WAYS[way].by}`);
    }, 1000);
    return () => {
      open = false;
      clearInterval(count);
      clearTimeout(nothing);
      drop();
      bridge.screenUnwatch(member).catch(() => undefined);
    };
  }, [bridge, member]);

  // Follows the empty space the call screen leaves for it.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    if (!stage || full) {
      el.style.cssText = "";
      return;
    }
    const place = () => {
      const around = el.offsetParent?.getBoundingClientRect();
      const at = stage.getBoundingClientRect();
      if (!around) return;
      el.style.left = `${at.left - around.left}px`;
      el.style.top = `${at.top - around.top}px`;
      el.style.width = `${at.width}px`;
      el.style.height = `${at.height}px`;
    };
    place();
    const watch = new ResizeObserver(place);
    watch.observe(stage);
    watch.observe(document.body);
    return () => watch.disconnect();
  }, [stage, full]);

  useEffect(() => {
    if (!full) return;
    bridge.windowFullscreen(true).catch(() => undefined);
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFull(false);
    };
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("keydown", key);
      bridge.windowFullscreen(false).catch(() => undefined);
    };
  }, [bridge, full]);

  // The controls step aside after a moment without mouse or keyboard.
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const wake = () => {
    setIdle(false);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setIdle(true), 2500);
  };
  useEffect(() => {
    wake();
    return () => clearTimeout(timer.current);
  }, [playing, full, stage]);

  const place = full ? "full" : stage ? "" : "small";
  return (
    <div
      ref={box}
      className={`screen-view ${place}${idle ? " idle" : ""}`}
      onPointerMove={wake}
      onPointerLeave={(e) => (e.buttons ? wake() : setIdle(true))}
      onKeyDown={wake}
      onFocus={wake}
      onInput={wake}
      role="group"
      aria-label={`${name}'s screen`}
    >
      <canvas ref={canvas} onDoubleClick={() => setFull(!full)} onClick={() => !stage && !full && onOpen()} />
      {!playing && !problem && <p className="screen-note">Connecting to {name}'s screen…</p>}
      {problem && (
        <p className="screen-note" role="alert">
          {problem}
        </p>
      )}
      <span className="screen-name">
        {name}
        {facts && <span className="screen-stats">{facts}</span>}
      </span>
      <div className="screen-controls">
        {sound && (
          <>
            <button
              type="button"
              className="screen-button"
              aria-pressed={muted}
              onClick={() => onMute(!muted)}
              title={muted ? "Unmute" : "Mute for me"}
            >
              <SpeakerIcon off={muted} size={16} />
            </button>
            <Slider
              aria-label={`Volume of ${name}'s screen`}
              min={0}
              max={200}
              step={5}
              disabled={muted}
              value={Math.round(volume * 100)}
              onChange={(e) => onVolume(Number(e.target.value) / 100)}
            />
            <span className="screen-volume">{Math.round(volume * 100)}%</span>
          </>
        )}
        <button
          type="button"
          className="screen-button"
          onClick={() => setFull(!full)}
          title={full ? "Leave full screen" : "Full screen"}
        >
          <FullscreenIcon off={full} size={16} />
        </button>
        <button type="button" className="screen-button" onClick={onClose} title="Stop watching">
          <CloseIcon size={16} />
        </button>
      </div>
    </div>
  );
}
