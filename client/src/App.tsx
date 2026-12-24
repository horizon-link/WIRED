import { useCallback, useEffect, useState } from "react";
import { getBridge, type Bridge } from "./bridge";
import { ZOOM, applyAppearance, parseAppearance, setBackgroundImage } from "./lib/appearance";
import { Connect } from "./components/Connect";
import { Login } from "./components/Login";
import { Shell } from "./components/Shell";
import type { Status } from "./types";

export default function App() {
  const [bridge, setBridge] = useState<Bridge | null | undefined>(undefined);
  const [status, setStatus] = useState<Status | null>(null);
  // Past the login screen. Creating or joining a group goes straight in.
  const [inside, setInside] = useState(false);

  useEffect(() => {
    getBridge().then(async (b) => {
      // Apply the saved look before the first screen shows, so it doesn't flash.
      if (b) {
        const look = parseAppearance(await b.loadAppearance().catch(() => null));
        applyAppearance(look);
        if (look.background === "custom" || look.login === "picture") {
          setBackgroundImage(await b.backgroundUrl().catch(() => null));
        }
        if (look.text !== "normal") b.setZoom(ZOOM[look.text]).catch(() => undefined);
      }
      setBridge(b);
    });
  }, []);

  // Web links open in the normal browser. Clicks are caught here, once, so every
  // link in the app behaves the same.
  useEffect(() => {
    if (!bridge) return;
    function onClick(event: MouseEvent) {
      const link = (event.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!link || event.defaultPrevented || event.button !== 0) return;
      if (!/^https?:\/\//i.test(link.href) || link.origin === location.origin) return;
      event.preventDefault();
      bridge?.openUrl(link.href).catch(() => undefined);
    }
    document.addEventListener("click", onClick);
    return () => document.removeEventListener("click", onClick);
  }, [bridge]);

  const refresh = useCallback(() => {
    bridge?.status().then((s) => {
      setStatus(s);
      if (!s.group) setInside(true);
    });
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

  if (!status.group) return <Connect bridge={bridge} status={status} onChange={refresh} />;
  if (!inside) return <Login bridge={bridge} status={status} onLogin={() => setInside(true)} />;
  return <Shell key={status.group.id} bridge={bridge} status={status} />;
}
