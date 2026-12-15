import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import { HELP_LINES, parseCommand } from "../lib/commands";
import { initialState, reducer } from "../state";
import type { Message, Status, UpdateInfo } from "../types";
import { BackupDialog, InviteDialog, NewChannelDialog, RenameDialog } from "./AdminDialogs";
import { Composer } from "./Composer";
import { MessageList } from "./MessageList";
import { Missed } from "./Missed";
import { SettingsDialog } from "./SettingsDialog";

interface Props {
  bridge: Bridge;
  status: Status;
}

type DialogName = "channel" | "invite" | "backup" | "rename" | "settings";

export function Shell({ bridge, status }: Props) {
  const [state, dispatch] = useReducer(reducer, undefined, initialState);
  const [dialog, setDialog] = useState<DialogName | null>(null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const live = useRef(state);
  live.current = state;

  const loadUnread = useCallback(() => bridge.unread().then((unread) => dispatch({ type: "unread", unread })), [bridge]);
  const loadChannels = useCallback(
    () => bridge.channels().then((channels) => dispatch({ type: "channels", channels })),
    [bridge],
  );
  const loadMembers = useCallback(() => bridge.members().then((members) => dispatch({ type: "members", members })), [bridge]);

  const activeId = state.view?.kind === "channel" ? state.view.id : null;
  const isActive = useCallback((channel: string) => {
    const view = live.current.view;
    return view?.kind === "channel" && view.id === channel && !document.hidden;
  }, []);

  const seen = useCallback(
    (channel: string) => bridge.markRead(channel).then(loadUnread),
    [bridge, loadUnread],
  );

  // --- initial load and live events ---------------------------------------------
  useEffect(() => {
    dispatch({ type: "status", status });
  }, [status]);

  useEffect(() => {
    loadUnread().then(loadChannels);
    loadMembers();
    const unlisten = bridge.onEvent((event) => {
      dispatch({ type: "event", event });
      if (event.type === "channels") loadChannels();
      if (event.type === "members") loadMembers();
      if (event.type === "message") {
        if (isActive(event.message.channel)) seen(event.message.channel);
        else loadUnread();
      }
    });
    const onVisible = () => {
      const view = live.current.view;
      if (!document.hidden && view?.kind === "channel") seen(view.id);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      unlisten.then((stop) => stop());
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [bridge, loadChannels, loadMembers, loadUnread, isActive, seen]);

  useEffect(() => {
    // The startup check may have finished before this screen opened.
    bridge.appInfo().then((i) => {
      if (i.last_check?.available) setUpdate((u) => u ?? i.last_check);
    });
    const stop = bridge.onUpdate(setUpdate);
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  // --- history for the open channel -----------------------------------------------
  const loaded = activeId ? state.loaded[activeId] : true;
  useEffect(() => {
    if (!activeId || loaded) return;
    let current = true;
    bridge.messages(activeId).then((page) => {
      if (!current) return;
      dispatch({ type: "history", channelId: activeId, page, mode: "latest" });
      if (!document.hidden) seen(activeId);
    });
    return () => {
      current = false;
    };
  }, [bridge, activeId, loaded, seen]);

  async function loadOlder() {
    if (!activeId) return;
    const oldest = (state.messages[activeId] ?? []).find((m) => !m.system);
    setLoadingOlder(true);
    try {
      const page = await bridge.messages(activeId, oldest && { ts: oldest.ts, id: oldest.id });
      dispatch({ type: "history", channelId: activeId, page, mode: "older" });
    } finally {
      setLoadingOlder(false);
    }
  }

  // --- unread count in the window title --------------------------------------------
  const totalUnread = Object.values(state.unread).reduce((a, b) => a + b, 0);
  useEffect(() => {
    document.title = totalUnread ? `(${totalUnread}) WIRED` : "WIRED";
  }, [totalUnread]);

  // --- Alt+↑ / Alt+↓ switch channels -----------------------------------------------
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
      const { channels, view } = live.current;
      const index = view?.kind === "channel" ? channels.findIndex((c) => c.id === view.id) : -1;
      const step = event.key === "ArrowUp" ? -1 : 1;
      const next = channels[(index + step + channels.length) % channels.length];
      if (!next) return;
      event.preventDefault();
      dispatch({ type: "open", channelId: next.id });
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // --- sending ------------------------------------------------------------------------
  const active = state.channels.find((c) => c.id === activeId) ?? null;

  function say(text: string) {
    if (activeId) dispatch({ type: "system", channelId: activeId, text });
  }

  async function send(text: string) {
    if (!activeId) return;
    const command = parseCommand(text);
    if (command) {
      switch (command.name) {
        case "clear":
          dispatch({ type: "clear", channelId: activeId });
          return;
        case "help":
          HELP_LINES.forEach(say);
          return;
        case "who": {
          const names = state.members.filter((m) => m.online && !m.me).map((m) => m.name);
          say(names.length ? `Online now: ${names.join(", ")}` : "Nobody else is online right now.");
          return;
        }
        case "invite":
          setDialog("invite");
          return;
        case "unknown":
          say(`Unknown command ${command.raw}. Type .help for the list.`);
          return;
      }
    }
    try {
      const message: Message = await bridge.send(activeId, text);
      dispatch({ type: "event", event: { type: "message", message } });
    } catch (err) {
      say(errorText(err));
    }
  }

  // --- render ---------------------------------------------------------------------------
  const me = state.members.find((m) => m.me);
  const others = state.members.filter((m) => !m.me);
  const onlineOthers = others.filter((m) => m.online);
  const lamp = onlineOthers.length > 0 ? "online" : "alone";

  return (
    <div className="shell">
      <nav className="rail" aria-label="Channels">
        <header className="rail-head">
          <span className="brand small">WIRED</span>
          <span
            className={`lamp ${lamp}`}
            title={lamp === "online" ? `Connected to ${onlineOthers.length} online` : "Nobody else is online"}
          />
        </header>
        <p className="group-name">{status.group?.name}</p>

        {totalUnread > 0 && (
          <button
            type="button"
            className={`channel away-link${state.view?.kind === "missed" ? " active" : ""}`}
            onClick={() => dispatch({ type: "open-missed" })}
          >
            <span className="channel-name">While you were away</span>
            <span className="badge">{totalUnread > 99 ? "99+" : totalUnread}</span>
          </button>
        )}

        <h2 className="rail-title">Channels</h2>
        <ul className="channel-list">
          {state.channels.map((channel) => {
            const unread = state.unread[channel.id] ?? 0;
            const current = channel.id === activeId;
            return (
              <li key={channel.id}>
                <button
                  type="button"
                  className={`channel${current ? " active" : ""}${unread ? " unread" : ""}`}
                  aria-current={current ? "page" : undefined}
                  onClick={() => dispatch({ type: "open", channelId: channel.id })}
                >
                  <span className="hash">#</span>
                  <span className="channel-name">{channel.name}</span>
                  {unread > 0 && !current && <span className="badge">{unread > 99 ? "99+" : unread}</span>}
                </button>
              </li>
            );
          })}
        </ul>

        <div className="admin-actions">
          <button type="button" className="ghost" onClick={() => setDialog("invite")}>
            Invite someone
          </button>
          <button type="button" className="ghost" onClick={() => setDialog("channel")}>
            New channel
          </button>
        </div>

        <footer className="me">
          <button type="button" className="me-name" onClick={() => setDialog("rename")} title="Change your name">
            {me?.name ?? status.name ?? "…"}
          </button>
          <button
            type="button"
            className={`icon-button${update?.available ? " on" : ""}`}
            onClick={() => setDialog("settings")}
            title={update?.available ? `Version ${update.latest} is available` : "Settings"}
          >
            Settings
            {update?.available && <span className="update-dot" aria-label="update available" />}
          </button>
        </footer>
      </nav>

      <main className="room">
        {state.view?.kind === "missed" ? (
          <Missed
            bridge={bridge}
            channels={state.channels}
            unread={state.unread}
            onOpen={(id) => dispatch({ type: "open", channelId: id })}
          />
        ) : active ? (
          <>
            <header className="room-head">
              <h1>
                <span className="hash">#</span>
                {active.name}
              </h1>
            </header>

            {onlineOthers.length === 0 && others.length > 0 && (
              <div className="banner calm" role="status">
                Nobody else is online. Messages you send now are kept on this computer and delivered when someone
                comes online.
              </div>
            )}

            <MessageList
              channelId={active.id}
              channelName={active.name}
              messages={state.messages[active.id] ?? []}
              awayFrom={state.divider[active.id] ?? null}
              hasMore={state.hasMore[active.id] ?? false}
              loaded={state.loaded[active.id] ?? false}
              loadingOlder={loadingOlder}
              onLoadOlder={loadOlder}
            />

            <Composer
              username={me?.name ?? "you"}
              channelName={active.name}
              disabled={false}
              onSend={send}
              onTyping={() => undefined}
            />
            <div className="typing" />
          </>
        ) : (
          <div className="room-empty">No channels yet.</div>
        )}
      </main>

      <aside className="present" aria-label="Members">
        <h2 className="rail-title">Online — {onlineOthers.length + (me ? 1 : 0)}</h2>
        <ul className="member-list">
          {state.members
            .filter((m) => m.online)
            .map((m) => (
              <li key={m.id} className="member online">
                <span className="dot" />
                <span className="member-name">{m.name}</span>
                {m.me && <span className="role">you</span>}
                {!m.me && m.creator && <span className="role">creator</span>}
              </li>
            ))}
        </ul>
        {others.some((m) => !m.online) && (
          <>
            <h2 className="rail-title">Offline — {others.filter((m) => !m.online).length}</h2>
            <ul className="member-list">
              {others
                .filter((m) => !m.online)
                .map((m) => (
                  <li key={m.id} className="member">
                    <span className="dot" />
                    <span className="member-name">{m.name}</span>
                    {m.creator && <span className="role">creator</span>}
                  </li>
                ))}
            </ul>
          </>
        )}
        {others.length === 0 && (
          <p className="field-hint present-hint">It's just you so far. Use Invite someone to bring a friend in.</p>
        )}
      </aside>

      {dialog === "channel" && (
        <NewChannelDialog
          bridge={bridge}
          onClose={() => setDialog(null)}
          onCreated={(channel) => {
            loadChannels().then(() => dispatch({ type: "open", channelId: channel.id }));
            setDialog(null);
          }}
        />
      )}
      {dialog === "invite" && <InviteDialog bridge={bridge} onClose={() => setDialog(null)} />}
      {dialog === "backup" && <BackupDialog bridge={bridge} onClose={() => setDialog(null)} />}
      {dialog === "settings" && (
        <SettingsDialog bridge={bridge} known={update} onBackup={() => setDialog("backup")} onClose={() => setDialog(null)} />
      )}
      {dialog === "rename" && (
        <RenameDialog bridge={bridge} current={me?.name ?? ""} onClose={() => setDialog(null)} />
      )}
    </div>
  );
}
