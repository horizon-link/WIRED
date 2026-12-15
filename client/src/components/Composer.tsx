import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";

interface Props {
  username: string;
  channelName: string;
  disabled: boolean;
  onSend: (text: string) => void;
  onTyping: () => void;
}

const MAX = 4000;

export function Composer({ username, channelName, disabled, onSend, onTyping }: Props) {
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
        placeholder={disabled ? "Reconnecting…" : `Message #${channelName}`}
        onChange={(e) => {
          setText(e.target.value);
          if (e.target.value) onTyping();
        }}
        onKeyDown={onKeyDown}
        spellCheck
      />
      {left < 300 && <span className={left < 50 ? "count warn" : "count"}>{left}</span>}
    </form>
  );
}
