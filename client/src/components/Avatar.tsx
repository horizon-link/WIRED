import { useContext, useEffect, useState } from "react";
import { initials } from "../lib/appearance";
import { BridgeContext, MembersContext } from "../lib/context";

/** Picture addresses already looked up, by file hash. */
const urls = new Map<string, string>();

function usePictureUrl(hash: string | null | undefined): string | null {
  const bridge = useContext(BridgeContext);
  const [url, setUrl] = useState<string | null>(hash ? (urls.get(hash) ?? null) : null);
  useEffect(() => {
    if (!hash) return setUrl(null);
    const known = urls.get(hash);
    if (known) return setUrl(known);
    let live = true;
    bridge
      ?.fileUrl(hash)
      .then((u) => {
        if (u) urls.set(hash, u);
        if (live) setUrl(u);
      })
      .catch(() => live && setUrl(null));
    return () => {
      live = false;
    };
  }, [bridge, hash]);
  return url;
}

/**
 * What goes inside an avatar circle: the person's picture if they set one,
 * otherwise their initials. The circle itself (size, color) is the caller's.
 */
export function Face({ id, name }: { id: string; name: string }) {
  const members = useContext(MembersContext);
  const hash = members.find((m) => m.id === id)?.avatar;
  const url = usePictureUrl(hash);
  const [broken, setBroken] = useState<string | null>(null);
  if (url && broken !== url) {
    return <img className="face" src={url} alt="" draggable={false} onError={() => setBroken(url)} />;
  }
  return <>{initials(name)}</>;
}
