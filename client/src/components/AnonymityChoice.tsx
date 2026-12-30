import { useState } from "react";
import { errorText, type Bridge } from "../bridge";

/** Turning anonymity mode on and off. Only the owner sees it. */
export function AnonymityChoice({ bridge, on }: { bridge: Bridge; on: boolean }) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function change(next: boolean) {
    setError(null);
    try {
      await bridge.setAnonymous(next);
      setConfirming(false);
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <section className="settings-section" aria-labelledby="settings-anonymity">
      <h3 id="settings-anonymity">
        Anonymity mode
        {on && <span className="muted"> on</span>}
      </h3>
      {confirming ? (
        <p className="warning">
          This erases everything sent since you turned it on, files too, on everyone's computer. Copies saved elsewhere
          stay. It can't be undone.
        </p>
      ) : (
        <p className="field-hint">Everything sent while it's on is erased for everyone when you turn it off.</p>
      )}
      <div className="settings-actions">
        {confirming ? (
          <>
            <button type="button" className="ghost" onClick={() => setConfirming(false)}>
              Cancel
            </button>
            <button type="button" className="danger" onClick={() => change(false)}>
              Turn off and erase
            </button>
          </>
        ) : (
          <button type="button" className="ghost" onClick={() => (on ? setConfirming(true) : change(true))}>
            {on ? "Turn off" : "Turn on"}
          </button>
        )}
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
