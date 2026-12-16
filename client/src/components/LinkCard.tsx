import { useEffect, useState } from "react";
import { useAppearance, useBridge } from "../lib/context";
import type { LinkPreview } from "../types";

/** Fetched previews, so each link is only asked for once. */
const previews = new Map<string, Promise<LinkPreview | null>>();

function host(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** Under a message with a link: the site's name, or a full card if previews are on. */
export function LinkCard({ url }: { url: string }) {
  const bridge = useBridge();
  const { linkPreviews } = useAppearance();
  const [preview, setPreview] = useState<LinkPreview | null>(null);

  useEffect(() => {
    if (!linkPreviews) return;
    let live = true;
    if (!previews.has(url))
      previews.set(
        url,
        bridge.linkPreview(url).catch(() => null),
      );
    previews.get(url)!.then((p) => live && setPreview(p));
    return () => {
      live = false;
    };
  }, [bridge, url, linkPreviews]);

  if (!linkPreviews || !preview || (!preview.title && !preview.description)) {
    return <span className="link-host">{host(url)}</span>;
  }
  return (
    <a className={`link-card${preview.video ? " video" : ""}`} href={url} target="_blank" rel="noopener noreferrer">
      {preview.image && (
        <span className={`link-thumb${preview.video ? " video" : ""}`}>
          <img src={preview.image} alt="" />
        </span>
      )}
      <span>
        <span className="link-site">{preview.site}</span>
        {preview.title && <span className="link-title">{preview.title}</span>}
        {preview.description && <span className="link-desc">{preview.description}</span>}
      </span>
    </a>
  );
}
