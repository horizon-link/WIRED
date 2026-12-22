import { memo, useContext, useEffect, useLayoutEffect, useMemo, useRef, type CSSProperties, type ReactNode } from "react";
import { avatarHue, initials } from "../lib/appearance";
import { buildStream, firstLink, formatTime, splitCode, splitLinks } from "../lib/format";
import { Attachment, CodeBlock } from "./Attachment";
import { LinkCard } from "./LinkCard";
import type { Message, ReplyView } from "../types";
import { MembersContext, useOpenPerson } from "../lib/context";

interface Props {
  channelId: string;
  channelName: string;
  messages: Message[];
  awayFrom: string | null;
  hasMore: boolean;
  loaded: boolean;
  loadingOlder: boolean;
  onLoadOlder: () => void;
  /** The Reply button on a message. */
  onReply?: (message: Message) => void;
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

function Links({ text, names, mine }: { text: string; names: string[]; mine: string | null }) {
  return (
    <>
      {splitLinks(text).map((part, i) =>
        part.href ? (
          <a key={i} href={part.href} target="_blank" rel="noopener noreferrer">
            {part.text}
          </a>
        ) : (
          <Mentions key={i} text={part.text} names={names} mine={mine} />
        ),
      )}
    </>
  );
}

export const Body = memo(function Body({
  text,
  names = [],
  mine = null,
}: {
  text: string;
  /** Names of the members mentioned in it. */
  names?: string[];
  /** Your own name, if you're one of them. */
  mine?: string | null;
}) {
  return (
    <>
      {splitCode(text).map((seg, i) =>
        seg.kind === "block" ? (
          <CodeBlock key={i} code={seg.code} lang={seg.lang} />
        ) : seg.kind === "inline" ? (
          <code key={i} className="inline-code">
            {seg.code}
          </code>
        ) : (
          <Links key={i} text={seg.text} names={names} mine={mine} />
        ),
      )}
    </>
  );
});

/** Scrolls to a message already on screen and flashes it. */
function jumpTo(id: string) {
  const row = document.querySelector<HTMLElement>(`[data-message="${CSS.escape(id)}"]`);
  if (!row) return;
  row.scrollIntoView({ block: "center", behavior: "smooth" });
  row.classList.remove("flash");
  void row.offsetWidth; // restart the animation
  row.classList.add("flash");
}

function Quote({ reply }: { reply: ReplyView }) {
  if (!reply.author) {
    return <div className="quote missing">Original message isn't available</div>;
  }
  const text = reply.text || (reply.files === 1 ? "a file" : `${reply.files} files`);
  return (
    <button type="button" className="quote" onClick={() => jumpTo(reply.id)} title="Go to the message">
      <span className="quote-author">{reply.author.name}</span> <span className="quote-text">{text}</span>
    </button>
  );
}

export function MessageRow({
  message,
  head,
  onReply,
}: {
  message: Message;
  head: boolean;
  onReply?: (message: Message) => void;
}) {
  const classes = ["row", head && "head", message.system && "system", message.mine && "self", message.mentions_me && "mentions-me"]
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
  const link = message.system ? null : firstLink(message.text.replace(/```[\s\S]*?```/g, ""));
  return (
    <div className={classes} data-message={message.system ? undefined : message.id}>
      <time dateTime={new Date(message.ts).toISOString()} title={written}>
        {formatTime(message.ts)}
      </time>
      {head && !message.system && (
        <span className="avatar" aria-hidden="true" style={{ "--hue": avatarHue(message.author.id) } as CSSProperties}>
          {initials(message.author.name)}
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
        <Body text={message.text} names={names} mine={mine} />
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
      {onReply && !message.system && (
        <button type="button" className="reply-button" onClick={() => onReply(message)}>
          Reply
        </button>
      )}
    </div>
  );
}

export function MessageList(props: Props) {
  const { channelId, channelName, messages, awayFrom, hasMore, loaded, loadingOlder, onLoadOlder, onReply } = props;
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const last = useRef({ channelId, firstId: null as string | null, height: 0, jumped: false });
  const items = useMemo(() => buildStream(messages, awayFrom), [messages, awayFrom]);
  const content = useRef<HTMLDivElement>(null);

  // Pictures and videos load after the first scroll and push things down. If
  // you were at the bottom, stay there.
  useEffect(() => {
    const inner = content.current;
    const el = ref.current;
    if (!inner || !el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (stick.current) el.scrollTop = el.scrollHeight;
    });
    observer.observe(inner);
    return () => observer.disconnect();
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
    const away = el.querySelector<HTMLElement>(".away");
    if (away && !jumped && loaded) {
      // Opening a channel with unread messages: start at the "while you were away" line.
      el.scrollTop = away.offsetTop - 24;
      stick.current = false;
      jumped = true;
    } else if (prev.channelId === channelId && prev.firstId !== null && firstId !== prev.firstId && !stick.current) {
      el.scrollTop += el.scrollHeight - prev.height; // older messages were added above
    } else if (stick.current) {
      el.scrollTop = el.scrollHeight;
    }
    last.current = { channelId, firstId, height: el.scrollHeight, jumped };
  }, [items, channelId, messages, loaded]);

  function onScroll() {
    const el = ref.current;
    if (el) stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
  }

  return (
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
          return <MessageRow key={item.key} message={item.message} head={item.head} onReply={onReply} />;
        })}
      </div>
    </div>
  );
}
