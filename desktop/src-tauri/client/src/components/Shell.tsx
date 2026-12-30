import { coalesce } from "../lib/coalesce";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { errorText, type Bridge } from "../bridge";
import { HELP_LINES, MARKDOWN_GUIDE, parseCommand } from "../lib/commands";
import { initialState, reducer } from "../state";
import { expireTyping, startTyping, stopTyping, typingText, type Typing } from "../lib/typing";
import { MAX_REPLIES, type Channel, type Member, type Message, type MessagePage, type Status } from "../types";
import { screenId, type UpdateInfo, type VoiceLevels, type VoiceState } from "../types";
import { ScreenView } from "./ScreenView";
import { Dialog } from "./Dialog";
import { avatarHue, changeAppearance, currentAppearance } from "../lib/appearance";
import { gatherer, noticeFor, wantsNotice } from "../lib/notify";
import { BackupDialog, EditChannelDialog, InviteDialog, NewChannelDialog, ProfileDialog } from "./AdminDialogs";
import { BridgeContext, MembersContext, PersonContext, useAppearance } from "../lib/context";
import { MutedForMe, PersonCard } from "./PersonCard";
import { Composer } from "./Composer";
import { Wires } from "./Wires";
import { DeleteMessageDialog } from "./MessageDialogs";
import { jumpTo, MessageList, type MessageActions } from "./MessageList";
import { Missed } from "./Missed";
import { Pins } from "./Pins";
import { RemoveMemberDialog } from "./RemoveMemberDialog";
import { Search } from "./Search";
import { MAX_FILES, SendFilesDialog, type Outgoing } from "./SendFilesDialog";
import { SettingsDialog } from "./SettingsDialog";
import { HeadphonesIcon, MicIcon, MusicIcon, ScreenIcon, SpeakerIcon } from "./VoiceIcons";
import { VoiceButtons, VoiceRoom } from "./VoiceRoom";
import { Face } from "./Avatar";

