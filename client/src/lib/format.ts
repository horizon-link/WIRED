import type { Message } from "../types";

/** Consecutive messages from one author closer than this share a header. */
export const GROUP_GAP_MS = 5 * 60 * 1000;

export type StreamItem =
  | { kind: "day"; key: string; label: string }
  | { kind: "away"; key: string }
  | { kind: "msg"; key: string; message: Message; head: boolean };

export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

export function dayLabel(d: Date, now: Date = new Date()): string {
  if (dayKey(d) === dayKey(now)) return "Today";
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (dayKey(d) === dayKey(yesterday)) return "Yesterday";
  return d.toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: d.getFullYear() === now.getFullYear() ? undefined : "numeric",
  });
}

export function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
}

/**
 * Turns a message list into rows: day dividers, the "while you were away"
 * line before `awayFrom`, and author grouping.
 */
export function buildStream(messages: Message[], awayFrom: string | null = null, now = new Date()): StreamItem[] {
  const items: StreamItem[] = [];
  let prev: Message | null = null;
  let prevDay = "";

  for (const message of messages) {
    const at = new Date(message.ts);
    const day = dayKey(at);
    if (day !== prevDay) {
      items.push({ kind: "day", key: `day-${message.id}`, label: dayLabel(at, now) });
      prevDay = day;
      prev = null;
    }
    if (message.id === awayFrom) {
      items.push({ kind: "away", key: `away-${message.id}` });
      prev = null;
    }
    const head =
      prev === null ||
      Boolean(prev.system) ||
      Boolean(message.system) ||
      prev.author.id !== message.author.id ||
      message.ts - prev.ts > GROUP_GAP_MS;
    items.push({ kind: "msg", key: message.id, message, head });
    prev = message;
  }
  return items;
}

export interface TextPart {
  text: string;
  href?: string;
}

const URL_RE = /\bhttps?:\/\/[^\s<>"']+/g;
const TRAILING = /[.,;:!?)\]]+$/;

/** Splits text into plain parts and http(s) links. Nothing else becomes a link. */
export function splitLinks(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let last = 0;
  for (const match of text.matchAll(URL_RE)) {
    const url = match[0].replace(TRAILING, "");
    const start = match.index ?? 0;
    if (start > last) parts.push({ text: text.slice(last, start) });
    parts.push({ text: url, href: url });
    last = start + url.length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}

/** "3 hours ago", "yesterday", for the catch-up view. */
export function ago(ms: number, now = Date.now()): string {
  const minutes = Math.round((now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  return days === 1 ? "yesterday" : `${days} days ago`;
}
