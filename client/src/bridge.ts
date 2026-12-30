import type {
  AppInfo,
  Channel,
  DeviceList,
  GroupInfo,
  FileSettings,
  Found,
  LinkPreview,
  Member,
  Message,
  MessagePage,
  NodeEvent,
  Storage,
  Status,
  UpdateInfo,
  ScreenOptions,
  ScreenPick,
  ScreenQuality,
  ScreenSound,
  ScreenStatus,
  SoundApp,
  VoiceLevels,
  VoiceSettings,
  VoiceSettingsView,
  VoiceState,
} from "./types";

/** Everything the UI can ask of the peer-to-peer node running in the desktop app. */
export interface Bridge {
  status(): Promise<Status>;
  createGroup(groupName: string, name: string): Promise<GroupInfo>;
  join(invite: string, name: string): Promise<string>;
  createInvite(hours: number): Promise<string>;
  channels(): Promise<Channel[]>;
  createChannel(name: string, voice?: boolean): Promise<Channel>;
  renameChannel(channel: string, name: string): Promise<void>;
  /** Erases the channel and its messages for everyone. */
  deleteChannel(channel: string): Promise<void>;
  orderChannels(channels: string[]): Promise<void>;
  setAdmin(member: string, admin: boolean): Promise<void>;
  /** Takes someone out of the group. They can come back with a new invite. */
  removeMember(member: string): Promise<void>;
  /** Erases the whole group for everyone. Owner only. */
  deleteGroup(): Promise<void>;
  /** Turning it off erases everything sent while it was on, for everyone. Owner only. */
  setAnonymous(on: boolean): Promise<void>;
  messages(channel: string, before?: { ts: number; id: string }, limit?: number): Promise<MessagePage>;
  /** `replies`: ids of up to 5 messages in the same channel. */
  send(channel: string, text: string, replies?: string[]): Promise<Message>;
  /** Your own messages only. */
  editMessage(id: string, text: string): Promise<void>;
  /** Erases one of your own messages for everyone. */
  deleteMessage(id: string): Promise<void>;
  pinMessage(id: string, pinned: boolean): Promise<void>;
  /** Pinned messages, the latest pin first. */
  pinned(channel: string): Promise<Message[]>;
  /** Messages with every word of `query`, in one channel or (null) in all of them. */
  search(query: string, channel: string | null): Promise<Found>;
  /** A desktop notification, unless the window is in front. */
  notify(title: string, body: string, channel: string): Promise<boolean>;
  /** Someone clicked a notification about this channel. */
  onOpenChannel(handler: (channel: string) => void): Promise<() => void>;
  members(): Promise<Member[]>;
  markRead(channel: string): Promise<void>;
  unread(): Promise<Record<string, number>>;
  setName(name: string): Promise<void>;
  /** A small picture's bytes (see lib/avatar). */
  setAvatar(bytes: Uint8Array): Promise<void>;
  removeAvatar(): Promise<void>;
  /** Call as you type; the app only tells the others now and then. */
  typing(channel: string): Promise<void>;
  exportIdentity(): Promise<string>;
  restoreIdentity(key: string): Promise<Status>;
  onEvent(handler: (event: NodeEvent) => void): Promise<() => void>;
  appInfo(): Promise<AppInfo>;
  checkUpdate(): Promise<UpdateInfo>;
  /** Downloads, verifies and installs the newest version, then restarts. */
  installUpdate(): Promise<void>;
  /** Saved appearance settings (JSON), or null the first time. */
  loadAppearance(): Promise<string | null>;
  saveAppearance(json: string): Promise<void>;
  /** Text size: zooms the whole window (1 = normal). */
  setZoom(scale: number): Promise<void>;
  // --- files
  /** The system file picker. Empty if cancelled. */
  pickFiles(): Promise<string[]>;
  sendFiles(channel: string, text: string, paths: string[], replies?: string[]): Promise<Message>;
  /** A pasted or dropped file, sent from memory. */
  sendBytes(channel: string, text: string, name: string, bytes: Uint8Array, replies?: string[]): Promise<Message>;
  /** Paths of files copied in a file manager. Empty if there are none. */
  clipboardFiles(): Promise<string[]>;
  /** A copied picture, as a PNG. */
  clipboardPicture(): Promise<Uint8Array | null>;
  /** The name and size of a file on this computer. */
  describeFile(path: string): Promise<{ name: string; size: number }>;
  download(hash: string): Promise<void>;
  /** A URL the window can show (pictures, videos), once the file is here. */
  fileUrl(hash: string): Promise<string | null>;
  /** A URL the window can play a video or audio file from. */
  mediaUrl(hash: string, mime: string): Promise<string | null>;
  fileHead(hash: string): Promise<string | null>;
  /** All of a text file, for copying. Fails if it's very big. */
  fileText(hash: string): Promise<string | null>;
  openFile(hash: string, name: string): Promise<void>;
  /** Asks where to save. False if cancelled. */
  saveFile(hash: string, name: string): Promise<boolean>;
  openFilesFolder(): Promise<void>;
  fileSettings(): Promise<FileSettings>;
  setFileSettings(settings: FileSettings): Promise<void>;
  storage(): Promise<Storage>;
  /** Removes downloads, not files you sent. */
  clearDownloads(): Promise<void>;
  linkPreview(url: string): Promise<LinkPreview | null>;
  backgroundUrl(): Promise<string | null>;
  /** Lets the person choose a background picture. Null if cancelled. */
  pickBackground(): Promise<string | null>;
  /** Opens a web link in the normal browser. */
  openUrl(url: string): Promise<void>;
  /** Fires when the window is about to go to a web page: it opens in the browser instead. */
  onLink(handler: (url: string) => void): Promise<() => void>;
  /**
   * Files dragged onto the window from the computer, with their paths. Null when
   * the window can't tell (in a plain browser), so the page handles drops itself.
   */
  onFileDrop: ((handler: (event: FileDrop) => void) => Promise<() => void>) | null;
  /** Fires when a startup check finds a newer version. */
  onUpdate(handler: (info: UpdateInfo) => void): Promise<() => void>;
  // --- voice
  voiceJoin(channel: string): Promise<VoiceState>;
  voiceLeave(): Promise<VoiceState>;
  /** Deafened also mutes you. */
  voiceSet(muted: boolean, deafened: boolean): Promise<VoiceState>;
  voiceState(): Promise<VoiceState>;
  /** Apps that are playing something. */
  voiceApps(): Promise<SoundApp[]>;
  /** Shares an app's sound with the call, or stops with null. */
  voiceShare(app: SoundApp | null): Promise<VoiceState>;

