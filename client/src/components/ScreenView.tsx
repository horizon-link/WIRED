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
/** This many went in and nothing came out: the decoder doesn't work. */
const NOTHING_BACK = 45;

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

  useEffect(() => {
    let open = true;
    let decoder: VideoDecoder | null = null;
    let codec = "";
    let waiting = true;
    let failures = 0;
    let shown = 0;
    let given = 0;
    let handled = 0;
    // Once the window can't decode it, the app does.
    let byApp = typeof VideoDecoder === "undefined";
    let round = 0;

    const drop = () => {
      if (decoder && decoder.state !== "closed") decoder.close();
      decoder = null;
      waiting = true;
    };
    const start = () => {
      // What still comes from before doesn't count, its end neither.
      const now = ++round;
      const receiveNow = (message: ArrayBuffer) => {
        if (open && now === round) receive(message);
      };
      bridge.screenWatch(member, byApp, receiveNow).catch((e) => open && now === round && setProblem(errorText(e)));
    };
    const failed = () => {
      drop();
      failures += 1;
      if (!open || byApp || (shown > 0 && failures < 3)) return;
      byApp = true;
      shown = 0;
      start();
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
        if (shown === 1) {
          setPlaying(true);
          setProblem(null);
        }
        if (shown % 100 === 0) failures = 0;
      }
      frame.close();
    };

    const receive = (message: ArrayBuffer) => {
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
            decoder = new VideoDecoder({ output: show, error: failed });
            decoder.configure({ codec, optimizeForLatency: true });
          }
          waiting = false;
        }
        if (waiting || !decoder) return;
        if (decoder.decodeQueueSize > TOO_MANY) {
          waiting = true;
          return;
        }
        given += 1;
        if (shown === 0 && given > NOTHING_BACK) {
          failed();
          return;
        }
        decoder.decode(
          new EncodedVideoChunk({ type: frame.key ? "key" : "delta", timestamp: frame.at, data: frame.data }),
        );
      } catch {
        failed();
      }
    };

    start();
    return () => {
      open = false;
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
      <span className="screen-name">{name}</span>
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
