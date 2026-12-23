import { useEffect, useState } from "react";
import type { Bridge } from "../bridge";
import type { UpdateInfo } from "../types";
import { UpdateRow } from "./UpdateRow";

/** The version on the first screens, and the update if there's one. */
export function VersionInfo({ bridge }: { bridge: Bridge }) {
  const [version, setVersion] = useState<string | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(true);

  useEffect(() => {
    let live = true;
    bridge
      .appInfo()
      .then((info) => live && setVersion(info.version))
      .catch(() => undefined);
    bridge
      .checkUpdate()
      .then((info) => live && setUpdate(info))
      .catch(() => undefined) // offline: just show the version
      .finally(() => live && setChecking(false));
    return () => {
      live = false;
    };
  }, [bridge]);

  if (!version) return null;
  const note = checking ? ", checking for updates…" : update?.latest && !update.available ? ", up to date" : "";
  return (
    <div className="connect-update">
      <p className="connect-version" role="status">
        Version {version}
        {note}
      </p>
      {update?.available && <UpdateRow bridge={bridge} update={update} />}
    </div>
  );
}
