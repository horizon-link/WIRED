export type Command =
  | { name: "clear" | "help" | "who" | "invite" | "markdown" }
  | { name: "unknown"; raw: string };

const KNOWN = new Set(["clear", "help", "who", "invite", "markdown"]);

/** ".word" at the start of the input is a command. "..." or ".5 bucks" are not. */
export function parseCommand(input: string): Command | null {
  const match = /^\.([a-z]+)(?:\s|$)/i.exec(input.trim());
  if (!match) return null;
  const name = match[1].toLowerCase();
  if (KNOWN.has(name)) return { name } as Command;
  return { name: "unknown", raw: `.${name}` };
}

export const HELP_LINES = [
  ".clear     clear your screen (history stays)",
  ".who       who's online",
  ".invite    invite a friend",
  ".markdown  how to style your messages",
  ".help      this list",
];

/** What .markdown shows: every style, as you type it and as it looks. */
export const MARKDOWN_GUIDE = [
  "# Styling messages",
  "Type the marks around your words, and everyone sees the style.",
  "",
  "## Words",
  "`**bold**` → **bold**",
  "`*italic*` → *italic*",
  "`***both***` → ***both***",
  "`~~strike~~` → ~~strike~~",
  "`||spoiler||` → ||spoiler|| (click to show)",
  "",
  "## Lines",
  "Start a line with one of these:",
  "`# ` `## ` `### ` → a heading, from big to small",
  "`> ` → a quote",
  "> like this",
  "`- ` or `* ` → a list",
  "- like this",
  "  - two spaces in front puts it inside the one above",
  "`1. ` → a numbered list",
  "",
  "## Code",
  "\\`code\\` → `code`",
  "Three backticks on their own line before and after make a block. A language name after the first three colors it, like \\`\\`\\`rust",
  "",
  "## Keeping the marks",
  "A \\\\ in front shows a mark as typed: `\\*not italic\\*` → \\*not italic\\*",
].join("\n");
