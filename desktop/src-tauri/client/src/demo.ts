// In-memory stand-in for the desktop node, used only by `npm run dev` in a
// plain browser so the UI can be designed and checked without the app.
// `?demo=away` starts inside a group with messages that arrived while you were offline.

import type { Bridge } from "./bridge";
import type {
  FileSettings,
  Channel,
  FileView,
  Member,
  Message,
  NodeEvent,
  Status,
  VoiceLevels,
  VoiceSettings,
  VoiceState,
} from "./types";
import { sharedId } from "./types";
import { demoScreen } from "./lib/demoscreen";

/** A made-up picture, drawn here so the demo needs no image files. */
function demoPicture(): string {
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 400;
  const g = canvas.getContext("2d");
  if (!g) return "";
  const sky = g.createLinearGradient(0, 0, 0, 400);
  sky.addColorStop(0, "#1b2a4a");
  sky.addColorStop(1, "#e88d5a");
  g.fillStyle = sky;
  g.fillRect(0, 0, 640, 400);
  g.fillStyle = "#0b0f14";
  g.fillRect(0, 300, 640, 100);
  g.fillRect(150, 120, 8, 200);
  g.fillRect(110, 140, 90, 5);
  return canvas.toDataURL("image/png");
}

const DEMO_TEXT = `popcorn, the salted kind
two big bottles of something fizzy
an extension cord, because the one by the window is too short to reach the projector and the table at once
napkins`;

const DEMO_CODE = `use std::time::Duration;

/// Retries a connection until it works.
fn main() {
    let mut tries = 0;
    loop {
        tries += 1;
        if connect().is_ok() {
            println!("connected after {tries} tries");
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
`;

const DAY = 86_400_000;

