/** How WIRED looks on this computer. Saved locally, never sent to anyone. */

export const THEMES = [
  { id: "wired", label: "WIRED" },
  { id: "xp", label: "Windows XP" },
  { id: "amber", label: "Amber" },
  { id: "light", label: "Light" },
  { id: "navi", label: "Navi" },
  { id: "custom", label: "Custom" },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];
export type MessageStyle = "columns" | "irc" | "grouped";
export type Corners = "square" | "rounded";
export type TextSize = "small" | "normal" | "large";
export type Density = "compact" | "comfortable";
export type BackgroundMode = "off" | "theme" | "custom";
/** The login screen's scene: WIRED's own, or your picture. */
export type LoginScene = "wired" | "picture";

/** Which new messages show a desktop notification. */
export type NotifyMode = "all" | "mentions" | "none";

export interface Appearance {
  theme: ThemeId;
  /** The main color of the Custom theme, as #rrggbb. */
  custom: string;
  style: MessageStyle;
  corners: Corners;
  text: TextSize;
  density: Density;
  /** A picture behind the messages: the theme's own art, or one you chose. */
  background: BackgroundMode;
  login: LoginScene;
  /** How faded the background is, 0 (full) to 100 (invisible). */
  fade: number;
  /** Fetch titles and pictures for links (the site sees your IP). */
  linkPreviews: boolean;
  notify: NotifyMode;
  /** Ask before opening a link in the browser. */
  askLinks: boolean;
  /** Sites (like https://example.org) whose links open without asking. */
  trustedSites: string[];
  /** Ask before sending files. */
  askFiles: boolean;
}

export const DEFAULT_APPEARANCE: Appearance = {
  theme: "wired",
  custom: "#b48cff",
  style: "columns",
  corners: "square",
  text: "normal",
  density: "comfortable",
  background: "off",
  login: "wired",
  fade: 70,
  linkPreviews: false,
  notify: "all",
  askLinks: true,
  trustedSites: [],
  askFiles: true,
};

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return allowed.includes(value as T) ? (value as T) : fallback;
}

/** Reads saved settings, ignoring anything missing or from a different version. */
export function parseAppearance(json: string | null): Appearance {
  let raw: Record<string, unknown> = {};
  try {
    raw = json ? JSON.parse(json) : {};
  } catch {
    raw = {};
  }
  const d = DEFAULT_APPEARANCE;
  return {
    theme: oneOf(
      raw.theme,
      THEMES.map((t) => t.id),
      d.theme,
    ),
    custom: typeof raw.custom === "string" && /^#[0-9a-f]{6}$/i.test(raw.custom) ? raw.custom.toLowerCase() : d.custom,
    style: oneOf(raw.style, ["columns", "irc", "grouped"], d.style),
    corners: oneOf(raw.corners, ["square", "rounded"], d.corners),
    text: oneOf(raw.text, ["small", "normal", "large"], d.text),
    density: oneOf(raw.density, ["compact", "comfortable"], d.density),
    background: oneOf(raw.background, ["off", "theme", "custom"], d.background),
    // 0.12.0 showed your picture there whenever it was behind the chat.
    login: oneOf(raw.login, ["wired", "picture"], raw.background === "custom" ? "picture" : d.login),
    fade: typeof raw.fade === "number" && raw.fade >= 0 && raw.fade <= 100 ? Math.round(raw.fade) : d.fade,
    linkPreviews: raw.linkPreviews === true,
    notify: oneOf(raw.notify, ["all", "mentions", "none"], d.notify),
    askLinks: raw.askLinks !== false,
    trustedSites: Array.isArray(raw.trustedSites)
      ? raw.trustedSites.filter((s): s is string => typeof s === "string" && /^https?:\/\//.test(s))
      : [],
    askFiles: raw.askFiles !== false,
  };
}

// --- colors ---------------------------------------------------------------------------

export interface Hsv {
  h: number; // 0–360
  s: number; // 0–1
  v: number; // 0–1
}

export function hexToRgb(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

export function rgbToHex(r: number, g: number, b: number): string {
  return (
    "#" +
    [r, g, b]
      .map((c) =>
        Math.round(Math.min(255, Math.max(0, c)))
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")
  );
}

export function hsvToHex({ h, s, v }: Hsv): string {
  const f = (n: number) => {
    const k = (n + h / 60) % 6;
    return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));
  };
  return rgbToHex(f(5) * 255, f(3) * 255, f(1) * 255);
}

export function hexToHsv(hex: string): Hsv {
  const [r, g, b] = hexToRgb(hex).map((c) => c / 255);
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  let h = 0;
  if (d) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
  }
  return { h: (h * 60 + 360) % 360, s: max ? d / max : 0, v: max };
}

