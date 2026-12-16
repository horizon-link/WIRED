import { useEffect, useRef, useState } from "react";

function clock(seconds: number): string {
  if (!Number.isFinite(seconds)) return "0:00";
  const s = Math.floor(seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rest = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${rest}` : `${m}:${rest}`;
}

/** Remembered between players, like most music apps. */
let lastVolume = 0.8;

/**
 * Play, a seek bar, time and a volume slider. Built here rather than using the
 * window's own controls, which hide the volume on some systems.
 */
export function AudioPlayer({ src, onError }: { src: string; onError: () => void }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(lastVolume);
  const [muted, setMuted] = useState(false);

  useEffect(() => {
    const el = audio.current;
    if (!el) return;
    el.volume = volume;
    el.muted = muted;
  }, [volume, muted]);

  function toggle() {
    const el = audio.current;
    if (!el) return;
    if (el.paused) {
      // Only one thing plays at a time.
      document.querySelectorAll("audio, video").forEach((other) => other !== el && (other as HTMLMediaElement).pause());
      el.play().catch(() => setPlaying(false));
    } else {
      el.pause();
    }
  }

  return (
    <div className="audio-player">
      <audio
        ref={audio}
        src={src}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
        onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => setDuration(e.currentTarget.duration)}
        onDurationChange={(e) => setDuration(e.currentTarget.duration)}
        onError={onError}
      />
      <button type="button" className="ghost audio-play" onClick={toggle} aria-label={playing ? "Pause" : "Play"}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          {playing ? <path d="M4 3h3v10H4zM9 3h3v10H9z" /> : <path d="M5 3l8 5-8 5z" />}
        </svg>
      </button>
      <input
        type="range"
        className="audio-seek"
        aria-label="Position"
        min={0}
        max={duration || 0}
        step={0.1}
        value={Math.min(time, duration || 0)}
        onChange={(e) => {
          const el = audio.current;
          if (el) el.currentTime = Number(e.target.value);
          setTime(Number(e.target.value));
        }}
      />
      <span className="audio-time">
        {clock(time)} / {clock(duration)}
      </span>
      <button
        type="button"
        className="ghost audio-mute"
        onClick={() => setMuted((m) => !m)}
        aria-label={muted ? "Unmute" : "Mute"}
        title={muted ? "Unmute" : "Mute"}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M2 6h3l4-3v10L5 10H2z" />
          {muted || volume === 0 ? (
            <path d="M11 6l4 4M15 6l-4 4" className="stroke" />
          ) : (
            <>
              <path d="M11 6.2a2.5 2.5 0 0 1 0 3.6" className="stroke" />
              {volume >= 0.5 && <path d="M12.8 4.4a5 5 0 0 1 0 7.2" className="stroke" />}
            </>
          )}
        </svg>
      </button>
      <input
        type="range"
        className="audio-volume"
        aria-label="Volume"
        min={0}
        max={1}
        step={0.01}
        value={muted ? 0 : volume}
        onChange={(e) => {
          const v = Number(e.target.value);
          lastVolume = v;
          setVolume(v);
          setMuted(v === 0);
        }}
      />
    </div>
  );
}
