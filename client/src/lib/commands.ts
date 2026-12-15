export type Command =
  | { name: "clear" | "help" | "who" | "invite" }
  | { name: "unknown"; raw: string };

const KNOWN = new Set(["clear", "help", "who", "invite"]);

/** ".word" at the start of the input is a command. "..." or ".5 bucks" are not. */
export function parseCommand(input: string): Command | null {
  const match = /^\.([a-z]+)(?:\s|$)/i.exec(input.trim());
  if (!match) return null;
  const name = match[1].toLowerCase();
  if (KNOWN.has(name)) return { name } as Command;
  return { name: "unknown", raw: `.${name}` };
}

export const HELP_LINES = [
  ".clear   clear this channel on your screen (your history is kept)",
  ".who     list who is online right now",
  ".invite  make an invite for a friend",
  ".help    show this list",
  "Enter sends, Shift+Enter adds a line, Alt+↑/↓ switches channels.",
];
