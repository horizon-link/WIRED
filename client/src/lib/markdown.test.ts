import { describe, expect, it } from "vitest";
import { parseInline, parseMarkdown, plainText, previewLink, type Inline } from "./markdown";

const t = (text: string): Inline => ({ kind: "text", text });

describe("inline marks", () => {
  it("reads bold, italic, strike and spoilers", () => {
    expect(parseInline("**a** *b* ~~c~~ ||d||")).toEqual([
      { kind: "strong", children: [t("a")] },
      t(" "),
      { kind: "em", children: [t("b")] },
      t(" "),
      { kind: "del", children: [t("c")] },
      t(" "),
      { kind: "spoiler", children: [t("d")] },
    ]);
  });

  it("nests them", () => {
    expect(parseInline("***both***")).toEqual([{ kind: "strong", children: [{ kind: "em", children: [t("both")] }] }]);
    expect(parseInline("*it's **very** good*")).toEqual([
      { kind: "em", children: [t("it's "), { kind: "strong", children: [t("very")] }, t(" good")] },
    ]);
  });

  it("leaves underscores alone", () => {
    expect(parseInline("__init__ and _x_")).toEqual([t("__init__ and _x_")]);
  });

  it("needs the marks to hug the text", () => {
    expect(parseInline("2 * 3 * 4")).toEqual([t("2 * 3 * 4")]);
    expect(parseInline("a || b || c")).toEqual([t("a || b || c")]);
    expect(parseInline("** not bold **")).toEqual([t("** not bold **")]);
  });

  it("keeps unmatched marks as typed", () => {
    expect(parseInline("**oops")).toEqual([t("**oops")]);
    expect(parseInline("a*b")).toEqual([t("a*b")]);
    expect(parseInline("~tilde~")).toEqual([t("~tilde~")]);
  });

  it("escapes with a backslash", () => {
    expect(parseInline("\\*not italic\\*")).toEqual([t("*not italic*")]);
    expect(parseInline("C:\\Users\\me")).toEqual([t("C:\\Users\\me")]);
  });

  it("doesn't look inside code or links", () => {
    expect(parseInline("**`a**b`**")).toEqual([{ kind: "strong", children: [{ kind: "code", code: "a**b" }] }]);
    expect(parseInline("see https://x.com/a*b*c now")).toEqual([
      t("see "),
      { kind: "link", href: "https://x.com/a*b*c" },
      t(" now"),
    ]);
    expect(parseInline("*see https://x.com*")).toEqual([
      { kind: "em", children: [t("see "), { kind: "link", href: "https://x.com" }] },
    ]);
  });
});

describe("blocks", () => {
  it("reads headings, quotes and lists", () => {
    expect(parseMarkdown("# Title\n> quoted\n> more\n- one\n- two\n3. three\ntext")).toEqual([
      { kind: "heading", level: 1, content: [t("Title")] },
      { kind: "quote", children: [{ kind: "para", content: [t("quoted\nmore")] }] },
      {
        kind: "list",
        ordered: false,
        start: 1,
        items: [
          { content: [t("one")], children: [] },
          { content: [t("two")], children: [] },
        ],
      },
      { kind: "list", ordered: true, start: 3, items: [{ content: [t("three")], children: [] }] },
      { kind: "para", content: [t("text")] },
    ]);
  });

  it("nests lists by indentation", () => {
    const [list] = parseMarkdown("- a\n  - b\n- c");
    expect(list).toEqual({
      kind: "list",
      ordered: false,
      start: 1,
      items: [
        {
          content: [t("a")],
          children: [{ kind: "list", ordered: false, start: 1, items: [{ content: [t("b")], children: [] }] }],
        },
        { content: [t("c")], children: [] },
      ],
    });
  });

  it("only takes up to three #, and needs the space", () => {
    expect(parseMarkdown("#### four")).toEqual([{ kind: "para", content: [t("#### four")] }]);
    expect(parseMarkdown("#hashtag")).toEqual([{ kind: "para", content: [t("#hashtag")] }]);
  });

  it("needs a space after > so faces stay faces", () => {
    expect(parseMarkdown(">_<")).toEqual([{ kind: "para", content: [t(">_<")] }]);
  });

  it("keeps code blocks untouched", () => {
    expect(parseMarkdown("look:\n```rs\n# not a heading\n**x**\n```\nok")).toEqual([
      { kind: "para", content: [t("look:")] },
      { kind: "code", lang: "rs", code: "# not a heading\n**x**" },
      { kind: "para", content: [t("ok")] },
    ]);
  });

  it("drops blank lines around blocks", () => {
    expect(parseMarkdown("hi\n\n## Next\n\nmore")).toEqual([
      { kind: "para", content: [t("hi")] },
      { kind: "heading", level: 2, content: [t("Next")] },
      { kind: "para", content: [t("more")] },
    ]);
  });

  it("keeps plain messages as they were", () => {
    expect(parseMarkdown("hey\n\nhow are you?")).toEqual([{ kind: "para", content: [t("hey\n\nhow are you?")] }]);
  });
});

describe("plain text", () => {
  it("drops marks and hides spoilers", () => {
    expect(plainText("**the** ending: ||they win||\n- yes")).toBe("the ending: [spoiler] yes");
  });
});

describe("links", () => {
  it("finds http and https links and drops trailing punctuation", () => {
    expect(parseInline("see https://example.org/a?b=1, ok")).toEqual([
      t("see "),
      { kind: "link", href: "https://example.org/a?b=1" },
      t(", ok"),
    ]);
  });

  it("never links other schemes", () => {
    expect(parseInline("javascript:alert(1) file:///etc/passwd")).toEqual([t("javascript:alert(1) file:///etc/passwd")]);
  });

  it("previews the first link, but not one in code or a spoiler", () => {
    expect(previewLink(parseMarkdown("see https://example.org/a, and https://x.y"))).toBe("https://example.org/a");
    expect(previewLink(parseMarkdown("||https://secret.org|| `https://code.org` https://ok.org"))).toBe("https://ok.org");
    expect(previewLink(parseMarkdown("nothing"))).toBeNull();
  });
});
