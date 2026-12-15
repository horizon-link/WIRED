import { useEffect, useState, type FormEvent } from "react";
import { errorText, type Bridge } from "../bridge";
import type { Channel } from "../types";
import { Dialog } from "./Dialog";

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

export function NewChannelDialog({
  bridge,
  onCreated,
  onClose,
}: {
  bridge: Bridge;
  onCreated: (channel: Channel) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onCreated(await bridge.createChannel(name));
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <Dialog title="New channel" onClose={onClose}>
      <form onSubmit={submit} className="dialog-form">
        <label>
          Name
          <input
            value={name}
            onChange={(e) => setName(e.target.value.toLowerCase().replace(/\s+/g, "-"))}
            maxLength={32}
            placeholder="music"
            autoFocus
            required
          />
          <span className="field-hint">Lowercase letters, numbers and dashes.</span>
        </label>
        <p className="form-error" role="alert">
          {error}
        </p>
        <div className="dialog-actions">
          <button type="button" className="ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={busy}>
            Create channel
          </button>
        </div>
      </form>
    </Dialog>
  );
}

export function InviteDialog({ bridge, onClose }: { bridge: Bridge; onClose: () => void }) {
  const [invite, setInvite] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [round, setRound] = useState(0);

  useEffect(() => {
    let live = true;
    setInvite(null);
    setCopied(false);
    bridge
      .createInvite(72)
      .then((text) => live && setInvite(text))
      .catch((err) => live && setError(errorText(err)));
    return () => {
      live = false;
    };
  }, [bridge, round]);

  return (
    <Dialog title="Invite someone" onClose={onClose}>
      <p>
        Send this to one person. It works once and expires in 3 days. They can finish joining when you're both online.
      </p>
      <textarea className="invite-code" readOnly value={invite ?? "Making an invite…"} rows={4} onFocus={(e) => e.target.select()} />
      <p className="form-error" role="alert">
        {error}
      </p>
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={() => setRound((r) => r + 1)}>
          Make another
        </button>
        <button
          type="button"
          className="primary"
          disabled={!invite}
          onClick={async () => {
            if (invite && (await copy(invite))) setCopied(true);
            else setError("Copying isn't allowed here. Select the invite and copy it by hand.");
          }}
        >
          {copied ? "Copied" : "Copy invite"}
        </button>
      </div>
    </Dialog>
  );
}

export function BackupDialog({ bridge, onClose }: { bridge: Bridge; onClose: () => void }) {
  const [key, setKey] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    bridge.exportIdentity().then(setKey);
  }, [bridge]);

  return (
    <Dialog title="Back up your key" onClose={onClose}>
      <p>
        This key is who you are in WIRED. There's no server and no password reset, so if this computer is lost, the key
        is the only way back in. Keep it somewhere safe, like a password manager.
      </p>
      <p className="warning">Anyone with this key can read your groups and write as you. Never send it to anyone.</p>
      <textarea
        className="invite-code"
        readOnly
        rows={3}
        value={shown ? (key ?? "") : "•".repeat(48)}
        onFocus={(e) => shown && e.target.select()}
      />
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={() => setShown((s) => !s)}>
          {shown ? "Hide" : "Show key"}
        </button>
        <button
          type="button"
          className="primary"
          disabled={!key}
          onClick={async () => key && (await copy(key)) && setCopied(true)}
        >
          {copied ? "Copied" : "Copy key"}
        </button>
      </div>
    </Dialog>
  );
}

export function RenameDialog({
  bridge,
  current,
  onClose,
}: {
  bridge: Bridge;
  current: string;
  onClose: () => void;
}) {
  const [name, setName] = useState(current);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    try {
      await bridge.setName(name);
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <Dialog title="Change your name" onClose={onClose}>
      <form onSubmit={submit} className="dialog-form">
        <label>
          Name
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={32} autoFocus required />
        </label>
        <p className="form-error" role="alert">
          {error}
        </p>
        <div className="dialog-actions">
          <button type="button" className="ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="primary">
            Save name
          </button>
        </div>
      </form>
    </Dialog>
  );
}
