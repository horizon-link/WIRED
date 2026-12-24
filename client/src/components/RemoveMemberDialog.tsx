import { useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { Member } from "../types";
import { Dialog } from "./Dialog";

/** Asks before taking someone out of the group. */
export function RemoveMemberDialog({
  bridge,
  member,
  onClose,
}: {
  bridge: Bridge;
  member: Member;
  onClose: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function remove() {
    setBusy(true);
    try {
      await bridge.removeMember(member.id);
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <Dialog title={`Remove ${member.name}`} onClose={onClose}>
      <p className="field-hint">
        This erases the group on their computer. Their messages stay here, and they need a new invite to come back.
      </p>
      <p className="form-error" role="alert">
        {error}
      </p>
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="danger" onClick={remove} disabled={busy} autoFocus>
          Remove
        </button>
      </div>
    </Dialog>
  );
}
