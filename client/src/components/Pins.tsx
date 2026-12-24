import { useEffect, useRef, useState } from "react";
import type { Message } from "../types";
import { MessageRow } from "./MessageList";

/** The channel's pinned messages, under a button in the header. */
export function Pins({
  pins,
  onUnpin,
  onGoTo,
}: {
  pins: Message[];
  onUnpin: (message: Message) => void;
  /** Resolves to false when the message is too far back to scroll to. */
  onGoTo: (message: Message) => Promise<boolean>;
}) {
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    setNote(null);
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

  return (
    <div className="pins" ref={ref}>
      <button type="button" className="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
        Pinned{pins.length > 0 && ` ${pins.length}`}
      </button>
      {open && (
        <section className="pins-panel" aria-label="Pinned messages">
          {pins.length === 0 ? (
            <p className="field-hint">Nothing pinned here. Hover a message and press Pin.</p>
          ) : (
            <ul>
              {pins.map((m) => (
                <li key={m.id}>
                  <MessageRow message={m} head />
                  <div className="pin-actions">
                    <button
                      type="button"
                      onClick={async () => {
                        if (await onGoTo(m)) setOpen(false);
                        else setNote("That message is too far back to scroll to.");
                      }}
                    >
                      Go to message
                    </button>
                    <button type="button" onClick={() => onUnpin(m)}>
                      Unpin
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )}
          {note && <p className="field-hint">{note}</p>}
        </section>
      )}
    </div>
  );
}
