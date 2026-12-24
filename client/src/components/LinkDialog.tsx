import { useState } from "react";
import { Dialog } from "./Dialog";

/** Asks before a link opens in the browser. */
export function LinkDialog({
  url,
  onOpen,
  onClose,
}: {
  url: string;
  onOpen: (trustSite: boolean) => void;
  onClose: () => void;
}) {
  const [trust, setTrust] = useState(false);
  return (
    <Dialog title="Links can be dangerous" onClose={onClose}>
      <p className="link-ask">
        Are you sure you want to go to <span className="link-url">{url}</span>?
      </p>
      <label className="check">
        <input type="checkbox" checked={trust} onChange={(e) => setTrust(e.target.checked)} />
        <span>
          Don't ask again for <span className="link-url">{new URL(url).origin}</span>
        </span>
      </label>
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="primary" onClick={() => onOpen(trust)} data-focus>
          Continue
        </button>
      </div>
    </Dialog>
  );
}
