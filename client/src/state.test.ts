import { describe, expect, it } from "vitest";
import { initialState, MAX_MESSAGES_PER_CHANNEL, merge, reducer, type ChatState } from "./state";
import type { Message } from "./types";

const channels = [
  { id: "general", name: "general" },
  { id: "music", name: "music" },
];

function msg(id: string, ts: number, extra: Partial<Message> = {}): Message {
  return {
    id,
    channel: "general",
    author: { id: "kei", name: "kei" },
    text: id,
    ts,
    received_at: ts,
    late: false,
    mine: false,
    files: [],
    ...extra,
  };
}

function withChannels(unread: Record<string, number> = {}): ChatState {
  let state = reducer(initialState(), { type: "unread", unread });
  state = reducer(state, { type: "channels", channels });
  return state;
}

function loaded(state: ChatState, messages: Message[], firstUnread: string | null = null): ChatState {
  return reducer(state, {
    type: "history",
    channelId: "general",
    page: { messages, has_more: false, first_unread: firstUnread },
    mode: "latest",
  });
}

describe("merge", () => {
  it("slots late messages into their place by time", () => {
    const list = merge([msg("a", 100), msg("c", 300)], [msg("b", 200)]);
    expect(list.map((m) => m.id)).toEqual(["a", "b", "c"]);
  });

  it("ignores duplicates and keeps the list bounded", () => {
    expect(merge([msg("a", 1)], [msg("a", 1)])).toHaveLength(1);
    const many = Array.from({ length: MAX_MESSAGES_PER_CHANNEL + 5 }, (_, i) => msg(`m${i}`, i));
    const list = merge([], many);
    expect(list).toHaveLength(MAX_MESSAGES_PER_CHANNEL);
    expect(list[0].id).toBe("m5");
  });

  it("drops what was sent in anonymity mode when it ends", () => {
    const secret = { ...msg("a", 1), session: "s1" };
    const later = { ...msg("b", 2), session: "s2" };
    const reply = { ...msg("c", 3), replies: [{ id: "a", author: { id: "kei", name: "kei" }, text: "psst", files: 0 }] };
    const page = { messages: [secret, later, reply], has_more: false, first_unread: null };
    let state = reducer(initialState(), { type: "history", channelId: "c", page, mode: "latest" });
    state = reducer(state, { type: "event", event: { type: "session_erased", session: "s1" } });
    expect(state.messages.c.map((m) => m.id)).toEqual(["b", "c"]);
    expect(JSON.stringify(state.messages.c)).not.toContain("psst");
  });

  it("keeps everything you scrolled up to", () => {
    const page = (from: number, count: number) => ({
      messages: Array.from({ length: count }, (_, i) => msg(`m${String(from + i).padStart(5, "0")}`, from + i)),
      has_more: true,
      first_unread: null,
    });
    let state = reducer(initialState(), { type: "history", channelId: "c", page: page(2000, 900), mode: "latest" });
    state = reducer(state, { type: "history", channelId: "c", page: page(1000, 1000), mode: "older" });
    expect(state.messages.c).toHaveLength(1900);
    state = reducer(state, { type: "event", event: { type: "message", message: { ...msg("new", 5000), channel: "c" } } });
    expect(state.messages.c).toHaveLength(1900);
    expect(state.messages.c.at(-1)?.id).toBe("new");
  });
});

describe("reducer", () => {
  it("opens the first channel when nothing is waiting", () => {
    expect(withChannels().view).toEqual({ kind: "channel", id: "general" });
  });

  it("starts on the catch-up view when messages arrived while you were away", () => {
    expect(withChannels({ general: 3 }).view).toEqual({ kind: "missed" });
  });

  it("remembers where the 'while you were away' line goes until you leave", () => {
    let state = loaded(withChannels(), [msg("a", 1), msg("b", 2)], "b");
    expect(state.divider.general).toBe("b");
    // a later reload (e.g. after reconnecting) doesn't move it
    state = loaded(state, [msg("a", 1), msg("b", 2), msg("c", 3)], null);
    expect(state.divider.general).toBe("b");
    // leaving the channel clears it
    state = reducer(state, { type: "open", channelId: "music" });
    expect(state.divider.general).toBeNull();
  });

  it("adds live messages only to channels that are loaded", () => {
    let state = loaded(withChannels(), [msg("a", 1)]);
    state = reducer(state, { type: "event", event: { type: "message", message: msg("b", 2) } });
    state = reducer(state, {
      type: "event",
      event: { type: "message", message: msg("x", 3, { channel: "music" }) },
    });
    expect(state.messages.general.map((m) => m.id)).toEqual(["a", "b"]);
    expect(state.messages.music).toBeUndefined();
  });

  it("keeps command output across a reload and clears on .clear", () => {
    let state = loaded(withChannels(), [msg("a", 1)]);
    state = reducer(state, { type: "system", channelId: "general", text: "Online: kei", now: 5 });
    state = loaded(state, [msg("a", 1)]);
    expect(state.messages.general.map((m) => m.text)).toEqual(["a", "Online: kei"]);
    state = reducer(state, { type: "clear", channelId: "general" });
    expect(state.messages.general).toEqual([]);
  });

  it("falls back to another view if the open channel disappears", () => {
    let state = withChannels();
    state = reducer(state, { type: "open", channelId: "music" });
    state = reducer(state, { type: "channels", channels: [channels[0]] });
    expect(state.view).toEqual({ kind: "channel", id: "general" });
  });
});

describe("voice channels", () => {
  const withVoice = [{ id: "lounge", name: "lounge", voice: true }, ...channels];

  it("starts on a text channel even if a voice channel comes first", () => {
    const state = reducer(reducer(initialState(), { type: "unread", unread: {} }), {
      type: "channels",
      channels: withVoice,
    });
    expect(state.view).toEqual({ kind: "channel", id: "general" });
  });

  it("leaves the call screen when its channel is deleted", () => {
    let state = reducer(withChannels(), { type: "channels", channels: withVoice });
    state = reducer(state, { type: "open-voice", channelId: "lounge" });
    expect(state.view).toEqual({ kind: "voice", id: "lounge" });
    state = reducer(state, { type: "channels", channels });
    expect(state.view).toEqual({ kind: "channel", id: "general" });
  });
});
