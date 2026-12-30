import { useEffect, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { SoundApp } from "../types";
import { Dialog } from "./Dialog";
import { MusicIcon } from "./VoiceIcons";

/** Picks the app whose sound everyone in the call will hear. */
export function ShareSoundDialog({ bridge, onClose }: { bridge: Bridge; onClose: () => void }) {
  const [apps, setApps] = useState<SoundApp[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Apps come and go as they start and stop playing.
  useEffect(() => {
    let open = true;
    const look = () =>
      bridge
        .voiceApps()
        .then((found) => {
          if (open) setApps(found);
        })
        .catch((e) => {
          if (open) setProblem(errorText(e));
        });
    look();
    const timer = setInterval(look, 1500);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [bridge]);

  async function share(app: SoundApp) {
    setBusy(true);
    setProblem(null);
    try {
      await bridge.voiceShare(app);
      onClose();
    } catch (e) {
      setProblem(errorText(e));
      setBusy(false);
    }
  }

  return (
    <Dialog title="Share an app's sound" onClose={onClose}>
      {apps && apps.length > 0 && (
        <ul className="sound-apps">
          {apps.map((app) => (
            <li key={app.id}>
              <button type="button" className="sound-app" disabled={busy} onClick={() => share(app)}>
                <MusicIcon />
                <span className="sound-app-name">{app.name}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {apps?.length === 0 && !problem && <p>Nothing is playing. Start the music first.</p>}
      {problem && (
        <p className="form-error" role="alert">
          {problem}
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
