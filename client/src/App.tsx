import { useCallback, useEffect, useLayoutEffect, useState } from "react";
import { getBridge, type Bridge } from "./bridge";
import {
  ZOOM,
  applyAppearance,
  asksFor,
  changeAppearance,
  currentAppearance,
  parseAppearance,
  setBackgroundImage,
  showAnonymous,
} from "./lib/appearance";
import { Connect } from "./components/Connect";
import { LinkDialog } from "./components/LinkDialog";
import { Login } from "./components/Login";
import { Shell } from "./components/Shell";
import type { Status } from "./types";

export default function App() {
  const [bridge, setBridge] = useState<Bridge | null | undefined>(undefined);
  const [status, setStatus] = useState<Status | null>(null);
  // Past the login screen. Creating or joining a group goes straight in.
  const [inside, setInside] = useState(false);
  /** A link waiting for a yes. */
  const [asking, setAsking] = useState<string | null>(null);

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
    function visit(url: string) {
      if (asksFor(url, currentAppearance())) setAsking(url);
      else bridge?.openUrl(url).catch(() => undefined);
    }
    function onClick(event: MouseEvent) {
      const link = (event.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!link || event.defaultPrevented || event.button > 1) return;
      if (!/^https?:\/\//i.test(link.href) || link.origin === location.origin) return;
      event.preventDefault();
      visit(link.href);
    }
    document.addEventListener("click", onClick);
    document.addEventListener("auxclick", onClick); // the middle button
    // Links opened some other way, like from the right-click menu.
    const stop = bridge.onLink(visit);
    return () => {
      document.removeEventListener("click", onClick);
      document.removeEventListener("auxclick", onClick);
      stop.then((f) => f());
    };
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

  const anonymous = Boolean(status?.group?.anonymous);
  useLayoutEffect(() => showAnonymous(anonymous), [anonymous]);

  if (bridge === null) {
    return (
      <main className="boot">
        <p>WIRED runs as a desktop app. Open it from there.</p>
      </main>
    );
  }
  if (!bridge || !status) return <main className="boot" aria-busy="true" />;

  return (
    <>
      {!status.group ? (
        <Connect bridge={bridge} status={status} onChange={refresh} />
      ) : !inside ? (
        <Login bridge={bridge} status={status} onLogin={() => setInside(true)} />
      ) : (
        <Shell key={status.group.id} bridge={bridge} status={status} />
      )}
      {asking && (
        <LinkDialog
          key={asking}
          url={asking}
          onOpen={(trustSite) => {
            setAsking(null);
            if (trustSite) {
              const sites = new Set([...currentAppearance().trustedSites, new URL(asking).origin]);
              changeAppearance(bridge, { trustedSites: [...sites] });
            }
            bridge.openUrl(asking).catch(() => undefined);
          }}
          onClose={() => setAsking(null)}
        />
      )}
    </>
  );
}