const NO_VOICE: VoiceState = { channel: null, muted: false, deafened: false, members: [] };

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
  const rail = useRef<HTMLElement>(null);
  const [voice, setVoice] = useState<VoiceState>(NO_VOICE);
  const [levels, setLevels] = useState<VoiceLevels | null>(null);
  // Your own choices about other people: volume and mute, saved on this computer.
  const [volumes, setVolumes] = useState<Record<string, number>>({});
  const [mutedPeople, setMutedPeople] = useState<string[]>([]);
  /** Whose shared screen is open, and the space for it on the call screen. */
  const [watching, setWatching] = useState<string | null>(null);
  const [stage, setStage] = useState<HTMLElement | null>(null);
  const [person, setPerson] = useState<{ id: string; anchor: HTMLElement } | null>(null);
  // Who's typing where, and when we last said we are.
  const [typing, setTyping] = useState<Typing>({});
  const saidTyping = useRef(0);
  // Messages the next one will reply to, per channel.
  const [replying, setReplying] = useState<Record<string, Message[]>>({});
  const replyingNow = useRef(replying);
  replyingNow.current = replying;
  const [pins, setPins] = useState<Message[]>([]);
  const [editingMessage, setEditingMessage] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<Message | null>(null);
  const [outgoing, setOutgoing] = useState<Outgoing | null>(null);
  const [removing, setRemoving] = useState<Member | null>(null);
  const openPerson = useCallback((id: string, anchor: HTMLElement) => {
    setPerson((open) => (open?.id === id && open.anchor === anchor ? null : { id, anchor }));
  }, []);
  const closePerson = useCallback(() => setPerson(null), []);
  const live = useRef(state);
  live.current = state;

  // Catching up brings a message at a time: count them together.
  const loadUnread = useMemo(
    () => coalesce(() => bridge.unread().then((unread) => dispatch({ type: "unread", unread }))),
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
  const loadVoice = useCallback(
    () =>
      bridge
        .voiceState()
        .then(setVoice)
        .catch(() => undefined),
    [bridge],
  );

  const activeId = state.view?.kind === "channel" ? state.view.id : null;
  const isActive = useCallback((channel: string) => {
    const view = live.current.view;
    return view?.kind === "channel" && view.id === channel && !document.hidden;
  }, []);

  const loadPins = useCallback(
    (channel: string) =>
      bridge
        .pinned(channel)
        .then((list) => {
          const view = live.current.view;
          if (view?.kind === "channel" && view.id === channel) setPins(list);
        })
        .catch(() => undefined),
    [bridge],
  );

  const seen = useCallback((channel: string) => bridge.markRead(channel).then(loadUnread), [bridge, loadUnread]);

  // --- initial load and live events ---------------------------------------------
  useEffect(() => {
    dispatch({ type: "status", status });
  }, [status]);

  useEffect(() => {
    loadUnread().then(loadChannels);
    loadMembers();
    loadVoice();
    const notices = gatherer((messages) => {
      const notice = noticeFor(messages, live.current.channels);
      if (notice) bridge.notify(notice.title, notice.body, notice.channel).catch(() => undefined);
    });
    const unlisten = bridge.onEvent((event) => {
      dispatch({ type: "event", event });
      if (event.type === "channels") loadChannels().then(loadVoice);
      if (event.type === "members") loadMembers().then(loadVoice);
      if (event.type === "voice") loadVoice();
      if (event.type === "typing") setTyping((t) => startTyping(t, event.channel, event.member));
      if (event.type === "message") {
        setTyping((t) => stopTyping(t, event.message.channel, event.message.author.id));
        if (isActive(event.message.channel)) seen(event.message.channel);
        else loadUnread();
        if (wantsNotice(currentAppearance().notify, event.message)) notices.add(event.message);
        if (event.message.pinned) loadPins(event.message.channel);
      }
      if (event.type === "changed") {
        loadPins(event.message.channel);
        loadUnread(); // refreshes "While you were away"
      }
      if (event.type === "removed") {
        const { channel, id } = event;
        notices.drop((m) => m.id === id);
        loadPins(channel);
        loadUnread();
        setEditingMessage((open) => (open === id ? null : open));
        setReplying((all) =>
          all[channel]?.some((m) => m.id === id)
            ? { ...all, [channel]: all[channel].filter((m) => m.id !== id) }
            : all,
        );
      }
      if (event.type === "session_erased") {
        const gone = (m: Message) => m.session === event.session;
        notices.drop(gone);
        setPins((all) => all.filter((m) => !gone(m)));
        setDeleting((open) => (open && gone(open) ? null : open));
        setReplying((all) => Object.fromEntries(Object.entries(all).map(([c, list]) => [c, list.filter((m) => !gone(m))])));
        loadUnread();
      }
    });
    const openChannel = bridge.onOpenChannel((id) => {
      if (live.current.channels.some((c) => c.id === id && !c.voice)) dispatch({ type: "open", channelId: id });
    });
    const onVisible = () => {
      const view = live.current.view;
      if (!document.hidden && view?.kind === "channel") seen(view.id);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      unlisten.then((stop) => stop());
      openChannel.then((stop) => stop());
      notices.stop();
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [bridge, loadChannels, loadMembers, loadUnread, loadVoice, loadPins, isActive, seen]);

  useEffect(() => {
    setPins([]);
    setEditingMessage(null);
    if (activeId) loadPins(activeId);
  }, [activeId, loadPins]);

  useEffect(() => {
    bridge
      .voiceSettings()
      .then((s) => {
        setVolumes(s.volumes);
        setMutedPeople(s.muted_people);
      })
      .catch(() => undefined);
  }, [bridge]);

  function setVolume(id: string, volume: number) {
    setVolumes((v) => ({ ...v, [id]: volume }));
    bridge.voiceSetVolume(id, volume).catch(() => undefined);
  }

  function setMuted(id: string, muted: boolean) {
    setMutedPeople((list) => (muted ? [...list.filter((m) => m !== id), id] : list.filter((m) => m !== id)));
    bridge.voiceMutePerson(id, muted).catch(() => undefined);
  }

  // Your own share ended by itself: say so if something went wrong.
  const [notice, setNotice] = useState<string | null>(null);
  useEffect(() => {
    const stop = bridge.onScreenEnded(setNotice);
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  useEffect(() => {
    const stop = bridge.onVoiceLevels(setLevels);
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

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

  /** Scrolls to a message in any channel, loading older ones until it's there. */
  async function goTo(message: Message): Promise<boolean> {
    const channel = message.channel;
    const here = () => {
      const view = live.current.view;
      return view?.kind === "channel" && view.id === channel;
    };
    const drawn = () => new Promise((done) => setTimeout(done, 50));
    if (!here()) {
      dispatch({ type: "open", channelId: channel });
      await drawn();
      for (let i = 0; i < 100 && here() && !live.current.loaded[channel]; i++) await drawn();
      await drawn();
    }
    // A long list takes a while to draw.
    const jumpWhenDrawn = async () => {
      for (let i = 0; i < 100 && here(); i++) {
        if (jumpTo(message.id)) return true;
        await drawn();
      }
      return false;
    };
    if (live.current.messages[channel]?.some((m) => m.id === message.id)) return jumpWhenDrawn();

    // Collect the pages first, so the list is drawn once.
    let oldest = (live.current.messages[channel] ?? []).find((m) => !m.system);
    let more = live.current.hasMore[channel] ?? false;
    const older: Message[] = [];
    while (oldest && more && here() && older.length < 5000) {
      const page: MessagePage = await bridge.messages(channel, { ts: oldest.ts, id: oldest.id }, 200);
      older.unshift(...page.messages);
      oldest = page.messages[0];
      more = page.has_more;
      if (page.messages.some((m) => m.id === message.id)) {
        const all = { messages: older, has_more: more, first_unread: null };
        dispatch({ type: "history", channelId: channel, page: all, mode: "older" });
        return jumpWhenDrawn();
      }
    }
    return false;
  }

  const messageActions: MessageActions = {
    onReply: addReply,
    onPin: (m) => {
      bridge.pinMessage(m.id, !m.pinned).catch((err) => say(errorText(err)));
    },
    onEdit: (m) => setEditingMessage(m.id),
    onDelete: setDeleting,
    editing: editingMessage,
    onSaveEdit: (m, text) => {
      bridge
        .editMessage(m.id, text)
        .then(doneEditing)
        .catch((err) => say(errorText(err)));
    },
    onCancelEdit: doneEditing,
  };

  function doneEditing() {
    setEditingMessage(null);
    document.getElementById("composer-input")?.focus();
  }

  function editLast() {
    if (!activeId) return;
    const mine = (state.messages[activeId] ?? []).filter((m) => m.mine && !m.system);
    const last = mine[mine.length - 1];
    if (last) setEditingMessage(last.id);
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
        offer.current(channel, event.paths);
      }
    });
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  // Forget whoever went quiet.
  const anyoneTyping = Object.keys(typing).length > 0;
  useEffect(() => {
    if (!anyoneTyping) return;
    const timer = setInterval(() => setTyping((t) => expireTyping(t)), 1000);
    return () => clearInterval(timer);
  }, [anyoneTyping]);

  function typed() {
    const now = Date.now();
    if (!activeId || now - saidTyping.current < 1000) return;
    saidTyping.current = now;
    bridge.typing(activeId).catch(() => undefined);
  }

  function addReply(message: Message) {
    const list = replying[message.channel] ?? [];
    if (list.some((m) => m.id === message.id)) return;
    if (list.length >= MAX_REPLIES) {
      const text = `You can reply to up to ${MAX_REPLIES} messages at once.`;
      dispatch({ type: "system", channelId: message.channel, text });
      return;
    }
    setReplying({ ...replying, [message.channel]: [...list, message] });
    document.getElementById("composer-input")?.focus();
  }

  function setReplies(channel: string, list: Message[]) {
    setReplying((all) => ({ ...all, [channel]: list }));
  }

  /** Ids for the message being sent in `channel`, and a way to clear them once it went out. */
  function takeReplies(channel: string): [string[], () => void] {
    const ids = (replyingNow.current[channel] ?? []).map((m) => m.id);
    return [ids, () => setReplies(channel, [])];
  }

  async function attach() {
    if (!activeId) return;
    const paths = await bridge.pickFiles().catch((err) => {
      say(errorText(err));
      return [] as string[];
    });
    await offerFiles(activeId, paths);
  }

  async function pasteClipboard(): Promise<boolean> {
    if (!activeId) return false;
    try {
      const paths = await bridge.clipboardFiles();
      if (paths.length > 0) {
        await offerFiles(activeId, paths);
        return true;
      }
      const picture = await bridge.clipboardPicture();
      if (!picture) return false;
      await offerFiles(activeId, [new File([picture.slice()], `pasted-${Date.now()}.png`, { type: "image/png" })]);
    } catch (err) {
      say(errorText(err));
    }
    return true;
  }

  function sendInMemory(files: File[]) {
    if (!activeId) return;
    const fits = files.filter((file) => {
      if (file.size <= MAX_IN_MEMORY) return true;
      say(
        status.group?.anonymous
          ? `${file.name} is over 100 MB, too big for anonymity mode.`
          : `${file.name} is big. Use the + button to send it, so it doesn't have to fit in memory.`,
      );
      return false;
    });
    offerFiles(activeId, fits);
  }

  /** Every way of sending files ends up here: asks first, unless that's turned off. */
  async function offerFiles(channel: string, files: string[] | File[]) {
    if (files.length === 0) return;
    if (!currentAppearance().askFiles) return sendAll(channel, files.slice(0, MAX_FILES));
    try {
      const about = await Promise.all(
        files.slice(0, MAX_FILES).map(async (file) => {
          if (typeof file !== "string") return { source: file, name: file.name, size: file.size };
          return { source: file, ...(await bridge.describeFile(file)) };
        }),
      );
      // One question at a time: files that come while it's open are left out.
      setOutgoing((open) => open ?? { channel, files: about, dropped: files.length - about.length });
    } catch (err) {
      dispatch({ type: "system", channelId: channel, text: errorText(err) });
    }
  }
  const offer = useRef(offerFiles);
  offer.current = offerFiles;

  async function sendAll(channel: string, files: (string | File)[]) {
    const paths = files.filter((f) => typeof f === "string");
    const inMemory = files.filter((f) => typeof f !== "string");
    const deliver = async (go: (replies: string[]) => Promise<Message>) => {
      try {
        const [replies, sent] = takeReplies(channel);
        const message = await go(replies);
        sent();
        dispatch({ type: "event", event: { type: "message", message } });
      } catch (err) {
        dispatch({ type: "system", channelId: channel, text: errorText(err) });
      }
    };
    if (paths.length > 0) await deliver((replies) => bridge.sendFiles(channel, "", paths, replies));
    for (const file of inMemory) {
      const name = file.name || `pasted-${Date.now()}.${file.type.split("/")[1] ?? "bin"}`;
      await deliver(async (replies) =>
        bridge.sendBytes(channel, "", name, new Uint8Array(await file.arrayBuffer()), replies),
      );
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
        case "markdown":
          say(MARKDOWN_GUIDE);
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
      const [replies, sent] = takeReplies(activeId);
      const message: Message = await bridge.send(activeId, text, replies);
      sent();
      dispatch({ type: "event", event: { type: "message", message } });
    } catch (err) {
      say(errorText(err));
    }
  }

  // --- channel order (drag with the mouse) -----------------------------------------
  // Done with pointer events rather than HTML drag and drop, which the desktop
  // window reserves for files dropped from the computer.
  const kindOf = (id: string) => (live.current.channels.find((c) => c.id === id)?.voice ? "voice" : "text");

  function slotAt(y: number, id: string): number {
    const items = Array.from(
      rail.current?.querySelectorAll<HTMLElement>(`[data-channel][data-kind="${kindOf(id)}"]`) ?? [],
    );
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
      // Channels move within their own section; text ones stay above voice ones.
      const all = live.current.channels;
      const ids = all.map((c) => c.id);
      const kind = kindOf(start.id);
      const same = all.filter((c) => (c.voice ? "voice" : "text") === kind && c.id !== start.id).map((c) => c.id);
      same.splice(slotAt(e.clientY, start.id), 0, start.id);
      const text = kind === "text" ? same : all.filter((c) => !c.voice).map((c) => c.id);
      const voiced = kind === "voice" ? same : all.filter((c) => c.voice).map((c) => c.id);
      const next = [...text, ...voiced];
      if (next.join() === ids.join()) return;
      const byId = new Map(all.map((c) => [c.id, c]));
      dispatch({ type: "channels", channels: next.map((id) => byId.get(id)!) });
      bridge.orderChannels(next).catch((err) => {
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
  const textChannels = state.channels.filter((c) => !c.voice);
  const personMember = person ? (state.members.find((m) => m.id === person.id) ?? null) : null;
  const voiceChannels = state.channels.filter((c) => c.voice);
  const view = state.view;
  const screenOf = watching ? voice.members.find((m) => m.id === watching && m.screen && m.channel === voice.channel) : null;
  const voiceView = view?.kind === "voice" ? (state.channels.find((c) => c.id === view.id) ?? null) : null;
  const inVoice = voice.channel ? (state.channels.find((c) => c.id === voice.channel) ?? null) : null;

  async function openVoice(channel: Channel) {
    dispatch({ type: "open-voice", channelId: channel.id });
    if (voice.channel === channel.id) return;
    try {
      setVoice(await bridge.voiceJoin(channel.id));
    } catch (err) {
      const text = textChannels[0];
      if (text) dispatch({ type: "system", channelId: text.id, text: errorText(err) });
    }
  }

  function channelItem(channel: Channel, list: Channel[]) {
    const isVoice = !!channel.voice;
    const unread = isVoice ? 0 : (state.unread[channel.id] ?? 0);
    const current = isVoice ? voiceView?.id === channel.id : channel.id === activeId;
    // Where the line shows: before the channel that would end up after the dragged one.
    const sameKind = drag && list.some((c) => c.id === drag.id);
    const others = sameKind ? list.filter((c) => c.id !== drag!.id) : [];
    const lineBefore = sameKind && others[drag!.slot]?.id === channel.id;
    const lineAfter = sameKind && drag!.slot === others.length && others[others.length - 1]?.id === channel.id;
    const people = isVoice ? voice.members.filter((m) => m.channel === channel.id) : [];
    return (
      <li
        key={channel.id}
        data-channel={channel.id}
        data-kind={isVoice ? "voice" : "text"}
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
        <div className="channel-row">
          <button
            type="button"
            className={`channel${current ? " active" : ""}${unread ? " unread" : ""}${voice.channel === channel.id ? " joined" : ""}`}
            aria-current={current ? "page" : undefined}
            onClick={() => {
              if (justDragged.current) return;
              if (isVoice) openVoice(channel);
              else dispatch({ type: "open", channelId: channel.id });
            }}
          >
            {isVoice ? <SpeakerIcon size={14} /> : <span className="hash">#</span>}
            <span className="channel-name">{channel.name}</span>
            {unread > 0 && !current && <span className="badge">{unread > 99 ? "99+" : unread}</span>}
          </button>
          {canManage && (
            <button
              type="button"
              className="channel-edit"
              onClick={() => setEditing(channel.id)}
              aria-label={`Edit ${channel.name}`}
            >
              edit
            </button>
          )}
        </div>
        {people.length > 0 && (
          <ul className="voice-people">
            {people.map((m) => {
              const talking = m.me ? !!levels?.talking : !!levels?.speaking.includes(m.id);
              return (
                <li
                  key={m.id}
                  className={`voice-person${talking && !m.muted ? " talking" : ""}${m.sharing ? " shares" : ""}`}
                >
                  <button type="button" className="voice-person-who" onClick={(e) => openPerson(m.id, e.currentTarget)}>
                    <span className="voice-mini" style={{ "--hue": avatarHue(m.id) } as CSSProperties}>
                      <Face id={m.id} name={m.name} />
                    </span>
                    <span className="voice-person-name">{m.name}</span>
                  </button>
                  {mutedPeople.includes(m.id) && <MutedForMe />}
                  {m.deafened ? (
                    <span className="voice-state deafened" title="Deafened">
                      <HeadphonesIcon off size={12} />
                    </span>
                  ) : (
                    m.muted && (
                      <span className="voice-state muted" title="Muted">
                        <MicIcon off size={12} />
                      </span>
                    )
                  )}
                  {m.screen && (
                    <span className="voice-state shares-screen" title="Sharing their screen">
                      <ScreenIcon size={12} />
                    </span>
                  )}
                  {m.sharing && (
                    <span className="voice-shares">
                      <MusicIcon size={12} />
                      <span>{m.sharing}</span>
                    </span>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </li>
    );
  }

  return (
    <BridgeContext.Provider value={bridge}>
      <People open={openPerson} members={state.members}>
        <div className="shell">
          <nav className="rail" aria-label="Channels" ref={rail}>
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

            <div className={`channel-list${drag ? " reordering" : ""}`}>
              <h2 className="rail-title">Channels</h2>
              <ul className="channel-group">{textChannels.map((c) => channelItem(c, textChannels))}</ul>
              {voiceChannels.length > 0 && (
                <>
                  <h2 className="rail-title">Voice</h2>
                  <ul className="channel-group">{voiceChannels.map((c) => channelItem(c, voiceChannels))}</ul>
                </>
              )}
            </div>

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

            {inVoice && (
              <div className="voice-bar" role="status">
                <button
                  type="button"
                  className="voice-bar-where"
                  onClick={() => dispatch({ type: "open-voice", channelId: inVoice.id })}
                >
                  <span className={`voice-bar-lamp${levels?.problem ? " problem" : ""}`} />
                  <span>
                    <span className="voice-bar-title">{levels?.problem ? "No sound" : "Voice connected"}</span>
                    <span className="voice-bar-channel">{inVoice.name}</span>
                  </span>
                </button>
                <VoiceButtons bridge={bridge} voice={voice} />
              </div>
            )}

            <footer className="me">
              <button type="button" className="me-name" onClick={() => setDialog("rename")} title="Edit your profile">
                {me && (
                  <span className="me-face" style={{ "--hue": avatarHue(me.id) } as CSSProperties}>
                    <Face id={me.id} name={me.name} />
                  </span>
                )}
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

          {notice && (
            <Dialog title="Screen sharing stopped" onClose={() => setNotice(null)}>
              <p>{notice}</p>
              <div className="dialog-actions">
                <button type="button" className="primary" data-focus onClick={() => setNotice(null)}>
                  OK
                </button>
              </div>
            </Dialog>
          )}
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
            {!voiceView && <RoomBackground />}
            {dropping && <div className="drop-hint">Drop to send</div>}
            {screenOf && inVoice && (
              <ScreenView
                key={screenOf.id}
                bridge={bridge}
                member={screenOf.id}
                name={screenOf.name}
                sound={!!screenOf.screen?.sound}
                stage={voiceView?.id === inVoice.id ? stage : null}
                volume={volumes[screenId(screenOf.id)] ?? 1}
                muted={mutedPeople.includes(screenId(screenOf.id))}
                onVolume={(v) => setVolume(screenId(screenOf.id), v)}
                onMute={(m) => setMuted(screenId(screenOf.id), m)}
                onOpen={() => dispatch({ type: "open-voice", channelId: inVoice.id })}
                onClose={() => setWatching(null)}
              />
            )}
            {state.view?.kind === "missed" ? (
              <Missed
                bridge={bridge}
                channels={state.channels}
                unread={state.unread}
                onOpen={(id) => dispatch({ type: "open", channelId: id })}
              />
            ) : voiceView ? (
              <VoiceRoom
                bridge={bridge}
                channel={voiceView}
                voice={voice}
                levels={levels}
                channels={state.channels}
                volumes={volumes}
                mutedPeople={mutedPeople}
                onVolume={setVolume}
                onMute={setMuted}
                watching={screenOf ? watching : null}
                onWatch={setWatching}
                onStage={setStage}
                onError={(text) => textChannels[0] && dispatch({ type: "system", channelId: textChannels[0].id, text })}
              />
            ) : active ? (
              <>
                <header className="room-head">
                  <h1>
                    <span className="hash">#</span>
                    {active.name}
                  </h1>
                  <Search bridge={bridge} channel={active} channels={textChannels} onGoTo={goTo} />
                  <Pins key={active.id} pins={pins} onUnpin={messageActions.onPin} onGoTo={goTo} />
                </header>

                {status.group?.anonymous && (
                  <div className="banner calm" role="status">
                    Anonymity mode is on. What's sent now is erased for everyone when {me?.creator ? "you turn" : "the owner turns"}{" "}
                    it off.
                  </div>
                )}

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
                  actions={messageActions}
                />

                <Composer
                  username={me?.name ?? "you"}
                  channelName={active.name}
                  disabled={false}
                  onSend={send}
                  onTyping={typed}
                  onAttach={attach}
                  onPasteFiles={sendInMemory}
                  onPasteClipboard={pasteClipboard}
                  replies={replying[active.id] ?? []}
                  onRemoveReply={(id) => setReplies(active.id, (replying[active.id] ?? []).filter((m) => m.id !== id))}
                  onClearReplies={() => setReplies(active.id, [])}
                  members={state.members}
                  onEditLast={editLast}
                />
                <div className="typing" aria-live="polite">
                  {typingText(
                    Object.keys(typing[active.id] ?? {})
                      .map((id) => state.members.find((m) => m.id === id && !m.me)?.name)
                      .filter((name): name is string => Boolean(name)),
                  )}
                </div>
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
                  <MemberRow key={m.id} member={m} mutedForMe={mutedPeople.includes(m.id)} onOpen={openPerson} />
                ))}
            </ul>
            {others.some((m) => !m.online) && (
              <>
                <h2 className="rail-title">Offline — {others.filter((m) => !m.online).length}</h2>
                <ul className="member-list">
                  {others
                    .filter((m) => !m.online)
                    .map((m) => (
                      <MemberRow key={m.id} member={m} mutedForMe={mutedPeople.includes(m.id)} onOpen={openPerson} />
                    ))}
                </ul>
              </>
            )}
          </aside>

          {removing && <RemoveMemberDialog bridge={bridge} member={removing} onClose={() => setRemoving(null)} />}
          {outgoing && (
            <SendFilesDialog
              channelName={state.channels.find((c) => c.id === outgoing.channel)?.name ?? ""}
              outgoing={outgoing}
              onSend={(files, askAgain) => {
                setOutgoing(null);
                if (!askAgain) changeAppearance(bridge, { askFiles: false });
                sendAll(outgoing.channel, files);
              }}
              onClose={() => setOutgoing(null)}
            />
          )}
          {deleting && <DeleteMessageDialog bridge={bridge} message={deleting} onClose={() => setDeleting(null)} />}
          {dialog === "channel" && (
            <NewChannelDialog
              bridge={bridge}
              onClose={() => setDialog(null)}
              onCreated={(channel) => {
                loadChannels().then(() => {
                  if (channel.voice) dispatch({ type: "open-voice", channelId: channel.id });
                  else dispatch({ type: "open", channelId: channel.id });
                });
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
              ownedGroup={me?.creator ? status.group : null}
              inCall={!!voice.channel}
              onBackup={() => setDialog("backup")}
              onClose={() => setDialog(null)}
            />
          )}
          {editingChannel && (
            <EditChannelDialog bridge={bridge} channel={editingChannel} onClose={() => setEditing(null)} />
          )}
          {dialog === "rename" && me && <ProfileDialog bridge={bridge} me={me} onClose={() => setDialog(null)} />}
        </div>
        {person && personMember && (
          <PersonCard
            member={personMember}
            anchor={person.anchor}
            volume={volumes[person.id] ?? 1}
            mutedForMe={mutedPeople.includes(person.id)}
            canGrant={!!me?.creator}
            onVolume={(v) => setVolume(person.id, v)}
            onMute={(m) => setMuted(person.id, m)}
            onAdmin={(admin) => setAdmin(personMember, admin)}
            onRemove={
              me?.creator || (me?.admin && !personMember.creator && !personMember.admin)
                ? () => {
                    setRemoving(personMember);
                    closePerson();
                  }
                : undefined
            }
            onClose={closePerson}
          />
        )}
      </People>
    </BridgeContext.Provider>
  );
}

/** Who's in the group, and opening their card: for everything inside. */
function People({
  open,
  members,
  children,
}: {
  open: (id: string, anchor: HTMLElement) => void;
  members: Member[];
  children: ReactNode;
}) {
  return (
    <PersonContext.Provider value={open}>
      <MembersContext.Provider value={members}>{children}</MembersContext.Provider>
    </PersonContext.Provider>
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
  mutedForMe,
  onOpen,
}: {
  member: Member;
  mutedForMe: boolean;
  onOpen: (id: string, anchor: HTMLElement) => void;
}) {
  const role = member.me ? "you" : member.creator ? "owner" : member.admin ? "admin" : null;
  return (
    <li className={`member${member.online ? " online" : ""}`}>
      <button type="button" className="member-open" onClick={(e) => onOpen(member.id, e.currentTarget)}>
        <span className="member-face" style={{ "--hue": avatarHue(member.id) } as CSSProperties}>
          <Face id={member.id} name={member.name} />
          <span className="dot" />
        </span>
        <span className="member-name">{member.name}</span>
        {mutedForMe && <MutedForMe />}
        {role && <span className="role">{role}</span>}
      </button>
    </li>
  );
}