  // --- shared screens
  screenOptions(): Promise<ScreenOptions>;
  /** False when they changed their mind in the system's dialog. */
  screenStart(picked: ScreenPick, quality: ScreenQuality, sound: ScreenSound): Promise<boolean>;
  screenStop(): Promise<VoiceState>;
  screenStatus(): Promise<ScreenStatus | null>;
  /** Your share ended by itself. Says why, if something went wrong. */
  onScreenEnded(handler: (why: string | null) => void): Promise<() => void>;
  /**
   * Watches someone's screen. Each message is a compressed picture, or with
   * `decode`, one that's ready to show, decoded by the app on the graphics card
   * or the processor. A message of 1 byte: that doesn't work on this computer.
   */
  screenWatch(member: string, decode: "gpu" | "cpu" | null, frames: (message: ArrayBuffer) => void): Promise<void>;
  /** How many decoded pictures were shown, so no more pile up. */
  screenShown(count: number): Promise<void>;
  screenUnwatch(member: string): Promise<void>;
  windowFullscreen(on: boolean): Promise<void>;
  voiceDevices(): Promise<DeviceList>;
  voiceSettings(): Promise<VoiceSettingsView>;
  setVoiceSettings(settings: VoiceSettings): Promise<void>;
  /** 1 is normal, 0 silent, 2 twice as loud. */
  voiceSetVolume(member: string, volume: number): Promise<void>;
  /** Stop hearing someone, on this computer only. */
  voiceMutePerson(member: string, muted: boolean): Promise<void>;
  /** Settings → Voice: listen to the mic (and play it back with `hear`). */
  micTest(on: boolean, hear: boolean): Promise<void>;
  onVoiceLevels(handler: (levels: VoiceLevels) => void): Promise<() => void>;
}

