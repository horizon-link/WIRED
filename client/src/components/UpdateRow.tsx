import { useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { UpdateInfo } from "../types";

const RELEASES = "https://github.com/horizon-link/WIRED/releases";

/** "Version X is available", an Update button and a link to the release. */
export function UpdateRow({ bridge, update }: { bridge: Bridge; update: UpdateInfo }) {
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function install() {
    setInstalling(true);
    setError(null);
    try {
      await bridge.installUpdate(); // on success the app closes and reopens
    } catch (err) {
      setError(errorText(err));
      setInstalling(false);
    }
  }

  return (
    <>
      <div className="update-row">
        <p>Version {update.latest} is available.</p>
        {update.can_install && (
          <button type="button" className="primary" onClick={install} disabled={installing}>
            {installing ? "Updating…" : "Update"}
          </button>
        )}
        <a href={`${RELEASES}/tag/v${update.latest}`} target="_blank" rel="noopener noreferrer">
          See what's new
        </a>
      </div>
      {!update.can_install && update.reason && <p className="field-hint">{update.reason}</p>}
      {installing && <p className="field-hint">WIRED will restart in a moment.</p>}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
