/** How long "is typing" stays up after the last word from someone. */
export const TYPING_FOR_MS = 6000;

/** channel → member → when to stop showing them. */
export type Typing = Record<string, Record<string, number>>;

export function startTyping(all: Typing, channel: string, member: string, now = Date.now()): Typing {
  return { ...all, [channel]: { ...all[channel], [member]: now + TYPING_FOR_MS } };
}

/** They sent their message, so they're done typing. */
export function stopTyping(all: Typing, channel: string, member: string): Typing {
  if (!all[channel]?.[member]) return all;
  const { [member]: _, ...rest } = all[channel];
  return { ...all, [channel]: rest };
}

/** Drops whoever went quiet. Returns the same object when nothing changed. */
export function expireTyping(all: Typing, now = Date.now()): Typing {
  let changed = false;
  const next: Typing = {};
  for (const [channel, people] of Object.entries(all)) {
    const kept = Object.fromEntries(Object.entries(people).filter(([, until]) => until > now));
    const count = Object.keys(kept).length;
    // An empty channel entry goes too.
    if (count !== Object.keys(people).length || count === 0) changed = true;
    if (count) next[channel] = kept;
  }
  return changed ? next : all;
}

/** "kei is typing…", "kei and rei are typing…", "Several people are typing…". */
export function typingText(names: string[]): string {
  if (names.length === 0) return "";
  if (names.length === 1) return `${names[0]} is typing…`;
  if (names.length === 2) return `${names[0]} and ${names[1]} are typing…`;
  if (names.length === 3) return `${names[0]}, ${names[1]} and ${names[2]} are typing…`;
  return "Several people are typing…";
}