export type FileDrop = { type: "over" } | { type: "leave" } | { type: "drop"; paths: string[] };

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function tauriBridge(): Promise<Bridge> {
  const { invoke, convertFileSrc, Channel: Pipe } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const asUrl = (path: string | null) => (path ? convertFileSrc(path) : null);
  return {
    status: () => invoke("status"),
    createGroup: (groupName, name) => invoke("create_group", { groupName, name }),
    join: (invite, name) => invoke("join", { invite, name }),
    createInvite: (hours) => invoke("create_invite", { hours }),
    channels: () => invoke("channels"),
    createChannel: (name, voice) => invoke("create_channel", { name, voice: voice ?? false }),
    renameChannel: (channel, name) => invoke("rename_channel", { channel, name }),
    deleteChannel: (channel) => invoke("delete_channel", { channel }),
    orderChannels: (channels) => invoke("order_channels", { channels }),
    setAdmin: (member, admin) => invoke("set_admin", { member, admin }),
    removeMember: (member) => invoke("remove_member", { member }),
    deleteGroup: () => invoke("delete_group"),
    setAnonymous: (on) => invoke("set_anonymous", { on }),
    messages: (channel, before, limit) =>
      invoke("messages", { channel, beforeTs: before?.ts ?? null, beforeId: before?.id ?? null, limit: limit ?? 50 }),
    send: (channel, text, replies) => invoke("send", { channel, text, replies: replies ?? [] }),
    editMessage: (id, text) => invoke("edit_message", { id, text }),
    deleteMessage: (id) => invoke("delete_message", { id }),
    pinMessage: (id, pinned) => invoke("pin_message", { id, pinned }),
    pinned: (channel) => invoke("pinned", { channel }),
    search: (query, channel) => invoke("search", { query, channel }),
    notify: (title, body, channel) => invoke("notify", { title, body, channel }),
    onOpenChannel: (handler) => listen<string>("wired-open", (e) => handler(e.payload)),
    members: () => invoke("members"),
    markRead: (channel) => invoke("mark_read", { channel }),
    unread: () => invoke("unread"),
    setName: (name) => invoke("set_name", { name }),
    setAvatar: (bytes) => invoke("set_avatar", bytes),
    removeAvatar: () => invoke("remove_avatar"),
    typing: (channel) => invoke("typing", { channel }),
    exportIdentity: () => invoke("export_identity"),
    restoreIdentity: (key) => invoke("restore_identity", { key }),
    onEvent: (handler) => listen<NodeEvent>("wired", (e) => handler(e.payload)),
    appInfo: () => invoke("app_info"),
    checkUpdate: () => invoke("check_update"),
    installUpdate: () => invoke("install_update"),
    loadAppearance: () => invoke("load_appearance"),
    saveAppearance: (json) => invoke("save_appearance", { json }),
    setZoom: (scale) => invoke("set_zoom", { scale }),
    pickFiles: () => invoke("pick_files"),
    sendFiles: (channel, text, paths, replies) =>
      invoke("send_files", { channel, text, paths, replies: replies ?? [] }),
    sendBytes: (channel, text, name, bytes, replies) =>
      invoke("send_bytes", bytes, {
        headers: {
          "x-channel": encodeURIComponent(channel),
          "x-text": encodeURIComponent(text),
          "x-name": encodeURIComponent(name),
          "x-replies": encodeURIComponent((replies ?? []).join(",")),
        },
      }),
    clipboardFiles: () => invoke("clipboard_files"),
    clipboardPicture: async () => {
      const bytes = new Uint8Array(await invoke<ArrayBuffer>("clipboard_picture"));
      return bytes.length > 0 ? bytes : null;
    },
    describeFile: (path) => invoke("describe_file", { path }),
    download: (hash) => invoke("download", { hash }),
    fileUrl: async (hash) => asUrl(await invoke<string | null>("file_path", { hash })),
    mediaUrl: (hash, mime) => invoke("media_url", { hash, mime }),
    fileHead: (hash) => invoke("file_head", { hash }),
    fileText: (hash) => invoke("file_text", { hash }),
    openFile: (hash, name) => invoke("open_file", { hash, name }),
    saveFile: (hash, name) => invoke("save_file", { hash, name }),
    openFilesFolder: () => invoke("open_files_folder"),
    fileSettings: () => invoke("file_settings"),
    setFileSettings: (settings) => invoke("set_file_settings", { settings }),
    storage: () => invoke("storage"),
    clearDownloads: () => invoke("clear_downloads"),
    linkPreview: (url) => invoke("link_preview", { url }),
    backgroundUrl: async () => asUrl(await invoke<string | null>("background_path")),
    pickBackground: async () => asUrl(await invoke<string | null>("pick_background")),
    openUrl: (url) => invoke("open_url", { url }),
    onLink: (handler) => listen<string>("wired-link", (e) => handler(e.payload)),
    onFileDrop: async (handler) => {
      const { getCurrentWebview } = await import("@tauri-apps/api/webview");
      return getCurrentWebview().onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "drop") handler({ type: "drop", paths: p.paths });
        else if (p.type === "leave") handler({ type: "leave" });
        else handler({ type: "over" });
      });
    },
    onUpdate: (handler) => listen<UpdateInfo>("wired-update", (e) => handler(e.payload)),
    voiceJoin: (channel) => invoke("voice_join", { channel }),
    voiceLeave: () => invoke("voice_leave"),
    voiceSet: (muted, deafened) => invoke("voice_set", { muted, deafened }),
    voiceState: () => invoke("voice_state"),
    voiceApps: () => invoke("voice_apps"),
    voiceShare: (app) => invoke("voice_share", { appToShare: app }),
    screenOptions: () => invoke("screen_options"),
    screenStart: (picked, quality, sound) => invoke("screen_start", { picked, quality, sound }),
    screenStop: () => invoke("screen_stop"),
    screenStatus: () => invoke("screen_status"),
    onScreenEnded: (handler) => listen<string | null>("wired-screen-ended", (e) => handler(e.payload)),
    screenWatch: (member, decode, handler) => {
      const frames = new Pipe<ArrayBuffer>();
      frames.onmessage = handler;
      return invoke("screen_watch", { member, decode, frames });
    },
    screenShown: (count) => invoke("screen_shown", { count }),
    screenUnwatch: (member) => invoke("screen_unwatch", { member }),
    windowFullscreen: (on) => invoke("window_fullscreen", { on }),
    voiceDevices: () => invoke("voice_devices"),
    voiceSettings: () => invoke("voice_settings"),
    setVoiceSettings: (settings) => invoke("set_voice_settings", { settings }),
    voiceSetVolume: (member, volume) => invoke("voice_set_volume", { member, volume }),
    voiceMutePerson: (member, muted) => invoke("voice_mute_person", { member, muted }),
    micTest: (on, hear) => invoke("mic_test", { on, hear }),
    onVoiceLevels: (handler) => listen<VoiceLevels>("wired-voice-levels", (e) => handler(e.payload)),
  };
}

/**
 * The real node inside the desktop app. During `npm run dev` in a plain browser,
 * an in-memory demo stands in so the UI can be worked on without the app.
 */
export async function getBridge(): Promise<Bridge | null> {
  if (inTauri()) return tauriBridge();
  if (import.meta.env.DEV) {
    const { demoBridge } = await import("./demo");
    return demoBridge(new URLSearchParams(location.search).get("demo"));
  }
  return null;
}

export function errorText(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return "Something went wrong. Try again.";
}
