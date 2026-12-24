import { useEffect, useState } from "react";
import { formatSize } from "../lib/format";
import { Dialog } from "./Dialog";

/** The most files in one go. */
export const MAX_FILES = 10;

/** Files waiting for a yes. */
export interface Outgoing {
  channel: string;
  /** A path on this computer, or a file already in memory. */
  files: { source: string | File; name: string; size: number }[];
  /** How many were left out for being too many. */
  dropped: number;
}

/** Asks before files go out. */
export function SendFilesDialog({
  channelName,
  outgoing,
  onSend,
  onClose,
}: {
  channelName: string;
  outgoing: Outgoing;
  onSend: (files: (string | File)[], askAgain: boolean) => void;
  onClose: () => void;
}) {
  const [files, setFiles] = useState(outgoing.files);
  const [stopAsking, setStopAsking] = useState(false);
  const one = files.length === 1;

  return (
    <Dialog title={one ? "Send this file?" : `Send ${files.length} files?`} onClose={onClose}>
      <p className="field-hint">Everyone in #{channelName} will be able to download {one ? "it" : "them"}.</p>
      <ul className="send-list">
        {files.map((file, i) => (
          <li key={i}>
            <Thumb file={file.source} />
            <span className="file-info">
              <span className="send-name">{file.name}</span>
              <span className="file-meta">{formatSize(file.size)}</span>
            </span>
            {!one && (
              <button
                type="button"
                className="replying-remove"
                onClick={() => setFiles(files.filter((f) => f !== file))}
                aria-label={`Don't send ${file.name}`}
                title="Remove"
              >
                ×
              </button>
            )}
          </li>
        ))}
      </ul>
      {outgoing.dropped > 0 && <p className="field-hint">Only {MAX_FILES} files can go at once.</p>}
      <label className="check">
        <input type="checkbox" checked={stopAsking} onChange={(e) => setStopAsking(e.target.checked)} />
        <span>Don't ask again</span>
      </label>
      <div className="dialog-actions">
        <button type="button" className="ghost" onClick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          className="primary"
          data-focus
          onClick={() =>
            onSend(
              files.map((f) => f.source),
              !stopAsking,
            )
          }
        >
          Send
        </button>
      </div>
    </Dialog>
  );
}

/** A small look at a pasted picture, which has no name to go by. */
function Thumb({ file }: { file: string | File }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (typeof file === "string" || !file.type.startsWith("image/")) return;
    const made = URL.createObjectURL(file);
    setUrl(made);
    return () => URL.revokeObjectURL(made);
  }, [file]);
  return url && <img src={url} alt="" />;
}
