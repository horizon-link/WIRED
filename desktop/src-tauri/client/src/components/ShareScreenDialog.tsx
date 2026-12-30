import { useEffect, useRef, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { ScreenOptions, ScreenPick, ScreenQuality, SoundApp } from "../types";
import { Dialog } from "./Dialog";

const HEIGHTS = [720, 1080, 1440];
const RATES = [30, 60];

// The same as last time, until WIRED is closed.
let lastQuality: ScreenQuality = { height: 1080, fps: 30 };
let lastSound = "all";

/** Picks what to share: the screen or window, its quality and its sound. */
export function ShareScreenDialog({ bridge, onClose }: { bridge: Bridge; onClose: () => void }) {
  const [options, setOptions] = useState<ScreenOptions | null>(null);
  const [apps, setApps] = useState<SoundApp[]>([]);
  const [source, setSource] = useState("");
  const [quality, setQuality] = useState(lastQuality);
  const [sound, setSound] = useState(lastSound === "all" || lastSound === "none" ? lastSound : "all");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    bridge
      .screenOptions()
      .then((found) => {
        setOptions(found);
        if (found.screens[0]) setSource(`screen:${found.screens[0].id}`);
      })
      .catch((e) => setProblem(errorText(e)));
    bridge.voiceApps().then(setApps).catch(() => undefined);
  }, [bridge]);

  // The buttons depend on the answer, so the main one gets the focus then.
  const main = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (options) main.current?.focus();
  }, [options]);

  async function share(picked: ScreenPick) {
    setBusy(true);
    setProblem(null);
    lastQuality = quality;
    lastSound = sound;
    try {
      const started = await bridge.screenStart(
        picked,
        quality,
        sound === "all" || sound === "none" ? sound : { app: sound.slice(4) },
      );
      if (started) onClose();
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const chosen = (): ScreenPick =>
    source.startsWith("window:") ? { window: source.slice(7) } : { screen: source.slice(7) };

  return (
    <Dialog title="Share your screen" onClose={onClose}>
      {options && !options.system_asks && (
        <label className="choice">
          <span>Share</span>
          <select value={source} onChange={(e) => setSource(e.target.value)}>
            {options.screens.map((s) => (
              <option key={s.id} value={`screen:${s.id}`}>
                {s.name}
              </option>
            ))}
            {options.windows.length > 0 && (
              <optgroup label="Windows">
                {options.windows.map((w) => (
                  <option key={w.id} value={`window:${w.id}`}>
                    {w.name}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
        </label>
      )}
      <div className="choice">
        <span>Resolution</span>
        <div className="segmented" role="radiogroup" aria-label="Resolution">
          {HEIGHTS.map((height) => (
            <button
              key={height}
              type="button"
              role="radio"
              aria-checked={quality.height === height}
              onClick={() => setQuality({ ...quality, height })}
            >
              {height}p
            </button>
          ))}
        </div>
      </div>
      <div className="choice">
        <span>Frames per second</span>
        <div className="segmented" role="radiogroup" aria-label="Frames per second">
          {RATES.map((fps) => (
            <button
              key={fps}
              type="button"
              role="radio"
              aria-checked={quality.fps === fps}
              onClick={() => setQuality({ ...quality, fps })}
            >
              {fps}
            </button>
          ))}
        </div>
      </div>
      <label className="choice">
        <span>Sound</span>
        <select value={sound} onChange={(e) => setSound(e.target.value)}>
          <option value="all">Everything</option>
          <option value="none">None</option>
          {apps.length > 0 && (
            <optgroup label="Only one app">
              {apps.map((a) => (
                <option key={a.id} value={`app:${a.id}`}>
                  {a.name}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </label>
      {problem && (
        <p className="form-error" role="alert">
          {problem}
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
        {options?.system_asks ? (
          <>
            <button type="button" className="ghost" disabled={busy} onClick={() => share("any_window")}>
              Choose a window
            </button>
            <button type="button" className="primary" ref={main} disabled={busy} onClick={() => share("any_screen")}>
              Choose a screen
            </button>
          </>
        ) : (
          <button type="button" className="primary" ref={main} disabled={busy || !source} onClick={() => share(chosen())}>
            Share
          </button>
        )}
      </div>
    </Dialog>
  );
}