/** Relative luminance, for picking readable text on a color. */
function luminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((c) => {
    const x = c / 255;
    return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** A dark palette tinted by the chosen color, with that color as the accent. */
export function customPalette(accent: string): Record<string, string> {
  const { h } = hexToHsv(accent);
  const hsl = (s: number, l: number) => `hsl(${h.toFixed(0)} ${s}% ${l}%)`;
  return {
    "--void": hsl(28, 5),
    "--panel": hsl(24, 8),
    "--raised": hsl(22, 12),
    "--line": hsl(20, 18),
    "--phosphor": hsl(25, 89),
    "--dim": hsl(12, 55),
    "--faint": hsl(14, 34),
    "--signal": accent,
    "--on-signal": luminance(accent) > 0.35 ? "#0a0a0c" : "#ffffff",
    "--wire": hsl(22, 26),
    "--wire-pole": hsl(26, 7),
    "--wire-pole-edge": hsl(22, 14),
    "--wire-faint": hsl(24, 10),
    "--sky-top": hsl(30, 9),
    "--sky-bottom": hsl(28, 5),
  };
}

/** Every color of a theme, for anonymity mode to turn around. */
const COLOR_VARS = [
  ...Object.keys(customPalette("#000000")),
  "--scanline",
  "--hover-tint",
  "--bevel-light",
  "--bevel-dark",
  "--login-shade",
  "--navi-head-0",
  "--navi-head-1",
  "--xp-title",
  "--xp-title-edge",
  "--xp-title-ink",
  "--xp-title-soft",
  "--xp-pane",
  "--xp-pane-edge",
  "--xp-pane-soft",
  "--xp-link",
  "--xp-link-hover",
  "--xp-window",
  "--xp-button",
  "--xp-field",
];

function hslToHex(h: number, s: number, l: number): string {
  const v = l + s * Math.min(l, 1 - l);
  return hsvToHex({ h, s: v ? 2 * (1 - l / v) : 0, v });
}

/** The color of this hue and saturation with a given luminance. */
function withLuminance(h: number, s: number, wanted: number): string {
  let [low, high] = [0, 1];
  for (let i = 0; i < 12; i++) {
    const mid = (low + high) / 2;
    if (luminance(hslToHex(h, s, mid)) < wanted) low = mid;
    else high = mid;
  }
  return hslToHex(h, s, (low + high) / 2);
}

function saturation(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((c) => c / 255);
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  return max === min ? 0 : (max - min) / (1 - Math.abs(max + min - 1));
}

/**
 * Anonymity mode's colors for a theme: its accent becomes the opposite color on
 * the wheel (red for blues and cyans), and everything else follows, just as
 * light as it was, so text stays readable.
 */
export function contrastColors(colors: Record<string, string>): Record<string, string> {
  const signal = colors["--signal"];
  const accent = hexToHsv(signal);
  const blue = accent.h >= 160 && accent.h <= 250;
  const target = accent.s < 0.15 || blue ? 355 : (accent.h + 180) % 360;
  const turn = (hex: string) => {
    // Neighboring hues come closer together, so it reads as one color.
    const away = ((hexToHsv(hex).h - accent.h + 540) % 360) - 180;
    return withLuminance((target + away * 0.25 + 360) % 360, saturation(hex), luminance(hex));
  };
  const out: Record<string, string> = {};
  for (const [name, value] of Object.entries(colors)) {
    out[name] = value
      // Builds shorten colors: #05e, #316ac512.
      .replace(/#([0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})\b/gi, (_, digits: string) => {
        const full = digits.length < 6 ? [...digits].map((d) => d + d).join("") : digits;
        return turn(`#${full.slice(0, 6)}`) + full.slice(6);
      })
      .replace(/hsl\((\d+) (\d+)% (\d+)%\)/g, (_, h, s, l) => turn(hslToHex(Number(h), Number(s) / 100, Number(l) / 100)))
      .replace(/rgb\((\d+) (\d+) (\d+) \//g, (_, r, g, b) => {
        const [x, y, z] = hexToRgb(turn(rgbToHex(Number(r), Number(g), Number(b))));
        return `rgb(${x} ${y} ${z} /`;
      });
  }
  // The accent is vivid: as light as before would make a pale red.
  const vivid = luminance(hslToHex(target, 1, 0.62));
  out["--signal"] = withLuminance(target, Math.max(saturation(signal), 0.85), Math.min(luminance(signal), vivid));
  out["--on-signal"] = luminance(out["--signal"]) > 0.22 ? "#0a0a0c" : "#ffffff";
  return out;
}

export const ZOOM: Record<TextSize, number> = { small: 0.9, normal: 1, large: 1.15 };

// The current settings, for components that need them (not just CSS).
let current: Appearance = DEFAULT_APPEARANCE;
let anonymous = false;
const listeners = new Set<() => void>();

export function subscribeAppearance(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function currentAppearance(): Appearance {
  return current;
}

/** Puts the settings on the page: data attributes for CSS, and colors for Custom. */
export function applyAppearance(a: Appearance, root: HTMLElement = document.documentElement) {
  current = a;
  listeners.forEach((l) => l());
  root.dataset.theme = a.theme;
  root.dataset.style = a.style;
  root.dataset.corners = a.corners;
  root.dataset.text = a.text;
  root.dataset.density = a.density;
  root.dataset.bg = a.background;
  root.dataset.login = a.login;
  root.style.setProperty("--bg-opacity", String((100 - a.fade) / 100));
  for (const name of COLOR_VARS) root.style.removeProperty(name);
  if (a.theme === "custom") {
    for (const [name, value] of Object.entries(customPalette(a.custom))) root.style.setProperty(name, value);
  }
  root.toggleAttribute("data-anonymous", anonymous);
  if (anonymous) {
    const now = getComputedStyle(root);
    const colors: Record<string, string> = {};
    for (const name of COLOR_VARS) {
      const value = now.getPropertyValue(name).trim();
      if (value) colors[name] = value;
    }
    const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(colors["--signal"] ?? "");
    if (short) colors["--signal"] = `#${short.slice(1).map((d) => d + d).join("")}`;
    if (!/^#[0-9a-f]{6}$/i.test(colors["--signal"] ?? "")) return;
    for (const [name, value] of Object.entries(contrastColors(colors))) root.style.setProperty(name, value);
  }
}

/** Anonymity mode shows in contrasting colors, whatever the theme. */
export function showAnonymous(on: boolean) {
  if (on === anonymous) return;
  anonymous = on;
  applyAppearance(current);
}

/** Your picture, for behind the chat and the login screen. */
export function setBackgroundImage(url: string | null, root: HTMLElement = document.documentElement) {
  if (url) root.style.setProperty("--bg-image", `url("${url.replace(/"/g, "%22")}")`);
  else root.style.removeProperty("--bg-image");
  // Without one (the file is gone), the login screen falls back to WIRED's scene.
  root.toggleAttribute("data-picture", Boolean(url));
}

// --- avatars ----------------------------------------------------------------------------

/** A stable color for someone, picked from their ID. */
export function avatarHue(id: string): number {
  let hash = 0;
  for (let i = 0; i < id.length; i++) hash = (hash * 31 + id.charCodeAt(i)) >>> 0;
  return hash % 360;
}

export function initials(name: string): string {
  const letters = name.trim().match(/\p{L}|\p{N}/gu) ?? [];
  return (letters[0] ?? "?").toUpperCase();
}

/** Changes some settings, now and for next time. */
export function changeAppearance(
  bridge: { saveAppearance(json: string): Promise<void> },
  change: Partial<Appearance>,
): void {
  const next = { ...currentAppearance(), ...change };
  applyAppearance(next);
  bridge.saveAppearance(JSON.stringify(next)).catch(() => undefined);
}

/** Whether opening `url` needs a yes first. */
export function asksFor(url: string, look: Appearance): boolean {
  return look.askLinks && !look.trustedSites.includes(new URL(url).origin);
}
