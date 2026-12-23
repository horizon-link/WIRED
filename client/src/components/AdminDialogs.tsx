import { useEffect, useRef, useState, type CSSProperties, type FormEvent } from "react";
import { errorText, type Bridge } from "../bridge";
import { avatarHue, initials } from "../lib/appearance";
import { shrinkPicture, type Crop } from "../lib/avatar";
import type { Channel, Member } from "../types";
import { Face } from "./Avatar";
import { ImageCropper } from "./ImageCropper";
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
  const [voice, setVoice] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onCreated(await bridge.createChannel(name, voice));
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <Dialog title="New channel" onClose={onClose}>
      <form onSubmit={submit} className="dialog-form">
        <div className="segmented" role="radiogroup" aria-label="Kind of channel">
          <button type="button" role="radio" aria-checked={!voice} onClick={() => setVoice(false)}>
            Text
          </button>
          <button type="button" role="radio" aria-checked={voice} onClick={() => setVoice(true)}>
            Voice
          </button>
        </div>
        <label>
          Name
          <input
            value={name}
            onChange={(e) => setName(e.target.value.toLowerCase().replace(/\s+/g, "-"))}
            maxLength={32}
            autoFocus
            required
          />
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
      <p>Works once, for one person. Expires in 3 days.</p>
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
        This key is your identity in WIRED. If you lose this computer, it's the only way back in, so keep it somewhere
        safe, like a password manager.
      </p>
      <p className="warning">Anyone with it can read your group and write as you. Don't share it.</p>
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

/** Your name and picture, as everyone sees them. */
export function ProfileDialog({
  bridge,
  me,
  onClose,
}: {
  bridge: Bridge;
  me: Member;
  onClose: () => void;
}) {
  const [name, setName] = useState(me.name);
  // A new picture to send, `null` to take it away, `undefined` to leave it.
  const [picture, setPicture] = useState<Uint8Array | null | undefined>(undefined);
  const [preview, setPreview] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // A picture just chosen, waiting for you to pick the part to show.
  const [cropping, setCropping] = useState<File | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!picture) return setPreview(null);
    const url = URL.createObjectURL(new Blob([picture.slice()]));
    setPreview(url);
    return () => URL.revokeObjectURL(url);
  }, [picture]);

  async function cut(file: File, crop: Crop) {
    setCropping(null);
    setError(null);
    try {
      setPicture(await shrinkPicture(file, crop));
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      if (picture) await bridge.setAvatar(picture);
      else if (picture === null) await bridge.removeAvatar();
      if (name.trim() !== me.name) await bridge.setName(name);
      onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  const hasPicture = picture === undefined ? Boolean(me.avatar) : picture !== null;
  if (cropping) {
    return (
      <Dialog
        title="Choose what to show"
        className="crop-dialog"
        onClose={onClose}
        onEscape={() => setCropping(null)}
      >
        <ImageCropper file={cropping} onCancel={() => setCropping(null)} onPick={(crop) => cut(cropping, crop)} />
      </Dialog>
    );
  }
  return (
    <Dialog title="Your profile" onClose={onClose}>
      <form onSubmit={submit} className="dialog-form">
        <div className="profile-picture">
          <span className="profile-face" style={{ "--hue": avatarHue(me.id) } as CSSProperties}>
            {preview ? (
              <img className="face" src={preview} alt="" />
            ) : picture === null ? (
              initials(name || me.name)
            ) : (
              <Face id={me.id} name={name || me.name} />
            )}
          </span>
          <span className="profile-picture-actions">
            <button type="button" className="ghost" onClick={() => input.current?.click()}>
              {hasPicture ? "Choose another picture" : "Choose a picture"}
            </button>
            {hasPicture && (
              <button type="button" className="ghost" onClick={() => setPicture(null)}>
                Remove picture
              </button>
            )}
          </span>
          <input
            ref={input}
            type="file"
            accept="image/png,image/jpeg,image/webp,image/gif,image/bmp,image/avif"
            hidden
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) {
                setError(null);
                setCropping(file);
              }
              e.target.value = "";
            }}
          />
        </div>
        <label>
          Your name
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={32} autoFocus required />
        </label>
        <p className="form-error" role="alert">
          {error}
        </p>
        <div className="dialog-actions">
          <button type="button" className="ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={busy}>
            Save
          </button>
        </div>
      </form>
    </Dialog>
  );
}

export function EditChannelDialog({
  bridge,
  channel,
  onClose,
}: {
  bridge: Bridge;
  channel: Channel;
  onClose: () => void;
}) {
  const [name, setName] = useState(channel.name);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(action: () => Promise<void>) {
    setError(null);
    try {
      await action();
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <Dialog title={channel.voice ? channel.name : `#${channel.name}`} onClose={onClose}>
      <form
        className="dialog-form"
        onSubmit={(e) => {
          e.preventDefault();
          run(() => bridge.renameChannel(channel.id, name));
        }}
      >
        <label>
          Name
          <input
            value={name}
            onChange={(e) => setName(e.target.value.toLowerCase().replace(/\s+/g, "-"))}
            maxLength={32}
            autoFocus
            required
          />
        </label>
        {confirm && (
          <p className="warning">
            {channel.voice
              ? `This removes ${channel.name} for everyone, and anyone talking in it is disconnected.`
              : `This erases #${channel.name} with all its messages and files, on everyone's computer. Copies saved elsewhere stay. It can't be undone.`}
          </p>
        )}
        <p className="form-error" role="alert">
          {error}
        </p>
        <div className="dialog-actions">
          {confirm ? (
            <>
              <button type="button" className="ghost" onClick={() => setConfirm(false)}>
                Cancel
              </button>
              <button type="button" className="danger" onClick={() => run(() => bridge.deleteChannel(channel.id))}>
                Delete for everyone
              </button>
            </>
          ) : (
            <>
              <button type="button" className="ghost danger-text push-left" onClick={() => setConfirm(true)}>
                Delete channel
              </button>
              <button type="button" className="ghost" onClick={onClose}>
                Cancel
              </button>
              <button type="submit" className="primary" disabled={name === channel.name}>
                Save
              </button>
            </>
          )}
        </div>
      </form>
    </Dialog>
  );
}
