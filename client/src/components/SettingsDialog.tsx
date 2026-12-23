import { useEffect, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import { applyAppearance, type NotifyMode } from "../lib/appearance";
import { useAppearance } from "../lib/context";
import type { UpdateInfo } from "../types";
import { AppearancePanel } from "./AppearancePanel";
import { Dialog } from "./Dialog";
import { UpdateRow } from "./UpdateRow";
import { VoicePanel } from "./VoicePanel";

interface Props {
  bridge: Bridge;
  /** A newer version found by the startup check, if any. */
  known: UpdateInfo | null;
  /** The group's name, when you own it (so you can delete it). */
  ownedGroup: string | null;
  /** In a voice channel right now. */
  inCall: boolean;
  onBackup: () => void;
  onClose: () => void;
}

export function SettingsDialog({ bridge, known, ownedGroup, inCall, onBackup, onClose }: Props) {
  const [version, setVersion] = useState<string | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(known);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<"general" | "appearance" | "voice">("general");

  useEffect(() => {
    let live = true;
    bridge.appInfo().then((info) => live && setVersion(info.version));
    bridge
      .checkUpdate()
      .then((info) => live && setUpdate(info))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bridge]);

  async function deleteGroup() {
    try {
      await bridge.deleteGroup();
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  const upToDate = update?.latest && !update.available;

  return (
    <Dialog title="Settings" onClose={onClose} wide>
      <div className="tabs settings-tabs" role="tablist" aria-label="Settings">
        <button
          role="tab"
          type="button"
          className="tab"
          aria-selected={tab === "general"}
          onClick={() => setTab("general")}
        >
          General
        </button>
        <button
          role="tab"
          type="button"
          className="tab"
          aria-selected={tab === "appearance"}
          onClick={() => setTab("appearance")}
        >
          Appearance
        </button>
        <button role="tab" type="button" className="tab" aria-selected={tab === "voice"} onClick={() => setTab("voice")}>
          Voice
        </button>
      </div>

      {tab === "appearance" ? (
        <AppearancePanel bridge={bridge} />
      ) : tab === "voice" ? (
        <VoicePanel bridge={bridge} inCall={inCall} />
      ) : (
        <>
          <section className="settings-section" aria-labelledby="settings-version">
            <h3 id="settings-version">
              Version {version ?? update?.current ?? ""}
              {upToDate && <span className="muted"> up to date</span>}
            </h3>

            {update?.available && <UpdateRow bridge={bridge} update={update} />}
          </section>

          <NotificationsChoice bridge={bridge} />

          <section className="settings-section" aria-labelledby="settings-files">
            <h3 id="settings-files">Files</h3>
            <div className="settings-actions">
              <button type="button" className="ghost" onClick={() => bridge.openFilesFolder().catch(() => undefined)}>
                Open files folder
              </button>
            </div>
            <LinkPreviewsToggle bridge={bridge} />
          </section>

          <section className="settings-section" aria-labelledby="settings-key">
            <h3 id="settings-key">Your key</h3>
            <p className="field-hint">You'll need it to use WIRED on another computer.</p>
            <div className="settings-actions">
              <button type="button" className="ghost" onClick={onBackup}>
                Back up key
              </button>
            </div>
          </section>

          {ownedGroup && (
            <section className="settings-section" aria-labelledby="settings-group">
              <h3 id="settings-group">Group</h3>
              {confirmDelete ? (
                <>
                  <p className="warning">
                    This erases {ownedGroup} with every message and file in it, on everyone's computer. Copies saved
                    elsewhere stay. It can't be undone.
                  </p>
                  <div className="settings-actions">
                    <button type="button" className="ghost" onClick={() => setConfirmDelete(false)}>
                      Cancel
                    </button>
                    <button type="button" className="danger" onClick={deleteGroup}>
                      Delete for everyone
                    </button>
                  </div>
                </>
              ) : (
                <div className="settings-actions">
                  <button type="button" className="ghost danger-text" onClick={() => setConfirmDelete(true)}>
                    Delete group
                  </button>
                </div>
              )}
            </section>
          )}
        </>
      )}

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

const NOTIFY_MODES: { id: NotifyMode; label: string }[] = [
  { id: "all", label: "All new messages" },
  { id: "mentions", label: "Mentions only" },
  { id: "none", label: "None" },
];

function NotificationsChoice({ bridge }: { bridge: Bridge }) {
  const look = useAppearance();
  return (
    <section className="settings-section" aria-labelledby="settings-notify">
      <h3 id="settings-notify">Notifications</h3>
      <div className="segmented" role="radiogroup" aria-labelledby="settings-notify">
        {NOTIFY_MODES.map((mode) => (
          <button
            key={mode.id}
            type="button"
            role="radio"
            aria-checked={look.notify === mode.id}
            onClick={() => {
              const next = { ...look, notify: mode.id };
              applyAppearance(next);
              bridge.saveAppearance(JSON.stringify(next)).catch(() => undefined);
            }}
          >
            {mode.label}
          </button>
        ))}
      </div>
      <p className="field-hint">Shown while WIRED is open but not in front.</p>
    </section>
  );
}

function LinkPreviewsToggle({ bridge }: { bridge: Bridge }) {
  const look = useAppearance();
  return (
    <label className="check">
      <input
        type="checkbox"
        checked={look.linkPreviews}
        onChange={(e) => {
          const next = { ...look, linkPreviews: e.target.checked };
          applyAppearance(next);
          bridge.saveAppearance(JSON.stringify(next)).catch(() => undefined);
        }}
      />
      <span>
        Show link previews
        <span className="field-hint block">Fetches the title and picture of links. The site sees your IP address.</span>
      </span>
    </label>
  );
}
