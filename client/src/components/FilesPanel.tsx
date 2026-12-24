import { useEffect, useState, type ReactNode } from "react";
import { errorText, type Bridge } from "../bridge";
import { changeAppearance } from "../lib/appearance";
import { useAppearance } from "../lib/context";
import { formatSize } from "../lib/format";
import type { AutoDownload, FileSettings, Storage } from "../types";

const GB = 1024 ** 3;
const MAX_GB = 100_000;

const AUTO: { id: AutoDownload; label: string }[] = [
  { id: "small", label: "Up to 10 MB" },
  { id: "pictures", label: "Only pictures" },
  { id: "nothing", label: "Nothing" },
];

/** Settings → Files: what downloads by itself, and how much space it may take. */
export function FilesPanel({ bridge }: { bridge: Bridge }) {
  const [settings, setSettings] = useState<FileSettings | null>(null);
  const [used, setUsed] = useState<Storage | null>(null);
  const [gb, setGb] = useState("2");
  const [confirmClear, setConfirmClear] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    bridge
      .fileSettings()
      .then((s) => {
        setSettings(s);
        if (s.limit !== null) setGb(String(Number((s.limit / GB).toFixed(3))));
      })
      .catch((err) => setError(errorText(err)));
    bridge.storage().then(setUsed).catch(() => undefined);
  }, [bridge]);

  if (!settings) return <p className="form-error">{error}</p>;

  async function change(next: FileSettings) {
    setError(null);
    try {
      await bridge.setFileSettings(next);
      setSettings(next);
      setUsed(await bridge.storage());
    } catch (err) {
      setError(errorText(err));
    }
  }

  const typed = Number(gb);
  const valid = gb.trim() !== "" && typed >= 0.1 && typed <= MAX_GB;
  const bytes = Math.round(typed * GB);
  const limited = settings.limit !== null;

  return (
    <>
      <section className="settings-section" aria-labelledby="files-auto">
        <h3 id="files-auto">Download by itself</h3>
        <div className="segmented" role="radiogroup" aria-labelledby="files-auto">
          {AUTO.map((option) => (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={settings.auto === option.id}
              onClick={() => change({ ...settings, auto: option.id })}
            >
              {option.label}
            </button>
          ))}
        </div>
      </section>

      <section className="settings-section" aria-labelledby="files-space">
        <h3 id="files-space">Space for downloads</h3>
        <form
          className="limit-row"
          onSubmit={(e) => {
            e.preventDefault();
            if (valid) change({ ...settings, limit: bytes });
          }}
        >
          <label>
            <input
              type="number"
              min={0.1}
              max={MAX_GB}
              step="any"
              value={gb}
              disabled={!limited}
              aria-label="Limit in GB"
              onChange={(e) => setGb(e.target.value)}
            />{" "}
            GB
          </label>
          {limited && Math.abs(bytes - (settings.limit ?? 0)) > GB / 1000 && (
            <button type="submit" className="ghost" disabled={!valid}>
              Save
            </button>
          )}
          <label className="check">
            <input
              type="checkbox"
              checked={!limited}
              onChange={(e) => change({ ...settings, limit: e.target.checked ? null : valid ? bytes : 2 * GB })}
            />
            <span>No limit</span>
          </label>
        </form>
        {limited && <p className="field-hint">When it's full, the oldest downloads are removed. Files you sent stay.</p>}
        {used && (
          <p className="used">
            Downloads {formatSize(used.downloads)}, sent by you {formatSize(used.sent)}
          </p>
        )}
        {confirmClear ? (
          <>
            <p className="warning">This removes every download. You can get them again while someone still has them.</p>
            <div className="settings-actions">
              <button type="button" className="ghost" onClick={() => setConfirmClear(false)}>
                Cancel
              </button>
              <button
                type="button"
                className="danger"
                onClick={async () => {
                  setConfirmClear(false);
                  try {
                    await bridge.clearDownloads();
                    setUsed(await bridge.storage());
                  } catch (err) {
                    setError(errorText(err));
                  }
                }}
              >
                Remove downloads
              </button>
            </div>
          </>
        ) : (
          <div className="settings-actions">
            <button type="button" className="ghost" onClick={() => bridge.openFilesFolder().catch(() => undefined)}>
              Open files folder
            </button>
            <button
              type="button"
              className="ghost danger-text"
              disabled={!used?.downloads}
              onClick={() => setConfirmClear(true)}
            >
              Remove downloads
            </button>
          </div>
        )}
        <p className="form-error" role="alert">
          {error}
        </p>
      </section>

      <section className="settings-section" aria-labelledby="files-send">
        <h3 id="files-send">Sending</h3>
        <AskFilesToggle bridge={bridge} />
      </section>

      <section className="settings-section" aria-labelledby="files-links">
        <h3 id="files-links">Links</h3>
        <LinkSettings bridge={bridge} />
      </section>
    </>
  );
}

function LinkSettings({ bridge }: { bridge: Bridge }) {
  const look = useAppearance();
  return (
    <>
      <Toggle on={look.askLinks} onChange={(askLinks) => changeAppearance(bridge, { askLinks })}>
        Ask before opening links
      </Toggle>
      {look.askLinks && look.trustedSites.length > 0 && (
        <ul className="trusted" aria-label="Sites that open without asking">
          {look.trustedSites.map((site) => (
            <li key={site}>
              <span className="link-url">{site}</span>
              <button
                type="button"
                className="ghost"
                onClick={() => changeAppearance(bridge, { trustedSites: look.trustedSites.filter((s) => s !== site) })}
              >
                Ask again
              </button>
            </li>
          ))}
        </ul>
      )}
      <Toggle on={look.linkPreviews} onChange={(linkPreviews) => changeAppearance(bridge, { linkPreviews })}>
        Show link previews
        <span className="field-hint block">Fetches the title and picture of links. The site sees your IP address.</span>
      </Toggle>
    </>
  );
}

function AskFilesToggle({ bridge }: { bridge: Bridge }) {
  const look = useAppearance();
  return (
    <Toggle on={look.askFiles} onChange={(askFiles) => changeAppearance(bridge, { askFiles })}>
      Ask before sending files
    </Toggle>
  );
}

function Toggle({ on, onChange, children }: { on: boolean; onChange: (on: boolean) => void; children: ReactNode }) {
  return (
    <label className="check">
      <input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} />
      <span>{children}</span>
    </label>
  );
}
