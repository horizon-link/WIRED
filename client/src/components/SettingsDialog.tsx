import { useEffect, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { AppInfo, UpdateInfo } from "../types";
import { Dialog } from "./Dialog";

type Phase = "idle" | "checking" | "installing";

interface Props {
  bridge: Bridge;
  /** A newer version found by the startup check, if any. */
  known: UpdateInfo | null;
  onBackup: () => void;
  onClose: () => void;
}

export function SettingsDialog({ bridge, known, onBackup, onClose }: Props) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(known);
  const [phase, setPhase] = useState<Phase>("idle");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    bridge.appInfo().then((i) => {
      setInfo(i);
      setUpdate((u) => u ?? i.last_check);
    });
  }, [bridge]);

  async function check() {
    setPhase("checking");
    setError(null);
    try {
      setUpdate(await bridge.checkUpdate());
    } catch (err) {
      setError(errorText(err));
    } finally {
      setPhase("idle");
    }
  }

  async function install() {
    setPhase("installing");
    setError(null);
    try {
      await bridge.installUpdate(); // on success the app closes and reopens
    } catch (err) {
      setError(errorText(err));
      setPhase("idle");
    }
  }

  async function toggleCheck(enabled: boolean) {
    setInfo((i) => (i ? { ...i, check_on_start: enabled } : i));
    await bridge.setCheckOnStart(enabled).catch((err) => setError(errorText(err)));
  }

  const current = info?.version ?? update?.current;
  const canInstall = update?.available && update.can_install;

  let latestText = "Not checked yet";
  if (phase === "checking") latestText = "Checking…";
  else if (update?.latest) latestText = update.available ? `${update.latest} (new)` : `${update.latest}, you're up to date`;
  else if (update?.reason) latestText = "Couldn't check";

  return (
    <Dialog title="Settings" onClose={onClose}>
      <section className="settings-section" aria-labelledby="settings-version">
        <h3 id="settings-version">Version</h3>
        <dl className="versions">
          <dt>This copy</dt>
          <dd>{current ? `v${current}` : "…"}</dd>
          <dt>Newest</dt>
          <dd className={update?.available ? "new" : undefined}>{latestText}</dd>
        </dl>

        {update?.available && update.notes && <p className="release-notes">{update.notes}</p>}
        {update?.reason && !update.latest && <p className="field-hint">{update.reason}</p>}
        {update?.available && !update.can_install && update.reason && <p className="field-hint">{update.reason}</p>}

        <div className="settings-actions">
          <button type="button" className="ghost" onClick={check} disabled={phase !== "idle"}>
            {phase === "checking" ? "Checking…" : "Check for updates"}
          </button>
          {canInstall && (
            <button type="button" className="primary" onClick={install} disabled={phase !== "idle"}>
              {phase === "installing" ? "Updating… WIRED will restart" : `Update to v${update.latest}`}
            </button>
          )}
        </div>

        <label className="check">
          <input
            type="checkbox"
            checked={info?.check_on_start ?? true}
            onChange={(e) => toggleCheck(e.target.checked)}
            disabled={!info}
          />
          Check for updates when WIRED starts
        </label>
        <p className="field-hint">
          WIRED never updates without asking. Every update is checked for damage before it's
          installed.
        </p>
      </section>

      <section className="settings-section" aria-labelledby="settings-key">
        <h3 id="settings-key">Your key</h3>
        <p className="field-hint">Save it somewhere safe to move WIRED to a new computer.</p>
        <div className="settings-actions">
          <button type="button" className="ghost" onClick={onBackup}>
            Back up key
          </button>
        </div>
      </section>

      <p className="form-error" role="alert">
        {error}
      </p>
      <div className="dialog-actions">
        <button type="button" className="primary" onClick={onClose}>
          Done
        </button>
      </div>
    </Dialog>
  );
}
