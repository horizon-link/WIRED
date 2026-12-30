import { useEffect, useMemo, useRef, useState } from "react";
import { errorText } from "../bridge";
import { useBridge } from "../lib/context";
import { copyText } from "../lib/clipboard";
import { fileKind, languageFor, mayBeText, wrapsLines } from "../lib/files";
import { formatSize } from "../lib/format";
import { highlight } from "../lib/highlight";
import type { FileView } from "../types";
import { AudioPlayer } from "./AudioPlayer";
import { ImageViewer } from "./ImageViewer";

/** Remembered URLs, so scrolling back doesn't ask again. */
const urls = new Map<string, string>();

function useFileUrl(file: FileView, media: boolean): string | null {
  const bridge = useBridge();
  const key = `${media ? "m" : "f"}:${file.hash}`;
  const [url, setUrl] = useState<string | null>(urls.get(key) ?? null);
  useEffect(() => {
    if (file.state !== "ready" || url) return;
    let live = true;
    // Videos, audio and what's only in memory come from a local media server;
    // other pictures load directly.
    const get = media ? bridge.mediaUrl(file.hash, file.mime) : bridge.fileUrl(file.hash);
    get.then((u) => {
      if (u) urls.set(key, u);
      if (live) setUrl(u);
    });
    return () => {
      live = false;
    };
  }, [bridge, file.hash, file.mime, file.state, url, key, media]);
  return url;
}

export function Attachment({ file }: { file: FileView }) {
  const kind = fileKind(file);
  const url = useFileUrl(file, kind === "video" || kind === "audio" || Boolean(file.in_memory));
  const [broken, setBroken] = useState(false);
  const [zoomed, setZoomed] = useState(false);
  const ready = file.state === "ready";

  if (ready && url && !broken && kind === "image") {
    return (
      <div className="attachment">
        <button type="button" className="att-image" onClick={() => setZoomed(true)} aria-label={`View ${file.name}`}>
          <img src={url} alt={file.name} loading="lazy" onError={() => setBroken(true)} />
        </button>
        {zoomed && <ImageViewer file={file} url={url} onClose={() => setZoomed(false)} />}
      </div>
    );
  }
  if (ready && url && !broken && kind === "video") {
    return (
      <div className="attachment">
        <video className="att-video" src={url} controls preload="metadata" onError={() => setBroken(true)} />
        <FileCard file={file} compact />
      </div>
    );
  }
  if (ready && url && !broken && kind === "audio") {
    return (
      <div className="attachment">
        <AudioPlayer src={url} onError={() => setBroken(true)} />
        <FileCard file={file} compact />
      </div>
    );
  }
  if (ready && mayBeText(file)) {
    return (
      <div className="attachment">
        <CodeFile file={file} />
      </div>
    );
  }
  return (
    <div className="attachment">
      <FileCard file={file} />
    </div>
  );
}

function CodeFile({ file }: { file: FileView }) {
  const bridge = useBridge();
  const [text, setText] = useState<string | null | undefined>(undefined);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    bridge
      .fileHead(file.hash)
      .then(setText)
      .catch(() => setText(null));
  }, [bridge, file.hash]);

  if (text === undefined) return <FileCard file={file} />;
  if (text === null) return <FileCard file={file} />;
  const lines = text.split("\n");
  const shown = open ? text : lines.slice(0, 12).join("\n");
  const more = lines.length > 12 || text.length < file.size;
  return (
    <div className="att-code">
      <FileCard file={file} compact />
      <CodeBlock
        code={shown}
        lang={languageFor(file.name)}
        wrap={wrapsLines(file.name)}
        // Always the whole file, also when only the start shows.
        whole={text.length < file.size ? () => bridge.fileText(file.hash) : text}
      />
      {more && (
        <button type="button" className="link-button att-more" onClick={() => setOpen((o) => !o)}>
          {open ? "Show less" : text.length < file.size ? "Show more (open the file for all of it)" : "Show all"}
        </button>
      )}
    </div>
  );
}

export function CodeBlock({
  code,
  lang,
  wrap = false,
  whole = code,
}: {
  code: string;
  lang: string;
  wrap?: boolean;
  /** What Copy copies, if it's more than what shows. */
  whole?: string | (() => Promise<string | null>);
}) {
  const html = useMemo(() => highlight(code, lang), [code, lang]);
  const [label, setLabel] = useState("Copy");
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  async function copy() {
    let said = "Copied";
    try {
      await copyText(whole);
    } catch (err) {
      said = typeof err === "string" ? err : "Couldn't copy";
    }
    setLabel(said);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setLabel("Copy"), 2000);
  }

  return (
    <div className="code-box">
      <pre className={`code-block${wrap ? " wrap" : ""}`}>
        {/* highlight.js escapes the code and only adds its own spans */}
        <code className="hljs" dangerouslySetInnerHTML={{ __html: html }} />
      </pre>
      <button type="button" className="ghost code-copy" onClick={copy}>
        <span aria-live="polite">{label}</span>
      </button>
    </div>
  );
}

function FileCard({ file, compact = false }: { file: FileView; compact?: boolean }) {
  const bridge = useBridge();
  const [error, setError] = useState<string | null>(null);
  const percent = file.size ? Math.floor((file.have / file.size) * 100) : 0;

  async function run(action: () => Promise<unknown>) {
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className={`file-card${compact ? " compact" : ""}`}>
      <span className="file-ext" aria-hidden="true">
        {(file.name.split(".").pop() ?? "").slice(0, 4) || "file"}
      </span>
      <span className="file-info">
        <span className="file-name" title={file.name}>
          {file.name}
        </span>
        <span className="file-meta">
          {file.state === "downloading"
            ? `${formatSize(file.have)} of ${formatSize(file.size)}`
            : file.state === "waiting"
              ? `${formatSize(file.size)}, waiting for someone who has it to come online`
              : formatSize(file.size)}
        </span>
        {file.state === "downloading" && (
          <span className="progress" role="progressbar" aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}>
            <span style={{ width: `${percent}%` }} />
          </span>
        )}
        {(error ?? file.error) && <span className="file-error">{error ?? file.error}</span>}
      </span>
      <span className="file-actions">
        {file.state === "remote" && (
          <button type="button" className="ghost" onClick={() => run(() => bridge.download(file.hash))}>
            Download
          </button>
        )}
        {file.state === "ready" && !compact && <FileActions file={file} onError={setError} />}
        {file.state === "ready" && compact && <FileActions file={file} onError={setError} small />}
      </span>
    </div>
  );
}

function FileActions({
  file,
  onError,
  small = false,
}: {
  file: FileView;
  onError?: (e: string) => void;
  small?: boolean;
}) {
  const bridge = useBridge();
  const [saved, setSaved] = useState(false);
  const fail = (err: unknown) => onError?.(errorText(err));
  return (
    <span className={`file-buttons${small ? " small" : ""}`}>
      {!file.risky && !file.in_memory && (
        <button type="button" className="ghost" onClick={() => bridge.openFile(file.hash, file.name).catch(fail)}>
          Open
        </button>
      )}
      <button
        type="button"
        className="ghost"
        onClick={() => bridge.saveFile(file.hash, file.name).then(setSaved).catch(fail)}
      >
        {saved ? "Saved" : "Save"}
      </button>
    </span>
  );
}
