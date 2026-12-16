import { useEffect, useState, type FormEvent } from "react";
import { errorText, type Bridge } from "../bridge";
import type { Status, UpdateInfo } from "../types";
import { UpdateRow } from "./UpdateRow";
import { Wires } from "./Wires";

type Mode = "create" | "join" | "restore";

interface Props {
  bridge: Bridge;
  status: Status;
  onChange: () => void;
}

/** First run: create a group, join one with an invite, or restore a backed-up key. */
export function Connect({ bridge, status, onChange }: Props) {
  const [mode, setMode] = useState<Mode>("create");
  const [name, setName] = useState(status.name ?? "");
  const [groupName, setGroupName] = useState("");
  const [invite, setInvite] = useState("");
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    bridge.appInfo().then((info) => live && setVersion(info.version));
    bridge
      .checkUpdate()
      .then((info) => live && info.available && setUpdate(info))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bridge]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      if (mode === "create") await bridge.createGroup(groupName, name);
      if (mode === "join") await bridge.join(invite, name);
      if (mode === "restore") {
        await bridge.restoreIdentity(key);
        setKey("");
        setNotice("Key restored. Join with a new invite and your history will come back.");
        setMode("join");
      }
      onChange();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  function switchMode(next: Mode) {
    setMode(next);
    setError(null);
  }

  return (
    <main className="connect">
      <section className="connect-scene">
        <Wires />
        <div className="connect-brand">
          <h1 className="brand" data-text="WIRED">
            WIRED
          </h1>
          <p>Private chat for you and your friends.</p>
        </div>
      </section>

      <section className="connect-panel">
        {status.joining ? (
          <div className="waiting" role="status">
            <h2>Joining…</h2>
            <p>You'll be in as soon as the person who invited you is online.</p>
            <span className="pulse" aria-hidden="true" />
          </div>
        ) : (
          <>
            <div className="tabs" role="tablist" aria-label="Get started">
              <button role="tab" type="button" className="tab" aria-selected={mode === "create"} onClick={() => switchMode("create")}>
                Create a group
              </button>
              <button role="tab" type="button" className="tab" aria-selected={mode !== "create"} onClick={() => switchMode("join")}>
                Join a group
              </button>
            </div>

            {notice && mode === "join" && <p className="setup-note">{notice}</p>}
            {status.deleted_group && !notice && (
              <p className="setup-note">The group {status.deleted_group} was deleted by its owner.</p>
            )}

            <form onSubmit={submit} className="connect-form">
              {mode !== "restore" && (
                <label>
                  Your name
                  <input value={name} onChange={(e) => setName(e.target.value)} maxLength={32} required autoFocus />
                </label>
              )}

              {mode === "create" && (
                <label>
                  Group name
                  <input value={groupName} onChange={(e) => setGroupName(e.target.value)} maxLength={32} required />
                </label>
              )}

              {mode === "join" && (
                <label>
                  Invite
                  <textarea
                    className="invite-input"
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                    placeholder="Paste the invite a friend sent you"
                    spellCheck={false}
                    rows={3}
                    required
                  />
                </label>
              )}

              {mode === "restore" && (
                <label>
                  Backup key
                  <textarea
                    className="invite-input"
                    value={key}
                    onChange={(e) => setKey(e.target.value)}
                    placeholder="wired-key1:…"
                    spellCheck={false}
                    rows={3}
                    required
                    autoFocus
                  />
                  <span className="field-hint">From Back up key, on your old computer.</span>
                </label>
              )}

              <p className="form-error" role="alert">
                {error}
              </p>

              <button className="primary" type="submit" disabled={busy}>
                {busy ? "Working…" : mode === "create" ? "Create group" : mode === "join" ? "Join group" : "Restore key"}
              </button>

              {mode !== "restore" && (
                <button type="button" className="link-button" onClick={() => switchMode("restore")}>
                  Moving from another computer? Restore your key
                </button>
              )}
            </form>
          </>
        )}
        {version && (
          <div className="connect-update">
            <p className="connect-version">Version {version}</p>
            {update && <UpdateRow bridge={bridge} update={update} />}
          </div>
        )}
      </section>
    </main>
  );
}
