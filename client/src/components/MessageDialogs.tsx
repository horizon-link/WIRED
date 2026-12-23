import { useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { Message } from "../types";
import { Dialog } from "./Dialog";
import { MessageRow } from "./MessageList";

/** Asks before erasing one of your messages for everyone. */
export function DeleteMessageDialog({
  bridge,
  message,
  onClose,
}: {
  bridge: Bridge;
  message: Message;
  onClose: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function remove() {
    setBusy(true);
    try {
      await bridge.deleteMessage(message.id);
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <Dialog title="Delete message" onClose={onClose}>
      <div className="quoted-message">
        <MessageRow message={message} head />
      </div>
      <p className="field-hint">
        {message.files.length > 0
          ? "This erases it and its files for everyone, except copies saved elsewhere."
          : "This erases it for everyone."}
      </p>
      <p className="form-error" role="alert">
        {error}
      </p>
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="danger" onClick={remove} disabled={busy} autoFocus>
          Delete
        </button>
      </div>
    </Dialog>
  );
}