export function demoBridge(preset: string | null): Bridge {
  const me = { id: "me", name: "you" };
  let status: Status = { id: me.id, name: null, group: null, joining: false, deleted_group: null, removed_from: null };
  let channels: Channel[] = [];
  let members: Member[] = [];
  const messages: Message[] = [];
  const read: Record<string, number> = {};
  let seq = 0;
  const listeners = new Set<(e: NodeEvent) => void>();
  /** Demo files: hash → where to show it from, and text for code. */
  const files = new Map<string, { url: string | null; text?: string; view: FileView }>();
  let background: string | null = null;
  let fileSeq = 0;
  // Voice: who's where, and pretend levels so the speaking glow can be seen.
  let voice: VoiceState = { channel: null, muted: false, deafened: false, members: [] };
  let voiceSettings: VoiceSettings = {
    input: null,
    output: null,
    cleanup: { echo: true, noise: true, strong: false, auto_volume: true },
    speech_check: true,
    sensitivity: null,
    volumes: {},
    muted_people: [],
  };
  const levelListeners = new Set<(l: VoiceLevels) => void>();
  let levelTimer: ReturnType<typeof setInterval> | null = null;
  function runLevels(on: boolean) {
    if (levelTimer) clearInterval(levelTimer);
    levelTimer = null;
    if (!on) {
      levelListeners.forEach((l) =>
        l({
          mic_db: -100,
          talking: false,
          threshold_db: -46,
          floor_db: -58,
          speech_db: null,
          speaking: [],
          problem: null,
        }),
      );
      return;
    }
    let t = 0;
    levelTimer = setInterval(() => {
      t += 1;
      const mic = voice.muted ? -100 : -60 + 30 * Math.max(0, Math.sin(t / 4)) + Math.random() * 6;
      const others = voice.members.filter((m) => !m.me && m.channel === voice.channel && !m.muted);
      const speaking = others.filter((_, i) => Math.sin(t / 7 + i * 2) > 0.3).map((m) => m.id);
      speaking.push(...others.filter((m) => m.sharing).map((m) => sharedId(m.id)));
      const threshold = voiceSettings.sensitivity ?? -46;
      levelListeners.forEach((l) =>
        l({
          mic_db: mic,
          talking: mic > threshold,
          threshold_db: threshold,
          floor_db: -58,
          speech_db: mic > threshold ? 12 + Math.random() * 6 : -15,
          speaking,
          problem: null,
        }),
      );
    }, 100);
  }
  let sharing: string | null = null;
  let ownScreen: { sound: boolean } | null = null;
  let stopDemoScreen: (() => void) | null = null;
  function setMe(channel: string | null) {
    if (!channel) sharing = null;
    const others = voice.members.filter((m) => !m.me);
    voice = {
      ...voice,
      channel,
      members: channel
        ? [{ id: me.id, name: me.name, channel, muted: voice.muted, deafened: voice.deafened, me: true, sharing, screen: ownScreen }, ...others]
        : others,
    };
  }

  function addFile(
    name: string,
    mime: string,
    size: number,
    url: string | null,
    ready: boolean,
    text?: string,
  ): FileView {
    fileSeq += 1;
    const view: FileView = {
      hash: fileSeq.toString(16).padStart(64, "0"),
      name,
      mime,
      size,
      state: ready ? "ready" : "remote",
      have: ready ? size : 0,
      risky: /\.(exe|sh|bat|msi)$/i.test(name),
    };
    files.set(view.hash, { url, text, view });
    return view;
  }

  function withFiles(m: Message, attached: FileView[]): Message {
    return { ...m, files: attached };
  }
  const emit = (e: NodeEvent) => listeners.forEach((l) => l(e));

  function msg(
    channel: string,
    author: { id: string; name: string },
    text: string,
    minutesAgo: number,
    lateBy = 0,
  ): Message {
    seq += 1;
    const ts = Date.now() - minutesAgo * 60_000;
    return {
      id: `m${String(seq).padStart(4, "0")}`,
      channel,
      author,
      text,
      ts,
      received_at: ts + lateBy * 60_000,
      late: lateBy > 1,
      mine: author.id === me.id,
      files: [],
    };
  }

  /** Quotes and @mentions, the way the core works them out. */
  function withReplies(m: Message, replies: string[] = []): Message {
    const quotes = [...new Set(replies)].slice(0, 5).map((id) => {
      const q = messages.find((x) => x.id === id);
      return q
        ? { id, author: q.author, text: q.text.replace(/\s+/g, " ").slice(0, 120), files: q.files.length }
        : { id, author: null, text: "", files: 0 };
    });
    const lower = m.text.toLowerCase();
    const mentions = members.filter((x) => !x.me && lower.includes(`@${x.name.toLowerCase()}`)).map((x) => x.id);
    return { ...m, replies: quotes, mentions, mentions_me: false };
  }

  function makeGroup(name: string, myName: string) {
    me.name = myName;
    status = {
      id: me.id,
      name: myName,
      group: { id: "g", name, created_by: me.id },
      joining: false,
      deleted_group: null,
      removed_from: null,
    };
    channels = [
      { id: "chat", name: "chat" },
      { id: "voice", name: "voice", voice: true },
    ];
    members = [
      { id: me.id, name: myName, online: true, me: true, creator: true, admin: false, joined: Date.now() - 20 * DAY },
    ];
  }

  if (preset === "away") {
    makeGroup("friends", "nova");
    channels.splice(1, 0, { id: "music", name: "music" }, { id: "builds", name: "builds" });
    channels.push({ id: "late-night", name: "late-night", voice: true });
    const kei = { id: "kei", name: "kei" };
    const mika = { id: "mika", name: "mika" };
    const rei = { id: "rei", name: "rei" };
    members.push(
      { id: kei.id, name: "kei", online: true, me: false, creator: false, admin: true, joined: Date.now() - 19 * DAY },
      { id: mika.id, name: "mika", online: false, me: false, creator: false, admin: false, joined: Date.now() - 7 * DAY },
      { id: "rei", name: "rei", online: true, me: false, creator: false, admin: false, joined: Date.now() - 2 * DAY },
    );
    // Made-up pictures (plain shapes) for two of them.
    const picture = (svg: string) =>
      addFile("avatar.svg", "image/svg+xml", svg.length, `data:image/svg+xml,${encodeURIComponent(svg)}`, true).hash;
    const keiPic = picture(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#1d3557"/><circle cx="32" cy="32" r="22" fill="none" stroke="#7fe7ec" stroke-width="3"/><circle cx="32" cy="32" r="11" fill="#e0344b"/></svg>`,
    );
    const reiPic = picture(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#2a2434"/><path d="M0 44 Q20 30 32 40 T64 28" stroke="#cfe3e0" stroke-width="2" fill="none"/><path d="M0 52 Q24 40 36 50 T64 40" stroke="#7fe7ec" stroke-width="2" fill="none"/><circle cx="46" cy="18" r="7" fill="#f3a6b1"/></svg>`,
    );
    members = members.map((m) => (m.id === kei.id ? { ...m, avatar: keiPic } : m.id === "rei" ? { ...m, avatar: reiPic } : m));
    // Someone typing, now and then.
    if (new URLSearchParams(location.search).has("typing")) {
      setInterval(() => {
        emit({ type: "typing", channel: "chat", member: kei.id });
        emit({ type: "typing", channel: "chat", member: "rei" });
      }, 2000);
    }
    voice.members = [
      { id: kei.id, name: "kei", channel: "voice", muted: false, deafened: false, me: false, sharing: "Music player", screen: { sound: true } },
      { id: "rei", name: "rei", channel: "voice", muted: true, deafened: false, me: false },
    ];
    messages.push(msg("chat", me, "going offline for a bit, back tonight", 600), msg("chat", kei, "ok, see you", 598));
    for (const c of channels) read[c.id] = seq;
    messages.push(
      msg("chat", kei, "server's been rock solid all day", 420, 400),
      msg("chat", mika, "found the fix for the fan noise on my old laptop", 300, 280),
      msg("chat", mika, "it was the thermal paste, 9 years old", 299, 279),
      msg("music", kei, "new playlist for late nights: https://example.org/playlist", 240, 230),
      msg("music", mika, "this one's good https://www.youtube.com/watch?v=demo", 200, 190),
      withFiles(msg("chat", kei, "the view from the roof tonight", 30), [
        addFile("roof.png", "image/png", 184_320, demoPicture(), true),
      ]),
      withFiles(msg("chat", mika, "here's the retry loop", 20), [
        addFile("retry.rs", "text/rust", DEMO_CODE.length, null, true, DEMO_CODE),
      ]),
      msg("chat", mika, "or inline: `cargo run --release`, and the whole thing:\n```rust\nlet tries = 3;\n```", 19),
      withFiles(msg("chat", kei, "whole season, grab it when you can", 10), [
        addFile("season-1.mkv", "video/x-matroska", 2.3 * 1024 ** 3, null, false),
        addFile("setup.exe", "application/x-msdownload", 48 * 1024 ** 2, null, false),
      ]),
      withFiles(msg("chat", rei, "what we still need", 8), [
        addFile("shopping list.txt", "text/plain", DEMO_TEXT.length, null, true, DEMO_TEXT),
      ]),
      msg("chat", kei, "you around later?", 5),
      msg(
        "chat",
        rei,
        "## movie night\n**friday**, after *everyone* is off work\n- bring snacks\n- ~~horror~~ comedy this time\n  - kei picks\n> last time was a mess\nthe ending: ||nobody gets out||",
        4,
      ),
    );
    // A reply to two messages that also mentions you.
    const fanFix = messages.find((m) => m.text.startsWith("found the fix"))!;
    const paste = messages.find((m) => m.text.startsWith("it was the thermal"))!;
    const text = `@${me.name} you had the same fan noise, try this`;
    const reply = withReplies(msg("chat", mika, text, 3), [fanFix.id, paste.id]);
    messages.push({ ...reply, mentions: members.filter((x) => x.me).map((x) => x.id), mentions_me: true });
  }

  let pins: string[] = [];
  let fileSettings: FileSettings = { auto: "small", limit: 2 * 1024 ** 3 };
  let stored = { downloads: 734 * 1024 ** 2, sent: 128 * 1024 ** 2 };
  const unread = () => {
    const counts: Record<string, number> = {};
    for (const m of messages) {
      if (!m.mine && Number(m.id.slice(1)) > (read[m.channel] ?? 0)) counts[m.channel] = (counts[m.channel] ?? 0) + 1;
    }
    return counts;
  };

  return {
    status: async () => status,
    createGroup: async (name, myName) => {
      makeGroup(name, myName);
      emit({ type: "group" });
      return status.group!;
    },
    join: async () => {
      throw "The demo can't join real groups. Use the desktop app.";
    },
    createInvite: async () => "wired1eyJkZW1vIjoidGhpcyBpbnZpdGUgaXMgb25seSBmb3IgdGhlIGRlbW8ifQ",
    channels: async () => channels,
    createChannel: async (name, isVoice) => {
      const channel = { id: name, name, voice: !!isVoice };
      channels = [...channels, channel];
      emit({ type: "channels" });
      return channel;
    },
    renameChannel: async (id, name) => {
      channels = channels.map((c) => (c.id === id ? { ...c, name } : c));
      emit({ type: "channels" });
    },
    deleteChannel: async (id) => {
      const target = channels.find((c) => c.id === id);
      if (!target?.voice && channels.filter((c) => !c.voice).length <= 1)
        throw "A group needs at least one text channel.";
      channels = channels.filter((c) => c.id !== id);
      emit({ type: "channels" });
    },
    orderChannels: async (ids) => {
      channels = ids.map((id) => channels.find((c) => c.id === id)!).filter(Boolean);
      emit({ type: "channels" });
    },
    setAdmin: async (id, admin) => {
      members = members.map((m) => (m.id === id ? { ...m, admin } : m));
      emit({ type: "members" });
    },
    removeMember: async (id) => {
      members = members.filter((m) => m.id !== id);
      voice.members = voice.members.filter((m) => m.id !== id);
      emit({ type: "members" });
    },
    search: async (query, channel) => {
      const plain = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
      const words = plain(query).split(/\s+/).filter(Boolean);
      const hits = messages
        .filter((m) => words.length > 0 && (channel === null || m.channel === channel))
        .filter((m) => words.every((w) => plain([m.text, ...m.files.map((f) => f.name)].join("\n")).includes(w)))
        .sort((a, b) => b.ts - a.ts);
      return { messages: hits.slice(0, 50), more: hits.length > 50 };
    },
    setAnonymous: async (on) => {
      if (!status.group) return;
      const session = status.group.anonymous;
      status = { ...status, group: { ...status.group, anonymous: on ? `s${++seq}` : null } };
      emit({ type: "group" });
      if (on || !session) return;
      for (let i = messages.length - 1; i >= 0; i--) if (messages[i].session === session) messages.splice(i, 1);
      emit({ type: "session_erased", session });
    },
    deleteGroup: async () => {
      status = { ...status, group: null, deleted_group: status.group?.name ?? null };
      channels = [];
      members = [];
      messages.length = 0;
      emit({ type: "group" });
    },
    messages: async (channel, before, limit = 50) => {
      const all = messages
        .filter((m) => m.channel === channel)
        .sort((a, b) => a.ts - b.ts || a.id.localeCompare(b.id))
        .filter((m) => !before || m.ts < before.ts || (m.ts === before.ts && m.id < before.id));
      const page = all.slice(-limit);
      const firstUnread = all.find((m) => !m.mine && Number(m.id.slice(1)) > (read[channel] ?? 0));
      return { messages: page, has_more: all.length > page.length, first_unread: firstUnread?.id ?? null };
    },
    send: async (channel, text, replies) => {
      const m = { ...withReplies(msg(channel, me, text, 0), replies), session: status.group?.anonymous };
      messages.push(m);
      read[channel] = seq;
      emit({ type: "message", message: m });
      return m;
    },
    editMessage: async (id, text) => {
      const i = messages.findIndex((m) => m.id === id);
      const m = messages[i];
      messages[i] = { ...withReplies({ ...m, text }), replies: m.replies, edited: Date.now() };
      emit({ type: "changed", message: messages[i] });
    },
    deleteMessage: async (id) => {
      const i = messages.findIndex((m) => m.id === id);
      const [gone] = messages.splice(i, 1);
      pins = pins.filter((p) => p !== id);
      emit({ type: "removed", channel: gone.channel, id });
    },
    pinMessage: async (id, pinned) => {
      const i = messages.findIndex((m) => m.id === id);
      messages[i] = { ...messages[i], pinned };
      pins = pinned ? [id, ...pins] : pins.filter((p) => p !== id);
      emit({ type: "changed", message: messages[i] });
    },
    pinned: async (channel) =>
      pins.map((id) => messages.find((m) => m.id === id)!).filter((m) => m.channel === channel),
    notify: async (title, body) => {
      console.info(`notification: ${title} | ${body}`);
      return true;
    },
    onOpenChannel: async () => () => undefined,
    members: async () => members,
    markRead: async (channel) => {
      read[channel] = seq;
    },
    unread: async () => unread(),
    setName: async (name) => {
      me.name = name;
      status = { ...status, name };
      members = members.map((m) => (m.me ? { ...m, name } : m));
      emit({ type: "members" });
    },
    setAvatar: async (bytes) => {
      const url = URL.createObjectURL(new Blob([bytes.slice()], { type: "image/png" }));
      const view = addFile("avatar.png", "image/png", bytes.length, url, true);
      members = members.map((m) => (m.me ? { ...m, avatar: view.hash } : m));
      emit({ type: "members" });
    },
    removeAvatar: async () => {
      members = members.map((m) => (m.me ? { ...m, avatar: null } : m));
      emit({ type: "members" });
    },
    typing: async () => undefined,
    exportIdentity: async () => "wired-key1:0000000000000000000000000000000000000000000000000000000000000000",
    restoreIdentity: async () => status,
    onEvent: async (handler) => {
      listeners.add(handler);
      return () => listeners.delete(handler);
    },
    appInfo: async () => ({ version: "0.1.0", can_update: true, reason: null, last_check: null }),
    checkUpdate: async () => {
      await new Promise((r) => setTimeout(r, 400));
      return {
        current: "0.1.0",
        latest: "0.2.0",
        available: true,
        notes: "Images in messages and faster catch-up after being offline.",
        date: "2026-12-20",
        can_install: true,
        reason: null,
      };
    },
    installUpdate: async () => {
      await new Promise((r) => setTimeout(r, 1500));
      throw "The demo can't install updates. Use the desktop app.";
    },
    loadAppearance: async () => localStorage.getItem("wired-demo-appearance"),
    saveAppearance: async (json) => localStorage.setItem("wired-demo-appearance", json),
    setZoom: async (scale) => {
      document.body.style.zoom = String(scale);
    },
    onUpdate: async () => () => undefined,
    pickFiles: async () => [],
    sendFiles: async () => {
      throw "The demo can't read files from your computer. Drop or paste one instead.";
    },
    sendBytes: async (channel, text, name, bytes, replies) => {
      const mime = name.endsWith(".png")
        ? "image/png"
        : name.endsWith(".jpg")
          ? "image/jpeg"
          : "application/octet-stream";
      const url = URL.createObjectURL(new Blob([bytes.slice()], { type: mime }));
      const m = withFiles(msg(channel, me, text, 0), [addFile(name, mime, bytes.length, url, true)]);
      Object.assign(m, withReplies(m, replies));
      messages.push(m);
      read[channel] = seq;
      emit({ type: "message", message: m });
      return m;
    },
    clipboardFiles: async () => [],
    clipboardPicture: async () => null,
    describeFile: async (path) => ({ name: path.split("/").pop() ?? path, size: 0 }),
    download: async (hash) => {
      const file = files.get(hash);
      if (!file) return;
      let have = 0;
      const step = () => {
        have = Math.min(file.view.size, have + file.view.size / 12);
        const done = have >= file.view.size;
        file.view = { ...file.view, have, state: done ? "ready" : "downloading" };
        emit({ type: "file", hash, state: file.view.state, have, size: file.view.size, error: null });
        if (!done) setTimeout(step, 300);
      };
      step();
    },
    fileUrl: async (hash) => files.get(hash)?.url ?? null,
    openUrl: async (url) => {
      window.open(url, "_blank", "noopener");
    },
    onLink: async () => () => undefined,
    onFileDrop: null,
    mediaUrl: async (hash) => files.get(hash)?.url ?? null,
    fileHead: async (hash) => files.get(hash)?.text ?? null,
    fileText: async (hash) => files.get(hash)?.text ?? null,
    openFile: async () => {
      throw "The demo can't open files. Use the desktop app.";
    },
    saveFile: async () => false,
    openFilesFolder: async () => undefined,
    fileSettings: async () => fileSettings,
    setFileSettings: async (next) => {
      fileSettings = next;
    },
    storage: async () => stored,
    clearDownloads: async () => {
      stored = { ...stored, downloads: 0 };
    },
    linkPreview: async (url) => ({
      url,
      site: new URL(url).hostname,
      title: "Late nights: a playlist for staying up",
      description: "Forty tracks of ambient, trip-hop and static. Updated every Sunday.",
      image: demoPicture(),
      video: url.includes("youtu"),
    }),
    backgroundUrl: async () => background,
    pickBackground: async () => {
      background = demoPicture();
      return background;
    },
    voiceJoin: async (channel) => {
      setMe(channel);
      runLevels(true);
      emit({ type: "voice" });
      return voice;
    },
    voiceLeave: async () => {
      setMe(null);
      runLevels(false);
      emit({ type: "voice" });
      return voice;
    },
    voiceSet: async (muted, deafened) => {
      voice = { ...voice, muted: muted || deafened, deafened };
      setMe(voice.channel);
      emit({ type: "voice" });
      return voice;
    },
    voiceState: async () => voice,
    voiceApps: async () => [
      { id: "browser", name: "Firefox" },
      { id: "player", name: "Music player" },
    ],
    screenOptions: async () => ({
      system_asks: false,
      screens: [{ id: "1", name: "Display 1 (1920×1080)" }],
      windows: [{ id: "2", name: "Notes" }],
    }),
    screenStart: async (_picked, _quality, sound) => {
      ownScreen = { sound: sound !== "none" };
      setMe(voice.channel);
      emit({ type: "voice" });
      return true;
    },
    screenStop: async () => {
      ownScreen = null;
      setMe(voice.channel);
      emit({ type: "voice" });
      return voice;
    },
    screenStatus: async () => ({ viewers: 2, by: "GPU", width: 1920, height: 1080, fps: 60 }),
    onScreenEnded: async () => () => undefined,
    screenShown: async () => undefined,
    screenWatch: async (_member, _decoded, frames) => {
      stopDemoScreen?.();
      stopDemoScreen = demoScreen(frames);
    },
    screenUnwatch: async () => {
      stopDemoScreen?.();
      stopDemoScreen = null;
    },
    windowFullscreen: async () => undefined,
    voiceShare: async (app) => {
      sharing = app?.name ?? null;
      setMe(voice.channel);
      emit({ type: "voice" });
      return voice;
    },
    voiceDevices: async () => ({
      inputs: ["Built-in Microphone", "USB Headset"],
      outputs: ["Speakers", "USB Headset"],
      default_input: "Built-in Microphone",
      default_output: "Speakers",
    }),
    voiceSettings: async () => ({ ...voiceSettings, echo_available: true }),
    setVoiceSettings: async (settings) => {
      voiceSettings = settings;
    },
    voiceMutePerson: async (member, muted) => {
      const rest = voiceSettings.muted_people.filter((m) => m !== member);
      voiceSettings = { ...voiceSettings, muted_people: muted ? [...rest, member] : rest };
    },
    voiceSetVolume: async (member, volume) => {
      voiceSettings = { ...voiceSettings, volumes: { ...voiceSettings.volumes, [member]: volume } };
    },
    micTest: async (on) => {
      if (!voice.channel) runLevels(on);
    },
    onVoiceLevels: async (handler) => {
      // Each subscription gets its own entry, even for the same handler.
      const own = (l: VoiceLevels) => handler(l);
      levelListeners.add(own);
      return () => levelListeners.delete(own);
    },
  };
}
