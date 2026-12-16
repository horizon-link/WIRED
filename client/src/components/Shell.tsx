import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import { HELP_LINES, parseCommand } from "../lib/commands";
import { initialState, reducer } from "../state";
import type { Member, Message, Status, UpdateInfo } from "../types";
import { BackupDialog, EditChannelDialog, InviteDialog, NewChannelDialog, RenameDialog } from "./AdminDialogs";
import { BridgeContext, useAppearance } from "../lib/context";
import { Composer } from "./Composer";
import { Wires } from "./Wires";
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
  const [editing, setEditing] = useState<string | null>(null);
  /** Channel being dragged, and the gap it would drop into (among the others). */
  const [drag, setDrag] = useState<{ id: string; slot: number } | null>(null);
  const dragStart = useRef<{ id: string; y: number; moved: boolean } | null>(null);
  const justDragged = useRef(false);
  const channelList = useRef<HTMLUListElement>(null);
  const live = useRef(state);
  live.current = state;

  const loadUnread = useCallback(
    () => bridge.unread().then((unread) => dispatch({ type: "unread", unread })),
    [bridge],
  );
  const loadChannels = useCallback(
    () => bridge.channels().then((channels) => dispatch({ type: "channels", channels })),
    [bridge],
  );
  const loadMembers = useCallback(
    () => bridge.members().then((members) => dispatch({ type: "members", members })),
    [bridge],
  );

  const activeId = state.view?.kind === "channel" ? state.view.id : null;
  const isActive = useCallback((channel: string) => {
    const view = live.current.view;
    return view?.kind === "channel" && view.id === channel && !document.hidden;
  }, []);

  const seen = useCallback((channel: string) => bridge.markRead(channel).then(loadUnread), [bridge, loadUnread]);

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

  // --- sending ------------------------------------------------------------------------
  const active = state.channels.find((c) => c.id === activeId) ?? null;

  function say(text: string) {
    if (activeId) dispatch({ type: "system", channelId: activeId, text });
  }

  // --- files ------------------------------------------------------------------------
  /** Files from memory (pasted or dropped) go through as bytes, so keep them modest. */
  const MAX_IN_MEMORY = 100 * 1024 * 1024;
  const [dropping, setDropping] = useState(false);

  // Files dragged in from the computer: the desktop window hands over their
  // paths, so even huge files go through without being read into memory.
  useEffect(() => {
    if (!bridge.onFileDrop) return;
    const stop = bridge.onFileDrop((event) => {
      const channel = live.current.view?.kind === "channel" ? live.current.view.id : null;
      if (event.type === "over") setDropping(Boolean(channel));
      else if (event.type === "leave") setDropping(false);
      else {
        setDropping(false);
        if (!channel || event.paths.length === 0) return;
        bridge
          .sendFiles(channel, "", event.paths.slice(0, 10))
          .then((message) => dispatch({ type: "event", event: { type: "message", message } }))
          .catch((err) => dispatch({ type: "system", channelId: channel, text: errorText(err) }));
      }
    });
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  async function attach() {
    if (!activeId) return;
    const paths = await bridge.pickFiles().catch((err) => {
      say(errorText(err));
      return [] as string[];
    });
    if (paths.length === 0) return;
    try {
      const message = await bridge.sendFiles(activeId, "", paths);
      dispatch({ type: "event", event: { type: "message", message } });
    } catch (err) {
      say(errorText(err));
    }
  }

  async function pasteClipboard(): Promise<boolean> {
    if (!activeId) return false;
    try {
      const message = await bridge.pasteClipboard(activeId);
      if (!message) return false;
      dispatch({ type: "event", event: { type: "message", message } });
      return true;
    } catch (err) {
      say(errorText(err));
      return true;
    }
  }

  async function sendInMemory(files: File[]) {
    if (!activeId) return;
    for (const file of files) {
      if (file.size > MAX_IN_MEMORY) {
        say(`${file.name} is big. Use the + button to send it, so it doesn't have to fit in memory.`);
        continue;
      }
      try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const name = file.name || `pasted-${Date.now()}.${file.type.split("/")[1] ?? "bin"}`;
        const message = await bridge.sendBytes(activeId, "", name, bytes);
        dispatch({ type: "event", event: { type: "message", message } });
      } catch (err) {
        say(errorText(err));
      }
    }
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

  // --- channel order (drag with the mouse) -----------------------------------------
  // Done with pointer events rather than HTML drag and drop, which the desktop
  // window reserves for files dropped from the computer.
  function slotAt(y: number, id: string): number {
    const items = Array.from(channelList.current?.querySelectorAll<HTMLElement>("[data-channel]") ?? []);
    return items
      .filter((el) => el.dataset.channel !== id)
      .filter((el) => {
        const r = el.getBoundingClientRect();
        return r.top + r.height / 2 < y;
      }).length;
  }

  useEffect(() => {
    function move(e: PointerEvent) {
      const start = dragStart.current;
      if (!start) return;
      if (!start.moved && Math.abs(e.clientY - start.y) < 5) return;
      start.moved = true;
      setDrag({ id: start.id, slot: slotAt(e.clientY, start.id) });
    }
    function up(e: PointerEvent) {
      const start = dragStart.current;
      dragStart.current = null;
      if (!start?.moved) return;
      justDragged.current = true;
      setTimeout(() => (justDragged.current = false), 0);
      setDrag(null);
      const ids = live.current.channels.map((c) => c.id);
      const others = ids.filter((id) => id !== start.id);
      others.splice(slotAt(e.clientY, start.id), 0, start.id);
      if (others.join() === ids.join()) return;
      const byId = new Map(live.current.channels.map((c) => [c.id, c]));
      dispatch({ type: "channels", channels: others.map((id) => byId.get(id)!) });
      bridge.orderChannels(others).catch((err) => {
        loadChannels();
        say(errorText(err));
      });
    }
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
  }, [bridge]);

  // --- render ---------------------------------------------------------------------------
  function setAdmin(member: Member, admin: boolean) {
    bridge.setAdmin(member.id, admin).catch((err) => say(errorText(err)));
  }

  const me = state.members.find((m) => m.me);
  const canManage = !!me && (me.creator || me.admin);
  const editingChannel = state.channels.find((c) => c.id === editing) ?? null;
  const others = state.members.filter((m) => !m.me);
  const onlineOthers = others.filter((m) => m.online);
  const lamp = onlineOthers.length > 0 ? "online" : "alone";

  return (
    <BridgeContext.Provider value={bridge}>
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
          <ul className={`channel-list${drag ? " reordering" : ""}`} ref={channelList}>
            {state.channels.map((channel) => {
              const unread = state.unread[channel.id] ?? 0;
              const current = channel.id === activeId;
              // Where the line shows: before the channel that would end up after the dragged one.
              const others = drag ? state.channels.filter((c) => c.id !== drag.id) : [];
              const lineBefore = drag && others[drag.slot]?.id === channel.id;
              const lineAfter = drag && drag.slot === others.length && others[others.length - 1]?.id === channel.id;
              return (
                <li
                  key={channel.id}
                  data-channel={channel.id}
                  className={[
                    "channel-item",
                    canManage && "movable",
                    drag?.id === channel.id && "dragging",
                    lineBefore && "line-before",
                    lineAfter && "line-after",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  onPointerDown={(e) => {
                    if (!canManage || e.button !== 0 || (e.target as Element).closest(".channel-edit")) return;
                    dragStart.current = { id: channel.id, y: e.clientY, moved: false };
                  }}
                >
                  <button
                    type="button"
                    className={`channel${current ? " active" : ""}${unread ? " unread" : ""}`}
                    aria-current={current ? "page" : undefined}
                    onClick={() => !justDragged.current && dispatch({ type: "open", channelId: channel.id })}
                  >
                    <span className="hash">#</span>
                    <span className="channel-name">{channel.name}</span>
                    {unread > 0 && !current && <span className="badge">{unread > 99 ? "99+" : unread}</span>}
                  </button>
                  {canManage && (
                    <button
                      type="button"
                      className="channel-edit"
                      onClick={() => setEditing(channel.id)}
                      aria-label={`Edit #${channel.name}`}
                    >
                      edit
                    </button>
                  )}
                </li>
              );
            })}
          </ul>

          <div className="admin-actions">
            <button type="button" className="ghost" onClick={() => setDialog("invite")}>
              Invite someone
            </button>
            {canManage && (
              <button type="button" className="ghost" onClick={() => setDialog("channel")}>
                New channel
              </button>
            )}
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

        <main
          className={`room${dropping ? " dropping" : ""}`}
          onDragOver={(e) => {
            // In the desktop app the window handles file drops (above).
            if (bridge.onFileDrop || !e.dataTransfer.types.includes("Files") || !active) return;
            e.preventDefault();
            setDropping(true);
          }}
          onDragLeave={(e) => {
            if (e.currentTarget === e.target) setDropping(false);
          }}
          onDrop={(e) => {
            if (bridge.onFileDrop || !e.dataTransfer.files.length) return;
            e.preventDefault();
            setDropping(false);
            sendInMemory(Array.from(e.dataTransfer.files));
          }}
        >
          <RoomBackground />
          {dropping && <div className="drop-hint">Drop to send</div>}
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
                  Nobody's online. Your messages will go out when someone comes back.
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
                onAttach={attach}
                onPasteFiles={sendInMemory}
                onPasteClipboard={pasteClipboard}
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
                <MemberRow key={m.id} member={m} canGrant={!!me?.creator} onAdmin={setAdmin} />
              ))}
          </ul>
          {others.some((m) => !m.online) && (
            <>
              <h2 className="rail-title">Offline — {others.filter((m) => !m.online).length}</h2>
              <ul className="member-list">
                {others
                  .filter((m) => !m.online)
                  .map((m) => (
                    <MemberRow key={m.id} member={m} canGrant={!!me?.creator} onAdmin={setAdmin} />
                  ))}
              </ul>
            </>
          )}
          {others.length === 0 && <p className="field-hint present-hint">Just you for now.</p>}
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
          <SettingsDialog
            bridge={bridge}
            known={update}
            ownedGroup={me?.creator ? (status.group?.name ?? null) : null}
            onBackup={() => setDialog("backup")}
            onClose={() => setDialog(null)}
          />
        )}
        {editingChannel && (
          <EditChannelDialog bridge={bridge} channel={editingChannel} onClose={() => setEditing(null)} />
        )}
        {dialog === "rename" && (
          <RenameDialog bridge={bridge} current={me?.name ?? ""} onClose={() => setDialog(null)} />
        )}
      </div>
    </BridgeContext.Provider>
  );
}

/** The faded picture behind the messages, when turned on in Appearance. */
function RoomBackground() {
  const { background } = useAppearance();
  if (background === "off") return null;
  return (
    <div className="room-bg" aria-hidden="true">
      {background === "theme" && <Wires />}
    </div>
  );
}

function MemberRow({
  member,
  canGrant,
  onAdmin,
}: {
  member: Member;
  /** You own the group, so you can make others admins. */
  canGrant: boolean;
  onAdmin: (member: Member, admin: boolean) => void;
}) {
  const role = member.me ? "you" : member.creator ? "owner" : member.admin ? "admin" : null;
  return (
    <li className={`member${member.online ? " online" : ""}`}>
      <span className="dot" />
      <span className="member-name">{member.name}</span>
      {role && <span className="role">{role}</span>}
      {canGrant && !member.me && (
        <button type="button" className="member-action" onClick={() => onAdmin(member, !member.admin)}>
          {member.admin ? "remove admin" : "make admin"}
        </button>
      )}
    </li>
  );
}
