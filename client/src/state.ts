import type { Channel, Member, Message, MessagePage, NodeEvent, Status } from "./types";

export const MAX_MESSAGES_PER_CHANNEL = 1000;

export type View = { kind: "channel"; id: string } | { kind: "voice"; id: string } | { kind: "missed" };

export interface ChatState {
  status: Status | null;
  channels: Channel[];
  view: View | null;
  messages: Record<string, Message[]>;
  hasMore: Record<string, boolean>;
  /** Channels whose latest page has been loaded. */
  loaded: Record<string, boolean>;
  /** Where to draw "while you were away" in each channel, fixed when you open it. */
  divider: Record<string, string | null>;
  members: Member[];
  unread: Record<string, number>;
}

export type Action =
  | { type: "status"; status: Status }
  | { type: "channels"; channels: Channel[] }
  | { type: "members"; members: Member[] }
  | { type: "unread"; unread: Record<string, number> }
  | { type: "open"; channelId: string }
  | { type: "open-missed" }
  | { type: "open-voice"; channelId: string }
  | { type: "history"; channelId: string; page: MessagePage; mode: "latest" | "older" }
  | { type: "event"; event: NodeEvent }
  | { type: "system"; channelId: string; text: string; now?: number }
  | { type: "clear"; channelId: string };

export function initialState(): ChatState {
  return {
    status: null,
    channels: [],
    view: null,
    messages: {},
    hasMore: {},
    loaded: {},
    divider: {},
    members: [],
    unread: {},
  };
}

export function order(a: Message, b: Message): number {
  return a.ts - b.ts || a.id.localeCompare(b.id);
}

/** Adds messages in time order (late arrivals slot into their place), without duplicates. */
export function merge(existing: Message[], incoming: Message[], limit = MAX_MESSAGES_PER_CHANNEL): Message[] {
  const seen = new Set(existing.map((m) => m.id));
  const fresh = incoming.filter((m) => !seen.has(m.id));
  if (fresh.length === 0) return existing;
  const all = [...existing, ...fresh].sort(order);
  // Never drops what's already open further up.
  const keep = Math.max(limit, existing.length);
  return all.length > keep ? all.slice(all.length - keep) : all;
}

let localId = 0;

export function systemLine(channelId: string, text: string, now = Date.now()): Message {
  localId += 1;
  return {
    id: `~local-${String(localId).padStart(6, "0")}`,
    channel: channelId,
    author: { id: "", name: "wired" },
    text,
    ts: now,
    received_at: now,
    late: false,
    mine: false,
    system: true,
    files: [],
  };
}

function totalUnread(unread: Record<string, number>): number {
  return Object.values(unread).reduce((a, b) => a + b, 0);
}

/** A download moved along: update that file wherever it's shown. */
function withFile(state: ChatState, e: Extract<NodeEvent, { type: "file" }>): ChatState {
  let changed = false;
  const messages: Record<string, Message[]> = {};
  for (const [channel, list] of Object.entries(state.messages)) {
    messages[channel] = list.map((m) => {
      if (!m.files?.some((f) => f.hash === e.hash)) return m;
      changed = true;
      return {
        ...m,
        files: m.files.map((f) => (f.hash === e.hash ? { ...f, state: e.state, have: e.have, error: e.error } : f)),
      };
    });
  }
  return changed ? { ...state, messages } : state;
}

/** An edit or a pin: update the message, and the quotes of it. */
function withChanged(state: ChatState, m: Message): ChatState {
  const list = state.messages[m.channel];
  if (!list) return state;
  const next = list.map((x) => {
    if (x.id === m.id) return { ...m, files: x.files };
    if (!x.replies?.some((r) => r.id === m.id)) return x;
    return { ...x, replies: x.replies.map((r) => (r.id === m.id ? { ...r, text: m.text } : r)) };
  });
  return { ...state, messages: { ...state.messages, [m.channel]: next } };
}

/** A deletion: the message goes, and quotes of it say it isn't available. */
function withRemoved(state: ChatState, channel: string, id: string): ChatState {
  const list = state.messages[channel];
  if (!list) return state;
  const next = list
    .filter((x) => x.id !== id)
    .map((x) =>
      x.replies?.some((r) => r.id === id)
        ? { ...x, replies: x.replies.map((r) => (r.id === id ? { id, author: null, text: "", files: 0 } : r)) }
        : x,
    );
  return { ...state, messages: { ...state.messages, [channel]: next } };
}

