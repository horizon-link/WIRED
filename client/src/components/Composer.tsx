import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { Member, Message } from "../types";
import { plainText } from "../lib/markdown";

interface Props {
  username: string;
  channelName: string;
  disabled: boolean;
  onSend: (text: string) => void;
  onTyping: () => void;
  /** The + button: pick files from the computer. */
  onAttach: () => void;
  /** Files pasted into the box. */
  onPasteFiles: (files: File[]) => void;
  /**
   * Ctrl+V with something the page can't read itself (files copied in a file
   * manager, a screenshot). Resolves false if there was nothing to send.
   */
  onPasteClipboard: () => Promise<boolean>;
  /** Messages this one will reply to. */
  replies: Message[];
  onRemoveReply: (id: string) => void;
  onClearReplies: () => void;
  /** For @mention suggestions. */
  members: Member[];
  /** Arrow up in an empty box: edit your last message. */
  onEditLast: () => void;
}

/** "@query" right before the caret, if the user is typing a mention. */
interface Suggest {
  start: number;
  query: string;
  index: number;
}

const MAX_SUGGESTIONS = 8;

const MAX = 4000;

export function Composer({
  username,
  channelName,
  disabled,
  onSend,
  onTyping,
  onAttach,
  onPasteFiles,
  onPasteClipboard,
  replies,
  onRemoveReply,
  onClearReplies,
  members,
  onEditLast,
}: Props) {
  const [text, setText] = useState("");
  const [suggest, setSuggest] = useState<Suggest | null>(null);
  const ref = useRef<HTMLTextAreaElement>(null);

  const others = members.filter((m) => !m.me);
  const matches = suggest
    ? others.filter((m) => m.name.toLowerCase().startsWith(suggest.query.toLowerCase())).slice(0, MAX_SUGGESTIONS)
    : [];
  const showing = suggest !== null && matches.length > 0;

  function look(value: string, caret: number) {
    const before = value.slice(0, caret);
    const found = /(^|\s)@([^\s@]{0,32})$/.exec(before);
    if (!found) return setSuggest(null);
    const query = found[2];
    setSuggest((old) => ({
      start: caret - query.length - 1,
      query,
      index: old?.query === query ? old.index : 0,
    }));
  }

  function pick(member: Member) {
    const box = ref.current;
    if (!box || !suggest) return;
    const insert = `@${member.name} `;
    const next = text.slice(0, suggest.start) + insert + text.slice(box.selectionStart);
    setText(next);
    setSuggest(null);
    caret.current = suggest.start + insert.length;
  }

  // Put the caret right after an inserted @name, before anything else is typed.
  const caret = useRef<number | null>(null);
  useLayoutEffect(() => {
    const box = ref.current;
    if (box && caret.current !== null) {
      box.focus();
      box.setSelectionRange(caret.current, caret.current);
      caret.current = null;
    }
  }, [text]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [text]);

  useLayoutEffect(() => {
    ref.current?.focus();
  }, [channelName]);

  function submit() {
    const value = text.trim();
    if (!value) return;
    onSend(value);
    setText("");
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (showing && suggest) {
      const move = { ArrowDown: 1, ArrowUp: -1 }[event.key as "ArrowDown" | "ArrowUp"];
      if (move) {
        event.preventDefault();
        setSuggest({
          ...suggest,
          index: (suggest.index + move + matches.length) % matches.length,
        });
        return;
      }
      if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
        event.preventDefault();
        pick(matches[suggest.index] ?? matches[0]);
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setSuggest(null);
        return;
      }
    }
    if (event.key === "Escape" && replies.length > 0) {
      event.preventDefault();
      onClearReplies();
      return;
    }
    if (event.key === "ArrowUp" && !text) {
      event.preventDefault();
      onEditLast();
      return;
    }
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      submit();
    }
  }

  const left = MAX - text.length;

  return (
    <div className="composer-box">
      {replies.length > 0 && (
        <ul className="replying" aria-label="Replying to">
          {replies.map((m) => (
            <li key={m.id}>
              <span className="replying-label">Replying to</span> <span className="quote-author">{m.author.name}</span>{" "}
              <span className="quote-text">
                {plainText(m.text) || (m.files.length === 1 ? "a file" : `${m.files.length} files`)}
              </span>
              <button
                type="button"
                className="replying-remove"
                onClick={() => {
                  onRemoveReply(m.id);
                  ref.current?.focus();
                }}
                aria-label={`Don't reply to ${m.author.name}'s message`}
                title="Remove"
              >
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
      {showing && suggest && (
        <ul className="mention-list" role="listbox" aria-label="Mention someone">
          {matches.map((m, i) => (
            <li key={m.id} role="option" aria-selected={i === suggest.index}>
              <button
                type="button"
                tabIndex={-1}
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(m);
                }}
              >
                @{m.name}
              </button>
            </li>
          ))}
        </ul>
      )}
      <form
        className="composer"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <label className="prompt" htmlFor="composer-input">
          {username}@wired:~/{channelName}$
        </label>
        <textarea
          id="composer-input"
          ref={ref}
          rows={1}
          value={text}
          maxLength={MAX}
          aria-label={`Message #${channelName}`}
          disabled={disabled}
          onChange={(e) => {
            setText(e.target.value);
            look(e.target.value, e.target.selectionStart);
            if (e.target.value) onTyping();
          }}
          onKeyDown={onKeyDown}
          onClick={(e) => look(e.currentTarget.value, e.currentTarget.selectionStart)}
          onBlur={() => setSuggest(null)}
          onPaste={(e) => {
            const data = e.clipboardData;
            const pasted = Array.from(data.files);
            if (pasted.length) {
              e.preventDefault();
              onPasteFiles(pasted);
              return;
            }
            // Copied files show up as their paths, and pictures sometimes not at
            // all: let the app look at the clipboard, and paste the text if it
            // turns out to be just text.
            const text = data.getData("text/plain");
            if (text && !looksLikePaths(text)) return;
            e.preventDefault();
            const box = e.currentTarget;
            const [start, end] = [box.selectionStart, box.selectionEnd];
            onPasteClipboard().then((sent) => {
              if (!sent && text) setText((t) => t.slice(0, start) + text + t.slice(end));
            });
          }}
          spellCheck
        />
        <button type="button" className="attach" onClick={onAttach} aria-label="Send files" title="Send files">
          +
        </button>
        {left < 300 && <span className={left < 50 ? "count warn" : "count"}>{left}</span>}
      </form>
    </div>
  );
}

/** Every line is a file path or file:// link, the way file managers copy files. */
function looksLikePaths(text: string): boolean {
  const lines = text.split(/\r?\n/).filter((l) => l.trim() && !l.startsWith("#"));
  return lines.length > 0 && lines.every((l) => /^(file:\/\/|\/|[A-Za-z]:\\)/.test(l.trim()));
}
