import type { AppInfo, Channel, GroupInfo, Member, Message, MessagePage, NodeEvent, Status, UpdateInfo } from "./types";

/** Everything the UI can ask of the peer-to-peer node running in the desktop app. */
export interface Bridge {
  status(): Promise<Status>;
  createGroup(groupName: string, name: string): Promise<GroupInfo>;
  join(invite: string, name: string): Promise<string>;
  createInvite(hours: number): Promise<string>;
  channels(): Promise<Channel[]>;
  createChannel(name: string): Promise<Channel>;
  renameChannel(channel: string, name: string): Promise<void>;
  /** Erases the channel and its messages for everyone. */
  deleteChannel(channel: string): Promise<void>;
  orderChannels(channels: string[]): Promise<void>;
  setAdmin(member: string, admin: boolean): Promise<void>;
  /** Erases the whole group for everyone. Owner only. */
  deleteGroup(): Promise<void>;
  messages(channel: string, before?: { ts: number; id: string }, limit?: number): Promise<MessagePage>;
  send(channel: string, text: string): Promise<Message>;
  members(): Promise<Member[]>;
  markRead(channel: string): Promise<void>;
  unread(): Promise<Record<string, number>>;
  setName(name: string): Promise<void>;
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
  /** Fires when a startup check finds a newer version. */
  onUpdate(handler: (info: UpdateInfo) => void): Promise<() => void>;
}

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function tauriBridge(): Promise<Bridge> {
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  return {
    status: () => invoke("status"),
    createGroup: (groupName, name) => invoke("create_group", { groupName, name }),
    join: (invite, name) => invoke("join", { invite, name }),
    createInvite: (hours) => invoke("create_invite", { hours }),
    channels: () => invoke("channels"),
    createChannel: (name) => invoke("create_channel", { name }),
    renameChannel: (channel, name) => invoke("rename_channel", { channel, name }),
    deleteChannel: (channel) => invoke("delete_channel", { channel }),
    orderChannels: (channels) => invoke("order_channels", { channels }),
    setAdmin: (member, admin) => invoke("set_admin", { member, admin }),
    deleteGroup: () => invoke("delete_group"),
    messages: (channel, before, limit) =>
      invoke("messages", { channel, beforeTs: before?.ts ?? null, beforeId: before?.id ?? null, limit: limit ?? 50 }),
    send: (channel, text) => invoke("send", { channel, text }),
    members: () => invoke("members"),
    markRead: (channel) => invoke("mark_read", { channel }),
    unread: () => invoke("unread"),
    setName: (name) => invoke("set_name", { name }),
    exportIdentity: () => invoke("export_identity"),
    restoreIdentity: (key) => invoke("restore_identity", { key }),
    onEvent: (handler) => listen<NodeEvent>("wired", (e) => handler(e.payload)),
    appInfo: () => invoke("app_info"),
    checkUpdate: () => invoke("check_update"),
    installUpdate: () => invoke("install_update"),
    loadAppearance: () => invoke("load_appearance"),
    saveAppearance: (json) => invoke("save_appearance", { json }),
    setZoom: (scale) => invoke("set_zoom", { scale }),
    onUpdate: (handler) => listen<UpdateInfo>("wired-update", (e) => handler(e.payload)),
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
