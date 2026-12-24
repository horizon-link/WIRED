import { useEffect, useState } from "react";
import type { Bridge } from "../bridge";
import { ago } from "../lib/format";
import type { Channel, Message } from "../types";
import { MessageRow } from "./MessageList";

interface Props {
  bridge: Bridge;
  channels: Channel[];
  unread: Record<string, number>;
  onOpen: (channelId: string) => void;
}

interface Section {
  channel: Channel;
  count: number;
  messages: Message[];
}

const PREVIEW = 5;

/** Everything that arrived while you were away, grouped by channel. */
export function Missed({ bridge, channels, unread, onOpen }: Props) {
  const [sections, setSections] = useState<Section[] | null>(null);

  useEffect(() => {
    let live = true;
    const waiting = channels.filter((c) => (unread[c.id] ?? 0) > 0);
    Promise.all(
      waiting.map(async (channel) => {
        const page = await bridge.messages(channel.id, undefined, 100);
        const from = page.messages.findIndex((m) => m.id === page.first_unread);
        // Not in this page: there's so much new that all of the page is.
        const fresh = page.first_unread ? page.messages.slice(Math.max(from, 0)).filter((m) => !m.mine) : [];
        return { channel, count: unread[channel.id] ?? fresh.length, messages: fresh.slice(-PREVIEW) };
      }),
    ).then((result) => live && setSections(result));
    return () => {
      live = false;
    };
  }, [bridge, channels, unread]);

  return (
    <>
      <header className="room-head">
        <h1>While you were away</h1>
      </header>
      <div className="stream missed">
        {sections === null ? null : sections.length === 0 ? (
          <p className="stream-start missed-empty">You're all caught up.</p>
        ) : (
          sections.map(({ channel, count, messages }) => (
            <section key={channel.id} className="missed-section">
              <header className="missed-head">
                <h2>
                  <span className="hash">#</span>
                  {channel.name}
                </h2>
                <span className="missed-meta">
                  {count} new{messages.length > 0 && `, latest ${ago(messages[messages.length - 1].ts)}`}
                </span>
                <button type="button" className="ghost" onClick={() => onOpen(channel.id)}>
                  Open #{channel.name}
                </button>
              </header>
              {count > messages.length && <p className="field-hint missed-more">Showing the latest {messages.length}.</p>}
              {messages.map((m, i) => (
                <MessageRow key={m.id} message={m} head={i === 0 || messages[i - 1].author.id !== m.author.id} />
              ))}
            </section>
          ))
        )}
      </div>
    </>
  );
}
