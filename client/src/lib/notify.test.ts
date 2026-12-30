import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Message } from "../types";
import { GATHER_MS, gatherer, noticeFor, PAUSE_MS, wantsNotice } from "./notify";

let n = 0;
function msg(text: string, extra: Partial<Message> = {}): Message {
  n += 1;
  return {
    id: `m${n}`,
    channel: "c1",
    author: { id: "kei", name: "kei" },
    text,
    ts: n,
    received_at: n,
    late: false,
    mine: false,
    files: [],
    ...extra,
  };
}
const channels = [
  { id: "c1", name: "chat" },
  { id: "c2", name: "music" },
];

describe("what gets a notification", () => {
  it("follows the setting", () => {
    const plain = msg("hi");
    const mention = msg("@me hi", { mentions_me: true });
    expect([plain, mention].map((m) => wantsNotice("all", m))).toEqual([true, true]);
    expect([plain, mention].map((m) => wantsNotice("mentions", m))).toEqual([false, true]);
    expect([plain, mention].map((m) => wantsNotice("none", m))).toEqual([false, false]);
  });

  it("doesn't count a reply as a mention, or your own messages", () => {
    const reply = msg("yes", { replies: [{ id: "x", author: { id: "me", name: "me" }, text: "ok?", files: 0 }] });
    expect(wantsNotice("mentions", reply)).toBe(false);
    expect(wantsNotice("all", msg("mine", { mine: true }))).toBe(false);
  });
});

describe("what it says", () => {
  it("gives nothing away in anonymity mode", () => {
    const secret = msg("meet at nine", { session: "s1" });
    expect(noticeFor([secret], channels)).toEqual({ title: "WIRED", body: "New message", channel: "c1" });
    expect(noticeFor([msg("hi"), secret], channels)?.body).toBe("2 new messages");
  });

  it("shows one message without marks or spoilers", () => {
    expect(noticeFor([msg("**wow** ||he dies||")], channels)).toEqual({
      title: "kei in #chat",
      body: "wow [spoiler]",
      channel: "c1",
    });
  });

  it("names the file when there's no text", () => {
    const file = { hash: "h", name: "cat.png", size: 1, mime: "image/png", state: "ready", have: 1, risky: false } as const;
    expect(noticeFor([msg("", { files: [file] })], channels)?.body).toBe("cat.png");
  });

  it("sums up several", () => {
    const rei = { author: { id: "rei", name: "rei" } };
    expect(noticeFor([msg("a"), msg("b", rei), msg("c")], channels)).toEqual({
      title: "#chat",
      body: "3 new messages from kei and rei",
      channel: "c1",
    });
    expect(noticeFor([msg("a"), msg("b", { channel: "c2" })], channels)).toEqual({
      title: "WIRED",
      body: "2 new messages in #chat and #music",
      channel: "c2",
    });
  });
});

describe("gathering", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("puts a burst in one notification and then waits a little", () => {
    const flush = vi.fn();
    const g = gatherer(flush);
    g.add(msg("1"));
    g.add(msg("2"));
    vi.advanceTimersByTime(GATHER_MS);
    expect(flush).toHaveBeenCalledTimes(1);
    expect(flush.mock.calls[0][0]).toHaveLength(2);
    g.add(msg("3"));
    vi.advanceTimersByTime(GATHER_MS);
    expect(flush).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(PAUSE_MS);
    expect(flush).toHaveBeenCalledTimes(2);
  });

  it("leaves out a message deleted in the meantime", () => {
    const flush = vi.fn();
    const g = gatherer(flush);
    const oops = msg("oops");
    g.add(oops);
    g.drop((m) => m.id === oops.id);
    vi.advanceTimersByTime(GATHER_MS);
    expect(flush).not.toHaveBeenCalled();
  });
});
