import { useEffect, useState, type CSSProperties } from "react";
import type { Bridge } from "../bridge";
import { avatarHue } from "../lib/appearance";
import { BridgeContext, MembersContext } from "../lib/context";
import type { Member, Status } from "../types";
import { Face } from "./Avatar";
import { VersionInfo } from "./VersionInfo";
import { Wires } from "./Wires";

/** Shown when WIRED starts and you're in a group: update first, or go in. */
export function Login({ bridge, status, onLogin }: { bridge: Bridge; status: Status; onLogin: () => void }) {
  const [members, setMembers] = useState<Member[]>([]);

  useEffect(() => {
    const load = () => bridge.members().then(setMembers).catch(() => undefined);
    load();
    const stop = bridge.onEvent((event) => {
      if (event.type === "members") load();
    });
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  const name = members.find((m) => m.me)?.name ?? status.name ?? "";

  return (
    <BridgeContext.Provider value={bridge}>
      <MembersContext.Provider value={members}>
        <main className="connect">
          <section className="connect-scene">
            <Wires />
            <div className="connect-brand">
              <h1 className="brand" data-text="WIRED">
                WIRED
              </h1>
              <p>Private chat for you and your friends.</p>
            </div>
          </section>

          <section className="connect-panel">
            <div className="login-who">
              <span className="profile-face" style={{ "--hue": avatarHue(status.id) } as CSSProperties}>
                <Face id={status.id} name={name} />
              </span>
              <div>
                <h2>{name}</h2>
                <p>{status.group?.name}</p>
              </div>
            </div>
            <button type="button" className="primary login-button" onClick={onLogin} autoFocus>
              Log in
            </button>
            <VersionInfo bridge={bridge} />
          </section>
        </main>
      </MembersContext.Provider>
    </BridgeContext.Provider>
  );
}
