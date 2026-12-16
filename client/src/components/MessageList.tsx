import { memo, useLayoutEffect, useMemo, useRef, type CSSProperties } from "react";
import { avatarHue, initials } from "../lib/appearance";
import { buildStream, formatTime, splitLinks } from "../lib/format";
import type { Message } from "../types";

interface Props {
  channelId: string;
  channelName: string;
  messages: Message[];
  awayFrom: string | null;
  hasMore: boolean;
  loaded: boolean;
  loadingOlder: boolean;
  onLoadOlder: () => void;
}

export const Body = memo(function Body({ text }: { text: string }) {
  return (
    <>
      {splitLinks(text).map((part, i) =>
        part.href ? (
          <a key={i} href={part.href} target="_blank" rel="noopener noreferrer">
            {part.text}
          </a>
        ) : (
          <span key={i}>{part.text}</span>
        ),
      )}
    </>
  );
});

export function MessageRow({ message, head }: { message: Message; head: boolean }) {
  const classes = ["row", head && "head", message.system && "system", message.mine && "self"].filter(Boolean).join(" ");
  const written = new Date(message.ts).toLocaleString();
  return (
    <div className={classes}>
      <time dateTime={new Date(message.ts).toISOString()} title={written}>
        {formatTime(message.ts)}
      </time>
      {head && !message.system && (
        <span className="avatar" aria-hidden="true" style={{ "--hue": avatarHue(message.author.id) } as CSSProperties}>
          {initials(message.author.name)}
        </span>
      )}
      {/* Every row carries the name; the message style decides when it shows. */}
      <span className="author">{message.system ? "*" : message.author.name}</span>
      <span className="text">
        <Body text={message.text} />
        {message.late && (
          <span className="late" title={`Written ${written}, arrived ${new Date(message.received_at).toLocaleString()}`}>
            arrived later
          </span>
        )}
      </span>
    </div>
  );
}

export function MessageList(props: Props) {
  const { channelId, channelName, messages, awayFrom, hasMore, loaded, loadingOlder, onLoadOlder } = props;
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const last = useRef({ channelId, firstId: null as string | null, height: 0, jumped: false });
  const items = useMemo(() => buildStream(messages, awayFrom), [messages, awayFrom]);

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
        return <MessageRow key={item.key} message={item.message} head={item.head} />;
      })}
    </div>
  );
}
