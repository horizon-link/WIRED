import type { Channel, Message } from "../types";
import type { NotifyMode } from "./appearance";
import { plainText } from "./markdown";

/** Messages that arrive this close together share a notification. */
export const GATHER_MS = 400;
/** At least this long between notifications, so catching up isn't a flood. */
export const PAUSE_MS = 3000;

export interface Notice {
  title: string;
  body: string;
  /** The channel to open when it's clicked. */
  channel: string;
}

/** Whether a message that just arrived deserves a notification. A reply alone isn't a mention. */
export function wantsNotice(mode: NotifyMode, message: Message): boolean {
  if (message.mine || message.system || mode === "none") return false;
  return mode === "all" || Boolean(message.mentions_me);
}

function list(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  if (names.length > 3) return `${names.slice(0, 2).join(", ")} and others`;
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** One notification for the messages that arrived together, oldest first. */
export function noticeFor(messages: Message[], channels: Channel[]): Notice | null {
  const last = messages[messages.length - 1];
  if (!last) return null;
  // The desktop keeps old notifications, so these don't say who, where or what.
  if (messages.some((m) => m.session)) {
    const body = messages.length === 1 ? "New message" : `${messages.length} new messages`;
    return { title: "WIRED", body, channel: last.channel };
  }
  const name = (id: string) => `#${channels.find((c) => c.id === id)?.name ?? "chat"}`;
  if (messages.length === 1) {
    const files = last.files.length === 1 ? last.files[0].name : `${last.files.length} files`;
    return {
      title: `${last.author.name} in ${name(last.channel)}`,
      body: plainText(last.text) || files,
      channel: last.channel,
    };
  }
  const where = [...new Set(messages.map((m) => m.channel))];
  const who = [...new Set(messages.map((m) => m.author.name))];
  return {
    title: where.length === 1 ? name(where[0]) : "WIRED",
    body:
      where.length === 1
        ? `${messages.length} new messages from ${list(who)}`
        : `${messages.length} new messages in ${list(where.map(name))}`,
    channel: last.channel,
  };
}

/** Collects messages and hands them over together, never too often. */
export function gatherer(flush: (messages: Message[]) => void) {
  let waiting: Message[] = [];
  let timer: ReturnType<typeof setTimeout> | null = null;
  let last = -Infinity;
  const go = () => {
    timer = null;
    last = Date.now();
    const now = waiting;
    waiting = [];
    if (now.length) flush(now);
  };
  return {
    add(message: Message) {
      waiting.push(message);
      timer ??= setTimeout(go, Math.max(GATHER_MS, last + PAUSE_MS - Date.now()));
    },
    /** Erased before the notification went out. */
    drop(gone: (message: Message) => boolean) {
      waiting = waiting.filter((m) => !gone(m));
    },
    stop() {
      if (timer) clearTimeout(timer);
      timer = null;
      waiting = [];
    },
  };
}
