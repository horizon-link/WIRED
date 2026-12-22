import { useState, type ReactNode } from "react";
import type { Block, Inline } from "../lib/markdown";
import { CodeBlock } from "./Attachment";

/** How to draw plain text: the message list uses it to tint @mentions. */
export type TextRenderer = (text: string, key: number) => ReactNode;

const plain: TextRenderer = (text, key) => <span key={key}>{text}</span>;

function Spoiler({ children }: { children: ReactNode }) {
  const [shown, setShown] = useState(false);
  if (shown) return <span className="spoiler shown">{children}</span>;
  return (
    <span
      className="spoiler"
      role="button"
      tabIndex={0}
      title="Show spoiler"
      aria-label="Spoiler, press to show"
      onClick={() => setShown(true)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          setShown(true);
        }
      }}
    >
      <span aria-hidden="true">{children}</span>
    </span>
  );
}

function inline(parts: Inline[], text: TextRenderer): ReactNode[] {
  return parts.map((p, i) => {
    switch (p.kind) {
      case "text":
        return text(p.text, i);
      case "link":
        return (
          <a key={i} href={p.href} target="_blank" rel="noopener noreferrer">
            {p.href}
          </a>
        );
      case "code":
        return (
          <code key={i} className="inline-code">
            {p.code}
          </code>
        );
      case "strong":
        return <strong key={i}>{inline(p.children, text)}</strong>;
      case "em":
        return <em key={i}>{inline(p.children, text)}</em>;
      case "del":
        return <del key={i}>{inline(p.children, text)}</del>;
      case "spoiler":
        return <Spoiler key={i}>{inline(p.children, text)}</Spoiler>;
    }
  });
}

function blocks(list: Block[], text: TextRenderer): ReactNode[] {
  return list.map((b, i) => {
    switch (b.kind) {
      case "para":
        // A span, so a single-line message stays one line with "arrived later" after it.
        return (
          <span key={i} className="md-p">
            {inline(b.content, text)}
          </span>
        );
      case "heading":
        return (
          <div key={i} className={`md-h md-h${b.level}`} role="heading" aria-level={b.level + 2}>
            {inline(b.content, text)}
          </div>
        );
      case "quote":
        return (
          <blockquote key={i} className="md-quote">
            {blocks(b.children, text)}
          </blockquote>
        );
      case "list": {
        const items = b.items.map((item, j) => (
          <li key={j}>
            {inline(item.content, text)}
            {blocks(item.children, text)}
          </li>
        ));
        return b.ordered ? (
          <ol key={i} className="md-list" start={b.start}>
            {items}
          </ol>
        ) : (
          <ul key={i} className="md-list">
            {items}
          </ul>
        );
      }
      case "code":
        return <CodeBlock key={i} code={b.code} lang={b.lang} />;
    }
  });
}

export function Markdown({ blocks: list, text = plain }: { blocks: Block[]; text?: TextRenderer }) {
  return <>{blocks(list, text)}</>;
}
