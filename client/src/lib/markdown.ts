// The Markdown that WIRED understands, turned into a small tree that the
// message list draws with React elements. Nothing here produces HTML, so
// whatever someone types can only ever show up as text.
//
//   **bold**  *italic*  ~~strike~~  ||spoiler||  `code`  ```code block```
//   > quote   - list   1. list   # heading (up to ###)
//   \* shows the star as typed

export type Inline =
  | { kind: "text"; text: string }
  | { kind: "link"; href: string }
  | { kind: "code"; code: string }
  | { kind: "strong" | "em" | "del" | "spoiler"; children: Inline[] };

export interface ListItem {
  content: Inline[];
  children: Block[];
}

export type Block =
  | { kind: "para"; content: Inline[] }
  | { kind: "heading"; level: 1 | 2 | 3; content: Inline[] }
  | { kind: "quote"; children: Block[] }
  | { kind: "list"; ordered: boolean; start: number; items: ListItem[] }
  | { kind: "code"; code: string; lang: string };

const URL_AT = /https?:\/\/[^\s<>"']+/y;
const TRAILING = /[.,;:!?)\]*~|]+$/;
const ESCAPABLE = /[!-/:-@[-`{-~]/;
const FENCE = /```([\w+#.-]*)[^\S\n]*\n?([\s\S]*?)```/g;
const HEADING = /^(#{1,3})[ \t]+(.*?)[ \t]*#*[ \t]*$/;
const QUOTE = /^>(?: |$)/;
const BULLET = /^([ \t]*)[-*+][ \t]+(.*)$/;
const NUMBER = /^([ \t]*)(\d{1,9})[.)][ \t]+(.*)$/;
/** Quotes inside quotes, lists inside lists: deep enough for chat. */
const MAX_DEPTH = 4;

const PAIRS: { mark: string; kind: "strong" | "em" | "del" | "spoiler" }[] = [
  { mark: "**", kind: "strong" },
  { mark: "~~", kind: "del" },
  { mark: "||", kind: "spoiler" },
  { mark: "*", kind: "em" },
];

function urlAt(text: string, i: number): string | null {
  if (text[i] !== "h") return null;
  if (i > 0 && /[\p{L}\p{N}_]/u.test(text[i - 1])) return null;
  URL_AT.lastIndex = i;
  const m = URL_AT.exec(text);
  return m ? m[0].replace(TRAILING, "") : null;
}

/** End of a `code` span starting at i, or -1. */
function codeEnd(text: string, i: number): number {
  const close = text.indexOf("`", i + 1);
  return close > i + 1 ? close : -1;
}

/** How many times `ch` repeats starting at i. */
function run(text: string, i: number, ch: string): number {
  let n = 0;
  while (text[i + n] === ch) n++;
  return n;
}

/**
 * Where the closing `mark` for an opening at `from` is, or -1. Code, links
 * and escaped characters in between are skipped, so their stars don't count.
 */
function findClose(text: string, from: number, mark: string): number {
  let i = from;
  while (i < text.length) {
    const c = text[i];
    if (c === "\\" && ESCAPABLE.test(text[i + 1] ?? "")) {
      i += 2;
      continue;
    }
    if (c === "`") {
      const end = codeEnd(text, i);
      if (end !== -1) {
        i = end + 1;
        continue;
      }
    }
    const url = urlAt(text, i);
    if (url) {
      i += url.length;
      continue;
    }
    if (text.startsWith(mark, i)) {
      const length = run(text, i, mark[0]);
      // Stars and tildes come in runs: "***" can close "**" (the last two)
      // or "*", but "**" alone never closes "*".
      const end = i + length;
      const fits = mark === "*" ? length !== 2 : length >= mark.length;
      if (fits && !/\s/.test(text[i - 1] ?? " ") && i > from) return end - mark.length;
      i = end;
      continue;
    }
    i++;
  }
  return -1;
}

export function parseInline(text: string, depth = 0): Inline[] {
  const out: Inline[] = [];
  let buffer = "";
  const flush = () => {
    if (buffer) out.push({ kind: "text", text: buffer });
    buffer = "";
  };
  let i = 0;
  outer: while (i < text.length) {
    const c = text[i];
    if (c === "\\" && ESCAPABLE.test(text[i + 1] ?? "")) {
      buffer += text[i + 1];
      i += 2;
      continue;
    }
    if (c === "`") {
      const end = codeEnd(text, i);
      if (end !== -1) {
        flush();
        out.push({ kind: "code", code: text.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }
    const url = urlAt(text, i);
    if (url) {
      flush();
      out.push({ kind: "link", href: url });
      i += url.length;
      continue;
    }
    if (depth < MAX_DEPTH) {
      for (const { mark, kind } of PAIRS) {
        if (!text.startsWith(mark, i)) continue;
        // "**" at the start of "***" opens bold, the third star opens italic inside.
        const inner = i + mark.length;
        if (/\s/.test(text[inner] ?? " ")) continue;
        if (mark === "*" && text[inner] === "*") continue;
        const close = findClose(text, inner, mark);
        if (close === -1) continue;
        flush();
        out.push({ kind, children: parseInline(text.slice(inner, close), depth + 1) });
        i = close + mark.length;
        continue outer;
      }
    }
    // An unmatched run of marks stays as typed, all of it.
    if (c === "*" || c === "~" || c === "|") {
      const length = run(text, i, c);
      buffer += text.slice(i, i + length);
      i += length;
      continue;
    }
    buffer += c;
    i++;
  }
  flush();
  return out;
}

function indentOf(spaces: string): number {
  return spaces.replace(/\t/g, "  ").length;
}

/** Lines starting at `start` that belong to one list, nested by indentation. */
function parseList(lines: string[], start: number, depth: number): [Block, number] {
  const first = BULLET.exec(lines[start]) ?? NUMBER.exec(lines[start])!;
  const ordered = !BULLET.test(lines[start]);
  const base = indentOf(first[1]);
  const items: ListItem[] = [];
  let i = start;
  while (i < lines.length) {
    const bullet = BULLET.exec(lines[i]);
    const number = bullet ? null : NUMBER.exec(lines[i]);
    const m = bullet ?? number;
    if (!m) break;
    const indent = indentOf(m[1]);
    if (indent < base) break;
    if (indent >= base + 2 && items.length > 0 && depth < MAX_DEPTH) {
      // Deeper: a list inside the last item.
      const [child, next] = parseList(lines, i, depth + 1);
      items[items.length - 1].children.push(child);
      i = next;
      continue;
    }
    if (Boolean(number) !== ordered) break;
    items.push({ content: parseInline(bullet ? m[2] : m[3]), children: [] });
    i++;
  }
  const startAt = ordered ? Number(first[2]) : 1;
  return [{ kind: "list", ordered, start: startAt, items }, i];
}

function parseLines(text: string, depth: number): Block[] {
  const lines = text.split("\n");
  const blocks: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    // Blank lines around a heading, quote or list are spacing, not text.
    const text = para.join("\n").replace(/^\s*\n/, "").replace(/\n\s*$/, "");
    if (text.trim()) blocks.push({ kind: "para", content: parseInline(text) });
    para = [];
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const heading = HEADING.exec(line);
    if (heading && heading[2]) {
      flush();
      const level = heading[1].length as 1 | 2 | 3;
      blocks.push({ kind: "heading", level, content: parseInline(heading[2]) });
      i++;
      continue;
    }
    if (QUOTE.test(line) && depth < MAX_DEPTH) {
      flush();
      const quoted: string[] = [];
      while (i < lines.length && QUOTE.test(lines[i])) {
        quoted.push(lines[i].replace(/^> ?/, ""));
        i++;
      }
      blocks.push({ kind: "quote", children: parseLines(quoted.join("\n"), depth + 1) });
      continue;
    }
    if (BULLET.test(line) || NUMBER.test(line)) {
      flush();
      const [list, next] = parseList(lines, i, depth);
      blocks.push(list);
      i = next;
      continue;
    }
    para.push(line);
    i++;
  }
  flush();
  return blocks;
}

/** A whole message: fenced code first, so nothing inside it is touched. */
export function parseMarkdown(text: string): Block[] {
  const blocks: Block[] = [];
  let last = 0;
  const text_ = (chunk: string) => {
    // The line break around a code block belongs to the block, not the text.
    const trimmed = chunk.replace(/^\n/, "").replace(/\n$/, "");
    if (trimmed) blocks.push(...parseLines(trimmed, 0));
  };
  for (const m of text.matchAll(FENCE)) {
    const at = m.index ?? 0;
    text_(text.slice(last, at));
    blocks.push({ kind: "code", lang: m[1].toLowerCase(), code: m[2].replace(/\n$/, "") });
    last = at + m[0].length;
  }
  text_(text.slice(last));
  return blocks;
}

function plainInline(parts: Inline[]): string {
  return parts
    .map((p) => {
      if (p.kind === "text") return p.text;
      if (p.kind === "link") return p.href;
      if (p.kind === "code") return p.code;
      if (p.kind === "spoiler") return "[spoiler]";
      return plainInline(p.children);
    })
    .join("");
}

function plainBlocks(blocks: Block[]): string {
  return blocks
    .map((b) => {
      if (b.kind === "code") return b.code;
      if (b.kind === "quote") return plainBlocks(b.children);
      if (b.kind === "list") return b.items.map((it) => [plainInline(it.content), plainBlocks(it.children)].join(" ")).join(" ");
      return plainInline(b.content);
    })
    .join(" ");
}

/** The text without its marks, spoilers hidden: for one-line quotes and previews. */
export function plainText(text: string): string {
  return plainBlocks(parseMarkdown(text)).replace(/\s+/g, " ").trim();
}

function linkIn(parts: Inline[]): string | null {
  for (const p of parts) {
    if (p.kind === "link") return p.href;
    if (p.kind === "strong" || p.kind === "em" || p.kind === "del") {
      const found = linkIn(p.children);
      if (found) return found;
    }
  }
  return null;
}

/** The first link worth a preview: not one inside code or a spoiler. */
export function previewLink(blocks: Block[]): string | null {
  for (const b of blocks) {
    const found =
      b.kind === "code"
        ? null
        : b.kind === "quote"
          ? previewLink(b.children)
          : b.kind === "list"
            ? b.items.map((it) => linkIn(it.content) ?? previewLink(it.children)).find(Boolean) ?? null
            : linkIn(b.content);
    if (found) return found;
  }
  return null;
}
