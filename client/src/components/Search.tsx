import { useEffect, useRef, useState } from "react";
import { errorText, type Bridge } from "../bridge";
import type { Channel, Found, Message } from "../types";
import { MessageRow } from "./MessageList";

/** Finding messages in this channel or in all of them, under a button in the header. */
export function Search({
  bridge,
  channel,
  channels,
  onGoTo,
}: {
  bridge: Bridge;
  channel: Channel;
  channels: Channel[];
  /** Resolves to false when the message is too far back to scroll to. */
  onGoTo: (message: Message) => Promise<boolean>;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [everywhere, setEverywhere] = useState(false);
  const [found, setFound] = useState<Found | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [going, setGoing] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const where = everywhere ? null : channel.id;

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") {
        if (document.querySelector("dialog[open], .dialog")) return;
        e.preventDefault();
        setOpen(true);
        input.current?.select();
      }
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, []);

  useEffect(() => {
    if (!open) return;
    input.current?.select();
    const away = (e: PointerEvent) => {
      const at = e.target as Element;
      if (!ref.current?.contains(at) && !at.closest("dialog")) setOpen(false);
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && !document.querySelector("dialog[open]") && setOpen(false);
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", key);
    };
  }, [open]);

  // Searches a moment after you stop typing, and again when a message changes.
  useEffect(() => {
    if (!open) return;
    setNote(null);
    if (!query.trim()) {
      setFound(null);
      return;
    }
    let current = true;
    const run = () =>
      bridge
        .search(query, where)
        .then((f) => current && setFound(f))
        .catch((err) => current && setNote(errorText(err)));
    const timer = setTimeout(run, 200);
    const stop = bridge.onEvent((e) => {
      if (["removed", "changed", "session_erased"].includes(e.type)) run();
    });
    return () => {
      current = false;
      clearTimeout(timer);
      stop.then((f) => f());
    };
  }, [bridge, open, query, where]);

  async function go(message: Message) {
    setGoing(true);
    setNote(null);
    try {
      if (await onGoTo(message)) setOpen(false);
      else setNote("That message is too far back to scroll to.");
    } finally {
      setGoing(false);
    }
  }

  return (
    <div className="search" ref={ref}>
      <button type="button" className="ghost" aria-expanded={open} onClick={() => setOpen(!open)} title="Ctrl+F">
        Search
      </button>
      {open && (
        <section className="pins-panel" aria-label="Search messages">
          <div className="search-form">
            <input
              ref={input}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Words or a file name"
              aria-label="Search messages"
              autoFocus
            />
            <div className="tabs" role="group" aria-label="Where">
              <button type="button" className="tab" aria-pressed={!everywhere} onClick={() => setEverywhere(false)}>
                #{channel.name}
              </button>
              <button type="button" className="tab" aria-pressed={everywhere} onClick={() => setEverywhere(true)}>
                All channels
              </button>
            </div>
          </div>
          {note && <p className="field-hint">{note}</p>}
          {found && found.messages.length === 0 && <p className="field-hint">Nothing found.</p>}
          {found && found.messages.length > 0 && (
            <ul>
              {found.messages.map((m) => (
                <li key={m.id}>
                  {everywhere && (
                    <span className="search-where">#{channels.find((c) => c.id === m.channel)?.name}</span>
                  )}
                  <MessageRow message={m} head />
                  <div className="pin-actions">
                    <button type="button" disabled={going} onClick={() => go(m)}>
                      Go to message
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )}
          {found?.more && <p className="field-hint">These are the newest {found.messages.length}.</p>}
        </section>
      )}
    </div>
  );
}
