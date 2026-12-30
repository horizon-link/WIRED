import { useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { Bridge } from "../bridge";
import {
  THEMES,
  ZOOM,
  applyAppearance,
  currentAppearance,
  customPalette,
  setBackgroundImage,
  type Appearance,
  type ThemeId,
} from "../lib/appearance";
import { ColorWheel } from "./ColorWheel";
import { Slider } from "./Slider";

/** Colors for the little previews on each theme button. */
const SAMPLES: Record<Exclude<ThemeId, "custom">, [panel: string, void_: string, signal: string]> = {
  wired: ["#0c1218", "#070a0e", "#7fe7ec"],
  xp: ["#6f8ce0", "#ffffff", "#316ac5"],
  amber: ["#120c02", "#0b0700", "#ffd166"],
  light: ["#ffffff", "#eef2f3", "#0d7a83"],
  navi: ["#2a2434", "#1d1925", "#c6a6ff"],
};

function sample(theme: ThemeId, custom: string): CSSProperties {
  const [panel, void_, signal] =
    theme === "custom" ? [customPalette(custom)["--panel"], customPalette(custom)["--void"], custom] : SAMPLES[theme];
  return { "--sample-panel": panel, "--sample-void": void_, "--sample-signal": signal } as CSSProperties;
}

function Choice<T extends string>({
  label,
  value,
  options,
  onChange,
  children,
}: {
  label: string;
  value: T;
  options: [T, string][];
  onChange: (value: T) => void;
  /** Goes next to the options. */
  children?: ReactNode;
}) {
  return (
    <div className="choice">
      <span>{label}</span>
      <div className="fade-row">
        <div className="segmented" role="radiogroup" aria-label={label}>
          {options.map(([id, text]) => (
            <button key={id} type="button" role="radio" aria-checked={value === id} onClick={() => onChange(id)}>
              {text}
            </button>
          ))}
        </div>
        {children}
      </div>
    </div>
  );
}

export function AppearancePanel({ bridge }: { bridge: Bridge }) {
  // Applied when WIRED started, so this is what's on screen now.
  const [look, setLook] = useState<Appearance>(currentAppearance);
  const saving = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [picture, setPicture] = useState<string | null>(null);
  const [wheel, setWheel] = useState(false);

  /** Lets the person pick a picture; shows it right away. */
  async function choose(): Promise<string | null> {
    const url = await bridge.pickBackground().catch(() => null);
    if (url) {
      // Same file name every time, so make the window fetch it again.
      const fresh = url.startsWith("data:") ? url : `${url}${url.includes("?") ? "&" : "?"}v=${Date.now()}`;
      setPicture(fresh);
      setBackgroundImage(fresh);
      return fresh;
    }
    return null;
  }

  /** Makes sure there's a picture to show, asking for one if needed. */
  async function havePicture(): Promise<boolean> {
    const url = picture ?? (await bridge.backgroundUrl().catch(() => null)) ?? (await choose());
    if (url) setBackgroundImage(url);
    return Boolean(url);
  }

  const another = (
    <button type="button" className="ghost" onClick={choose}>
      Another picture
    </button>
  );

  function change(next: Partial<Appearance>) {
    const updated = { ...currentAppearance(), ...next };
    setLook(updated);
    applyAppearance(updated);
    if (next.text) bridge.setZoom(ZOOM[next.text]).catch(() => undefined);
    // Dragging on the color wheel changes things many times a second; save once it settles.
    if (saving.current) clearTimeout(saving.current);
    saving.current = setTimeout(() => bridge.saveAppearance(JSON.stringify(updated)).catch(() => undefined), 300);
  }

  return (
    <>
      <section className="settings-section" aria-labelledby="look-theme">
        <h3 id="look-theme">Theme</h3>
        <div className="theme-grid" role="radiogroup" aria-labelledby="look-theme">
          {THEMES.map((theme) => (
            <button
              key={theme.id}
              type="button"
              role="radio"
              aria-checked={look.theme === theme.id}
              className="theme-tile"
              onClick={() => change({ theme: theme.id })}
            >
              <span className="theme-sample" style={sample(theme.id, look.custom)}>
                <span />
                <span />
              </span>
              {theme.label}
            </button>
          ))}
        </div>
        {look.theme === "custom" && (
          <>
            <div className="choice">
              <span>Color</span>
              <button type="button" className="ghost color-button" aria-expanded={wheel} onClick={() => setWheel(!wheel)}>
                <span className="color-swatch" style={{ background: look.custom }} />
                {wheel ? "Done" : "Change"}
              </button>
            </div>
            {wheel && <ColorWheel value={look.custom} onChange={(custom) => change({ custom })} />}
          </>
        )}
      </section>

      <section className="settings-section look-rows" aria-label="Layout">
        <Choice
          label="Background"
          value={look.background}
          options={[
            ["off", "Off"],
            ["theme", "From theme"],
            ["custom", "My picture"],
          ]}
          onChange={async (background) => {
            if (background !== "custom" || (await havePicture())) change({ background });
          }}
        />
        {look.background !== "off" && (
          <div className="choice">
            <span id="look-fade">Fade</span>
            <span className="fade-row">
              <Slider
                min={0}
                max={95}
                value={look.fade}
                aria-labelledby="look-fade"
                onChange={(e) => change({ fade: Number(e.target.value) })}
              />
              {look.background === "custom" && another}
            </span>
          </div>
        )}
        <Choice
          label="Login screen"
          value={look.login}
          options={[
            ["wired", "WIRED"],
            ["picture", "My picture"],
          ]}
          onChange={async (login) => {
            if (login !== "picture" || (await havePicture())) change({ login });
          }}
        >
          {look.login === "picture" && look.background !== "custom" && another}
        </Choice>
        <Choice
          label="Messages"
          value={look.style}
          options={[
            ["columns", "Columns"],
            ["irc", "IRC"],
            ["grouped", "Grouped"],
          ]}
          onChange={(style) => change({ style })}
        />
        <Choice
          label="Corners"
          value={look.corners}
          options={[
            ["square", "Square"],
            ["rounded", "Rounded"],
          ]}
          onChange={(corners) => change({ corners })}
        />
        <Choice
          label="Text size"
          value={look.text}
          options={[
            ["small", "Small"],
            ["normal", "Normal"],
            ["large", "Large"],
          ]}
          onChange={(text) => change({ text })}
        />
        <Choice
          label="Spacing"
          value={look.density}
          options={[
            ["compact", "Compact"],
            ["comfortable", "Comfortable"],
          ]}
          onChange={(density) => change({ density })}
        />
      </section>
    </>
  );
}
