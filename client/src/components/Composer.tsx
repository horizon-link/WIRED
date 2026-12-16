import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";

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
}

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
}: Props) {
  const [text, setText] = useState("");
  const ref = useRef<HTMLTextAreaElement>(null);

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
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      submit();
    }
  }

  const left = MAX - text.length;

  return (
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
          if (e.target.value) onTyping();
        }}
        onKeyDown={onKeyDown}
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
  );
}

/** Every line is a file path or file:// link, the way file managers copy files. */
function looksLikePaths(text: string): boolean {
  const lines = text.split(/\r?\n/).filter((l) => l.trim() && !l.startsWith("#"));
  return lines.length > 0 && lines.every((l) => /^(file:\/\/|\/|[A-Za-z]:\\)/.test(l.trim()));
}
