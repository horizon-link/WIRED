import { describe, expect, it } from "vitest";
import type { Message } from "../types";
import { ago, buildStream, dayLabel, firstLink, formatSize, splitCode, splitLinks } from "./format";

function msg(id: string, authorId: string, at: string, extra: Partial<Message> = {}): Message {
  const ts = new Date(at).getTime();
  return {
    id,
    channel: "general",
    author: { id: authorId, name: authorId },
    text: id,
    ts,
    received_at: ts,
    late: false,
    mine: false,
    files: [],
    ...extra,
  };
}

const heads = (items: ReturnType<typeof buildStream>) =>
  items.flatMap((i) => (i.kind === "msg" ? [i.head] : []));

describe("buildStream", () => {
  it("groups consecutive messages from the same author", () => {
    const items = buildStream([
      msg("a", "kei", "2026-12-14T10:00:00Z"),
      msg("b", "kei", "2026-12-14T10:01:00Z"),
      msg("c", "mika", "2026-12-14T10:02:00Z"),
    ]);
    expect(heads(items)).toEqual([true, false, true]);
  });

  it("starts a new group after a five minute gap", () => {
    const items = buildStream([msg("a", "kei", "2026-12-14T10:00:00Z"), msg("b", "kei", "2026-12-14T10:06:00Z")]);
    expect(heads(items)).toEqual([true, true]);
  });

  it("puts the away line before the first unread message and restarts grouping", () => {
    const items = buildStream(
      [msg("a", "kei", "2026-12-14T10:00:00Z"), msg("b", "kei", "2026-12-14T10:01:00Z")],
      "b",
    );
    expect(items.map((i) => i.kind)).toEqual(["day", "msg", "away", "msg"]);
    expect(heads(items)).toEqual([true, true]);
  });

  it("inserts a divider when the day changes", () => {
    const items = buildStream([msg("a", "kei", "2026-12-13T12:00:00"), msg("b", "kei", "2026-12-14T12:00:00")]);
    expect(items.map((i) => i.kind)).toEqual(["day", "msg", "day", "msg"]);
  });
});

describe("dayLabel", () => {
  const now = new Date(2026, 11, 14, 15, 0);
  it("names today and yesterday", () => {
    expect(dayLabel(new Date(2026, 11, 14, 1, 0), now)).toBe("Today");
    expect(dayLabel(new Date(2026, 11, 13, 23, 0), now)).toBe("Yesterday");
  });
});

describe("splitLinks", () => {
  it("finds http and https links and drops trailing punctuation", () => {
    expect(splitLinks("see https://example.org/a?b=1, ok")).toEqual([
      { text: "see " },
      { text: "https://example.org/a?b=1", href: "https://example.org/a?b=1" },
      { text: ", ok" },
    ]);
  });
  it("never links other schemes", () => {
    expect(splitLinks("javascript:alert(1) file:///etc/passwd")).toEqual([
      { text: "javascript:alert(1) file:///etc/passwd" },
    ]);
  });
});

describe("ago", () => {
  const now = Date.UTC(2026, 11, 14, 20, 0);
  it("reads naturally", () => {
    expect(ago(now - 10_000, now)).toBe("just now");
    expect(ago(now - 5 * 60_000, now)).toBe("5 min ago");
    expect(ago(now - 3 * 3_600_000, now)).toBe("3 h ago");
    expect(ago(now - 26 * 3_600_000, now)).toBe("yesterday");
  });
});

describe("code and sizes", () => {
  it("splits fenced and inline code", () => {
    const parts = splitCode("try `ls -la` then:\n```rust\nfn main() {}\n```\ndone");
    expect(parts).toEqual([
      { kind: "text", text: "try " },
      { kind: "inline", code: "ls -la" },
      { kind: "text", text: " then:\n" },
      { kind: "block", lang: "rust", code: "fn main() {}" },
      { kind: "text", text: "\ndone" },
    ]);
    expect(splitCode("no code here")).toEqual([{ kind: "text", text: "no code here" }]);
  });

  it("formats sizes", () => {
    expect(formatSize(512)).toBe("512 B");
    expect(formatSize(1536)).toBe("1.5 KB");
    expect(formatSize(50 * 1024 ** 3)).toBe("50 GB");
  });

  it("finds the first link", () => {
    expect(firstLink("see https://example.org/a, and https://x.y")).toBe("https://example.org/a");
    expect(firstLink("nothing")).toBeNull();
  });
});
