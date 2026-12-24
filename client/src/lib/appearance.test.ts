import { describe, expect, it } from "vitest";
import {
  DEFAULT_APPEARANCE,
  applyAppearance,
  asksFor,
  avatarHue,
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

describe("the login screen", () => {
  it("keeps showing the picture for whoever had one, until they choose", () => {
    expect(parseAppearance('{"background":"custom"}').login).toBe("picture");
    expect(parseAppearance('{"background":"theme"}').login).toBe("wired");
    expect(parseAppearance('{"background":"custom","login":"wired"}').login).toBe("wired");
  });
});
