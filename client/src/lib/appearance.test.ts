import { describe, expect, it } from "vitest";
import {
  DEFAULT_APPEARANCE,
  applyAppearance,
  asksFor,
  avatarHue,
  contrastColors,
  customPalette,
  hexToHsv,
  hsvToHex,
  initials,
  parseAppearance,
} from "./appearance";

describe("appearance", () => {
  it("falls back to defaults for missing or broken settings", () => {
    expect(parseAppearance(null)).toEqual(DEFAULT_APPEARANCE);
    expect(parseAppearance("not json")).toEqual(DEFAULT_APPEARANCE);
    const a = parseAppearance(JSON.stringify({ theme: "xp", style: "nope", custom: "red", text: "large" }));
    expect(a.theme).toBe("xp");
    expect(a.style).toBe("columns");
    expect(a.custom).toBe(DEFAULT_APPEARANCE.custom);
    expect(a.text).toBe("large");
  });

  it("asks about links, except for sites you trust", () => {
    const look = parseAppearance(JSON.stringify({ trustedSites: ["https://example.org", 5, "nope"] }));
    expect(look.trustedSites).toEqual(["https://example.org"]);
    expect(asksFor("https://example.org/a?b=c", look)).toBe(false);
    // Neither look-alikes nor the unencrypted site count as the same one.
    expect(asksFor("https://example.org.evil.net/", look)).toBe(true);
    expect(asksFor("https://example.org@evil.net/", look)).toBe(true);
    expect(asksFor("http://example.org/", look)).toBe(true);
    expect(asksFor("https://evil.net/", { ...look, askLinks: false })).toBe(false);
  });

  it("converts colors both ways", () => {
    for (const hex of ["#ff0000", "#00ff00", "#0000ff", "#7fe7ec", "#b48cff", "#000000", "#ffffff"]) {
      expect(hsvToHex(hexToHsv(hex))).toBe(hex);
    }
    expect(hexToHsv("#ff0000")).toEqual({ h: 0, s: 1, v: 1 });
  });

  it("picks readable text for the custom accent", () => {
    expect(customPalette("#ffff66")["--on-signal"]).toBe("#0a0a0c");
    expect(customPalette("#3a0ca3")["--on-signal"]).toBe("#ffffff");
  });

  it("applies and clears custom colors", () => {
    const props = new Map<string, string>();
    const root = {
      toggleAttribute: () => false,
      dataset: {} as Record<string, string>,
      style: {
        setProperty: (k: string, v: string) => props.set(k, v),
        removeProperty: (k: string) => props.delete(k),
        getPropertyValue: (k: string) => props.get(k) ?? "",
      },
    } as unknown as HTMLElement;
    applyAppearance({ ...DEFAULT_APPEARANCE, theme: "custom", custom: "#ff0000" }, root);
    expect(root.dataset.theme).toBe("custom");
    expect(root.style.getPropertyValue("--signal")).toBe("#ff0000");
    applyAppearance({ ...DEFAULT_APPEARANCE, theme: "amber" }, root);
    expect(root.style.getPropertyValue("--signal")).toBe("");
  });

  it("gives everyone a stable avatar", () => {
    expect(avatarHue("abc")).toBe(avatarHue("abc"));
    expect(initials("  lain ")).toBe("L");
    expect(initials("ñandu")).toBe("Ñ");
    expect(initials("")).toBe("?");
  });
});

describe("anonymity mode's colors", () => {
  const hue = (hex: string) => hexToHsv(hex).h;
  const apart = (a: number, b: number) => Math.min(Math.abs(a - b), 360 - Math.abs(a - b));

  it("turns blues red, and other colors into their opposite", () => {
    for (const blue of ["#7fe7ec", "#316ac5"]) {
      expect(apart(hue(contrastColors({ "--signal": blue })["--signal"]), 355)).toBeLessThan(4);
    }
    for (const other of ["#ffd166", "#c6a6ff", "#40c040"]) {
      expect(apart(hue(contrastColors({ "--signal": other })["--signal"]), hue(other))).toBeGreaterThan(170);
    }
    expect(hexToHsv(contrastColors({ "--signal": "#909090" })["--signal"]).s).toBeGreaterThan(0.4);
  });

  it("changes every color in a theme, wherever it's written", () => {
    const out = contrastColors({
      ...customPalette("#3060ff"),
      "--title": "linear-gradient(to bottom, #0a97ff 0%, #0058ee 8%)",
      "--tint": "rgb(49 106 197 / 0.07)",
      "--short": "#05e",
      "--clear": "#316ac512",
    });
    expect(out["--panel"]).toMatch(/^#[0-9a-f]{6}$/);
    expect(out["--title"]).toMatch(/^linear-gradient\(to bottom, #[0-9a-f]{6} 0%, #[0-9a-f]{6} 8%\)$/);
    expect(out["--title"]).not.toContain("#0058ee");
    expect(out["--short"]).toMatch(/^#[0-9a-f]{6}$/);
    expect(out["--clear"]).toMatch(/^#[0-9a-f]{6}12$/);
    expect(out["--tint"]).toMatch(/^rgb\(\d+ \d+ \d+ \/ 0.07\)$/);
  });
});

describe("the login screen", () => {
  it("keeps showing the picture for whoever had one, until they choose", () => {
    expect(parseAppearance('{"background":"custom"}').login).toBe("picture");
    expect(parseAppearance('{"background":"theme"}').login).toBe("wired");
    expect(parseAppearance('{"background":"custom","login":"wired"}').login).toBe("wired");
  });
});
