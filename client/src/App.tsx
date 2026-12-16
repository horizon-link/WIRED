import { useCallback, useEffect, useState } from "react";
import { getBridge, type Bridge } from "./bridge";
import { ZOOM, applyAppearance, parseAppearance } from "./lib/appearance";
import { Connect } from "./components/Connect";
import { Shell } from "./components/Shell";
import type { Status } from "./types";

export default function App() {
  const [bridge, setBridge] = useState<Bridge | null | undefined>(undefined);
  const [status, setStatus] = useState<Status | null>(null);

  useEffect(() => {
    getBridge().then(async (b) => {
      // Apply the saved look before the first screen shows, so it doesn't flash.
      if (b) {
        const look = parseAppearance(await b.loadAppearance().catch(() => null));
        applyAppearance(look);
        if (look.text !== "normal") b.setZoom(ZOOM[look.text]).catch(() => undefined);
      }
      setBridge(b);
    });
  }, []);

  const refresh = useCallback(() => {
    bridge?.status().then(setStatus);
  }, [bridge]);

  useEffect(() => {
    if (!bridge) return;
    refresh();
    const unlisten = bridge.onEvent((event) => {
      if (event.type === "group") refresh();
    });
    return () => {
      unlisten.then((stop) => stop());
    };
  }, [bridge, refresh]);

  if (bridge === null) {
    return (
      <main className="boot">
        <p>WIRED runs as a desktop app. Open it from there.</p>
      </main>
    );
  }
  if (!bridge || !status) return <main className="boot" aria-busy="true" />;

  return status.group ? (
    <Shell key={status.group.id} bridge={bridge} status={status} />
  ) : (
    <Connect bridge={bridge} status={status} onChange={refresh} />
  );
}
