import { useEffect, useRef, useState, type CSSProperties } from "react";
import type { Bridge } from "../bridge";
import {
  THEMES,
  ZOOM,
  applyAppearance,
  customPalette,
  parseAppearance,
  type Appearance,
  type ThemeId,
} from "../lib/appearance";
import { ColorWheel } from "./ColorWheel";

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
}: {
  label: string;
  value: T;
  options: [T, string][];
  onChange: (value: T) => void;
}) {
  return (
    <div className="choice">
      <span>{label}</span>
      <div className="segmented" role="radiogroup" aria-label={label}>
        {options.map(([id, text]) => (
          <button key={id} type="button" role="radio" aria-checked={value === id} onClick={() => onChange(id)}>
            {text}
          </button>
        ))}
      </div>
    </div>
  );
}

export function AppearancePanel({ bridge }: { bridge: Bridge }) {
  const [look, setLook] = useState<Appearance | null>(null);
  const saving = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    bridge
      .loadAppearance()
      .catch(() => null)
      .then((json) => setLook(parseAppearance(json)));
  }, [bridge]);

  function change(next: Partial<Appearance>) {
    if (!look) return;
    const updated = { ...look, ...next };
    setLook(updated);
    applyAppearance(updated);
    if (next.text) bridge.setZoom(ZOOM[next.text]).catch(() => undefined);
    // Dragging on the color wheel changes things many times a second; save once it settles.
    if (saving.current) clearTimeout(saving.current);
    saving.current = setTimeout(() => bridge.saveAppearance(JSON.stringify(updated)).catch(() => undefined), 300);
  }

  if (!look) return null;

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
        {look.theme === "custom" && <ColorWheel value={look.custom} onChange={(custom) => change({ custom })} />}
      </section>

      <section className="settings-section" aria-labelledby="look-layout">
        <h3 id="look-layout">Layout</h3>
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
