import { memo, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import { avatarHue } from "../lib/appearance";
import { buildStream, formatTime } from "../lib/format";
import { parseMarkdown, plainText, previewLink, type Block } from "../lib/markdown";
import { Attachment } from "./Attachment";
import { Markdown } from "./Markdown";
import { LinkCard } from "./LinkCard";
import type { Message, ReplyView } from "../types";
import { MembersContext, useOpenPerson } from "../lib/context";
import { Face } from "./Avatar";

interface Props {
  channelId: string;
  channelName: string;
  messages: Message[];
  awayFrom: string | null;
  hasMore: boolean;
  loaded: boolean;
  loadingOlder: boolean;
  onLoadOlder: () => void;
  actions?: MessageActions;
}

/** The buttons on a message. */
export interface MessageActions {
  onReply: (message: Message) => void;
  onPin: (message: Message) => void;
  /** Your own messages only. */
  onEdit: (message: Message) => void;
  onDelete: (message: Message) => void;
  /** The message being edited, if any. */
  editing: string | null;
  onSaveEdit: (message: Message, text: string) => void;
  onCancelEdit: () => void;
}

/** "@name" for each mentioned member, tinted; yours stands out more. */
function Mentions({ text, names, mine }: { text: string; names: string[]; mine: string | null }) {
  if (names.length === 0) return <span>{text}</span>;
  const escaped = [...names].sort((a, b) => b.length - a.length).map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const pattern = new RegExp(`@(?:${escaped.join("|")})(?![\\p{L}\\p{N}_])`, "giu");
  const parts: ReactNode[] = [];
  let at = 0;
  for (const match of text.matchAll(pattern)) {
    const start = match.index ?? 0;
    if (start > at) parts.push(text.slice(at, start));
    const you = mine !== null && match[0].slice(1).toLowerCase() === mine.toLowerCase();
    parts.push(
      <span key={start} className={you ? "mention you" : "mention"}>
        {match[0]}
      </span>,
    );
    at = start + match[0].length;
  }
  if (at < text.length) parts.push(text.slice(at));
  return <span>{parts}</span>;
}

export const Body = memo(function Body({
  blocks,
  names = [],
  mine = null,
}: {
  blocks: Block[];
  /** Names of the members mentioned in it. */
  names?: string[];
  /** Your own name, if you're one of them. */
  mine?: string | null;
}) {
  return (
    <Markdown blocks={blocks} text={(text, key) => <Mentions key={key} text={text} names={names} mine={mine} />} />
  );
});

const HOLD_MS = 3000;
/** The message that was just jumped to, until you scroll yourself. */
let held: { row: HTMLElement; until: number } | null = null;

/** Puts the held message back in the middle. False if there's none in `list`. */
function keepHeld(list: HTMLElement): boolean {
  if (!held || Date.now() > held.until || !list.contains(held.row)) return false;
  held.row.scrollIntoView({ block: "center" });
  return true;
}

/** Scrolls to a message already in the list and flashes it. False if it isn't there. */
export function jumpTo(id: string): boolean {
  const row = document.querySelector<HTMLElement>(`.stream [data-message="${CSS.escape(id)}"]`);
  const list = row?.closest<HTMLElement>(".stream");
  if (!row || !list) return false;
  // Pictures and link previews on the way load late and move everything, so
  // the list keeps this message in place for a moment.
  held = { row, until: Date.now() + HOLD_MS };
  const far = Math.abs(row.getBoundingClientRect().top - list.getBoundingClientRect().top) > list.clientHeight * 2;
  row.scrollIntoView({ block: "center", behavior: far ? "auto" : "smooth" });
  row.classList.remove("flash");
  void row.offsetWidth; // restart the animation
  row.classList.add("flash");
  return true;
}

/** Changes a message in place: Enter saves, Escape cancels. */
function EditBox({
  message,
  onSave,
  onCancel,
}: {
  message: Message;
  onSave: (text: string) => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState(message.text);
  const ref = useRef<HTMLTextAreaElement>(null);
  const empty = !text.trim() && message.files.length === 0;

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight + 2, 320)}px`;
  }, [text]);

  useEffect(() => {
    const el = ref.current;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
    el?.scrollIntoView({ block: "nearest" });
  }, []);

  function save() {
    if (empty) return;
    if (text.trim() === message.text) onCancel();
    else onSave(text.trim());
  }

  return (
    <div className="edit-box">
      <textarea
        ref={ref}
        rows={1}
        value={text}
        maxLength={4000}
        aria-label="Edit message"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onCancel();
          } else if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            save();
          }
        }}
        spellCheck
      />
      <div className="edit-actions">
        <button type="button" onClick={save} disabled={empty}>
          Save
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

function Quote({ reply }: { reply: ReplyView }) {
  if (!reply.author) {
    return <div className="quote missing">Original message isn't available</div>;
  }
  const text = plainText(reply.text) || (reply.files === 1 ? "a file" : `${reply.files} files`);
  return (
    <button type="button" className="quote" onClick={() => jumpTo(reply.id)} title="Go to the message">
      <span className="quote-author">{reply.author.name}</span> <span className="quote-text">{text}</span>
    </button>
  );
}

export function MessageRow({
  message,
  head,
  actions,
}: {
  message: Message;
  head: boolean;
  actions?: MessageActions;
}) {
  const editing = actions?.editing === message.id;
  const classes = ["row", head && "head", message.system && "system", message.mine && "self", message.mentions_me && "mentions-me", message.session && "anonymous"]
    .filter(Boolean)
    .join(" ");
  const openPerson = useOpenPerson();
  const members = useContext(MembersContext);
  const mentioned = (message.mentions ?? [])
    .map((id) => members.find((m) => m.id === id))
    .filter((m) => m !== undefined);
  const names = mentioned.map((m) => m.name);
  const mine =
    mentioned.find((m) => m.me)?.name ?? (message.mentions_me ? (members.find((m) => m.me)?.name ?? null) : null);
  const written = new Date(message.ts).toLocaleString();
  const blocks = useMemo(() => parseMarkdown(message.text), [message.text]);
  const link = message.system ? null : previewLink(blocks);
  return (
    <div className={classes} data-message={message.system ? undefined : message.id}>
      <time dateTime={new Date(message.ts).toISOString()} title={written}>
        {formatTime(message.ts)}
      </time>
      {head && !message.system && (
        <span className="avatar" aria-hidden="true" style={{ "--hue": avatarHue(message.author.id) } as CSSProperties}>
          <Face id={message.author.id} name={message.author.name} />
        </span>
      )}
      {/* Every row carries the name; the message style decides when it shows. */}
      {message.system ? (
        <span className="author">*</span>
      ) : (
        <button type="button" className="author" onClick={(e) => openPerson(message.author.id, e.currentTarget)}>
          {message.author.name}
        </button>
      )}
      <div className="text">
        {message.replies?.map((reply) => (
          <Quote key={reply.id} reply={reply} />
        ))}
        {editing ? (
          <EditBox
            message={message}
            onSave={(text) => actions.onSaveEdit(message, text)}
            onCancel={actions.onCancelEdit}
          />
        ) : (
          <Body blocks={blocks} names={names} mine={mine} />
        )}
        {message.edited && !editing && (
          <span className="edited" title={`Edited ${new Date(message.edited).toLocaleString()}`}>
            edited
          </span>
        )}
        {message.pinned && <span className="pinned-mark">pinned</span>}
        {message.late && (
          <span
            className="late"
            title={`Written ${written}, arrived ${new Date(message.received_at).toLocaleString()}`}
          >
            arrived later
          </span>
        )}
        {link && <LinkCard url={link} />}
        {message.files?.map((file) => (
          <Attachment key={file.hash} file={file} />
        ))}
      </div>
      {actions && !message.system && !editing && (
        <div className="row-actions">
          <button type="button" onClick={() => actions.onReply(message)}>
            Reply
          </button>
          <button type="button" onClick={() => actions.onPin(message)}>
            {message.pinned ? "Unpin" : "Pin"}
          </button>
          {message.mine && (
            <>
              <button type="button" onClick={() => actions.onEdit(message)}>
                Edit
              </button>
              <button type="button" className="delete" onClick={() => actions.onDelete(message)}>
                Delete
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}

export function MessageList(props: Props) {
  const { channelId, channelName, messages, awayFrom, hasMore, loaded, loadingOlder, onLoadOlder, actions } = props;
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const last = useRef({ channelId, firstId: null as string | null, lastId: null as string | null, height: 0, jumped: false });
  const items = useMemo(() => buildStream(messages, awayFrom), [messages, awayFrom]);
  const content = useRef<HTMLDivElement>(null);
  // Set while you're reading further up: the newest message you had seen.
  const [away, setAway] = useState<{ after: string | null } | null>(null);
  const newest = messages[messages.length - 1]?.id ?? null;
  const missed = away
    ? messages.slice(messages.findIndex((m) => m.id === away.after) + 1).filter((m) => !m.mine && !m.system).length
    : 0;

  // Pictures and videos load after the first scroll and push things down. If
  // you were at the bottom, stay there.
  useEffect(() => {
    const inner = content.current;
    const el = ref.current;
    if (!inner || !el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (!keepHeld(el) && stick.current) el.scrollTop = el.scrollHeight;
    });
    observer.observe(inner);
    const letGo = () => {
      held = null;
    };
    const signs = ["wheel", "pointerdown", "keydown", "touchmove"] as const;
    for (const sign of signs) el.addEventListener(sign, letGo, { passive: true });
    return () => {
      observer.disconnect();
      for (const sign of signs) el.removeEventListener(sign, letGo);
    };
  }, []);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const firstId = messages[0]?.id ?? null;
    const prev = last.current;
    let jumped = prev.channelId === channelId ? prev.jumped : false;

    if (prev.channelId !== channelId) {
      stick.current = true;
      el.scrollTop = el.scrollHeight;
    }
    // Sending something takes you down to it.
    const latest = messages[messages.length - 1];
    if (prev.channelId === channelId && prev.lastId && latest?.mine && latest.id !== prev.lastId && Date.now() - latest.ts < 10_000) {
      held = null;
      stick.current = true;
    }
    const away = el.querySelector<HTMLElement>(".away");
    if (away && !jumped && loaded) {
      // Opening a channel with unread messages: start at the "while you were away" line.
      el.scrollTop = away.offsetTop - 24;
      stick.current = false;
      jumped = true;
    } else if (prev.channelId === channelId && prev.firstId !== null && firstId !== prev.firstId && !stick.current) {
      el.scrollTop += el.scrollHeight - prev.height; // older messages were added above
    } else if (!keepHeld(el) && stick.current) {
      el.scrollTop = el.scrollHeight;
    }
    last.current = { channelId, firstId, lastId: latest?.id ?? null, height: el.scrollHeight, jumped };
    if (stick.current) setAway(null);
  }, [items, channelId, messages, loaded]);

  function onScroll() {
    const el = ref.current;
    if (!el) return;
    const below = el.scrollHeight - el.scrollTop - el.clientHeight;
    stick.current = below < 48;
    if (stick.current) setAway(null);
    else if (below > 200) setAway((a) => a ?? { after: newest });
  }

  function toBottom() {
    const el = ref.current;
    held = null;
    if (!el) return;
    const far = el.scrollHeight - el.scrollTop > el.clientHeight * 4;
    const still = far || matchMedia("(prefers-reduced-motion: reduce)").matches;
    el.scrollTo({ top: el.scrollHeight, behavior: still ? "auto" : "smooth" });
    document.getElementById("composer-input")?.focus({ preventScroll: true });
  }

  return (
    <div className="stream-area">
      <div className="stream" ref={ref} onScroll={onScroll} role="log" aria-label={`Messages in ${channelName}`}>
        <div className="stream-top">
          {hasMore && (
            <button className="ghost" onClick={onLoadOlder} disabled={loadingOlder} type="button">
              {loadingOlder ? "Loading…" : "Load older messages"}
            </button>
          )}
        </div>

        <div ref={content}>
          {items.map((item) => {
            if (item.kind === "day") {
              return (
                <div className="day" key={item.key} role="separator">
                  <span>{item.label}</span>
                </div>
              );
            }
            if (item.kind === "away") {
              return (
                <div className="away" key={item.key} role="separator">
                  <span>While you were away</span>
                </div>
              );
            }
            return <MessageRow key={item.key} message={item.message} head={item.head} actions={actions} />;
          })}
        </div>
      </div>
      {away && (
        <button
          type="button"
          className="to-bottom"
          onClick={toBottom}
          title="Go to the latest message"
          aria-label={missed ? `Go to the latest message, ${missed} new` : "Go to the latest message"}
        >
          {missed > 0 && <span>{missed} new</span>}
          <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
            <path d="M8 2v11M3 8.5 8 13.5l5-5" fill="none" stroke="currentColor" strokeWidth="1.5" />
          </svg>
        </button>
      )}
    </div>
  );
}
