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

/** 1.4 MB, 820 KB, 2.3 GB. */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

export type Segment =
  | { kind: "text"; text: string }
  | { kind: "inline"; code: string }
  | { kind: "block"; code: string; lang: string };

/** Splits out ```fenced``` code blocks and `inline` code. */
export function splitCode(text: string): Segment[] {
  const out: Segment[] = [];
  const fence = /```([\w+#.-]*)[^\S\n]*\n?([\s\S]*?)```/g;
  let last = 0;
  const pushText = (t: string) => {
    let i = 0;
    for (const m of t.matchAll(/`([^`\n]+)`/g)) {
      const at = m.index ?? 0;
      if (at > i) out.push({ kind: "text", text: t.slice(i, at) });
      out.push({ kind: "inline", code: m[1] });
      i = at + m[0].length;
    }
    if (i < t.length) out.push({ kind: "text", text: t.slice(i) });
  };
  for (const m of text.matchAll(fence)) {
    const at = m.index ?? 0;
    if (at > last) pushText(text.slice(last, at));
    out.push({ kind: "block", lang: m[1].toLowerCase(), code: m[2].replace(/\n$/, "") });
    last = at + m[0].length;
  }
  if (last < text.length) pushText(text.slice(last));
  return out;
}

/** The first link in a message, for a preview under it. */
export function firstLink(text: string): string | null {
  return splitLinks(text).find((p) => p.href)?.href ?? null;
}