/** Anonymity mode ended: everything sent in it goes, in every channel. */
function withSessionErased(state: ChatState, session: string): ChatState {
  const messages = { ...state.messages };
  for (const [channel, list] of Object.entries(messages)) {
    const gone = new Set(list.filter((m) => m.session === session).map((m) => m.id));
    if (gone.size === 0) continue;
    messages[channel] = list
      .filter((m) => !gone.has(m.id))
      .map((m) =>
        m.replies?.some((r) => gone.has(r.id))
          ? { ...m, replies: m.replies.map((r) => (gone.has(r.id) ? { id: r.id, author: null, text: "", files: 0 } : r)) }
          : m,
      );
  }
  return { ...state, messages };
}

export function reducer(state: ChatState, action: Action): ChatState {
  switch (action.type) {
    case "status":
      return { ...state, status: action.status };

    case "channels": {
      const ids = new Set(action.channels.map((c) => c.id));
      let view = state.view;
      if (view && view.kind !== "missed" && !ids.has(view.id)) view = null;
      const firstText = action.channels.find((c) => !c.voice);
      if (!view && firstText) {
        view = totalUnread(state.unread) > 0 ? { kind: "missed" } : { kind: "channel", id: firstText.id };
      }
      return { ...state, channels: action.channels, view };
    }

    case "members":
      return { ...state, members: action.members };

    case "unread": {
      // Coming back to a group with things waiting: start on the catch-up view.
      const firstLook = state.view === null && totalUnread(action.unread) > 0;
      return { ...state, unread: action.unread, view: firstLook ? { kind: "missed" } : state.view };
    }

    case "open": {
      const leaving = state.view?.kind === "channel" ? state.view.id : null;
      const divider = { ...state.divider };
      if (leaving && leaving !== action.channelId) divider[leaving] = null;
      return {
        ...state,
        view: { kind: "channel", id: action.channelId },
        // reload so the divider reflects what's unread right now
        loaded: { ...state.loaded, [action.channelId]: false },
        divider,
      };
    }

    case "open-missed":
      return { ...state, view: { kind: "missed" } };

    case "open-voice": {
      const leaving = state.view?.kind === "channel" ? state.view.id : null;
      const divider = leaving ? { ...state.divider, [leaving]: null } : state.divider;
      return { ...state, view: { kind: "voice", id: action.channelId }, divider };
    }

    case "history": {
      const existing = state.messages[action.channelId] ?? [];
      const keepLocal = action.mode === "latest" ? existing.filter((m) => m.system) : existing;
      const messages = merge(keepLocal, action.page.messages, action.mode === "older" ? Infinity : undefined);
      const divider =
        action.mode === "latest" && state.divider[action.channelId] == null
          ? action.page.first_unread
          : (state.divider[action.channelId] ?? null);
      return {
        ...state,
        messages: { ...state.messages, [action.channelId]: messages },
        hasMore: { ...state.hasMore, [action.channelId]: action.page.has_more },
        loaded: { ...state.loaded, [action.channelId]: true },
        divider: { ...state.divider, [action.channelId]: divider },
      };
    }

    case "event": {
      if (action.event.type === "file") return withFile(state, action.event);
      if (action.event.type === "changed") return withChanged(state, action.event.message);
      if (action.event.type === "removed") return withRemoved(state, action.event.channel, action.event.id);
      if (action.event.type === "session_erased") return withSessionErased(state, action.event.session);
      if (action.event.type !== "message") return state;
      const m = action.event.message;
      const list = state.messages[m.channel];
      if (!list) return state; // not loaded yet; it'll come with the first page
      return { ...state, messages: { ...state.messages, [m.channel]: merge(list, [m]) } };
    }

    case "system": {
      const line = systemLine(action.channelId, action.text, action.now);
      const list = state.messages[action.channelId] ?? [];
      return { ...state, messages: { ...state.messages, [action.channelId]: [...list, line] } };
    }

    case "clear":
      return {
        ...state,
        messages: { ...state.messages, [action.channelId]: [] },
        divider: { ...state.divider, [action.channelId]: null },
      };
  }
}
