import { useEffect, useRef, useState, type PointerEvent } from "react";
import { hexToHsv, hsvToHex, type Hsv } from "../lib/appearance";
import { Slider } from "./Slider";

const SIZE = 168;

/** Drag the dot around the wheel for the hue and strength, slide for brightness. */
export function ColorWheel({ value, onChange }: { value: string; onChange: (hex: string) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [hsv, setHsv] = useState<Hsv>(() => hexToHsv(value));
  const [text, setText] = useState(value);

  // Follow changes from outside (another theme picked, hex typed).
  useEffect(() => {
    if (hsvToHex(hsv) !== value) setHsv(hexToHsv(value));
    setText(value);
  }, [value]);

  // Draw the wheel once: hue around the circle, white in the middle.
  useEffect(() => {
    const ctx = canvas.current?.getContext("2d");
    if (!ctx) return;
    const scale = 2;
    const n = SIZE * scale;
    const image = ctx.createImageData(n, n);
    const r = n / 2;
    for (let y = 0; y < n; y++) {
      for (let x = 0; x < n; x++) {
        const dx = x - r;
        const dy = y - r;
        const dist = Math.hypot(dx, dy) / r;
        const i = (y * n + x) * 4;
        if (dist > 1) continue;
        const hue = ((Math.atan2(dy, dx) * 180) / Math.PI + 360) % 360;
        const hex = hsvToHex({ h: hue, s: dist, v: 1 });
        const c = parseInt(hex.slice(1), 16);
        image.data[i] = (c >> 16) & 255;
        image.data[i + 1] = (c >> 8) & 255;
        image.data[i + 2] = c & 255;
        image.data[i + 3] = 255;
      }
    }
    ctx.putImageData(image, 0, 0);
  }, []);

  function update(next: Hsv) {
    setHsv(next);
    onChange(hsvToHex(next));
  }

  function pick(event: PointerEvent<HTMLDivElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    const dx = event.clientX - box.left - box.width / 2;
    const dy = event.clientY - box.top - box.height / 2;
    const h = ((Math.atan2(dy, dx) * 180) / Math.PI + 360) % 360;
    const s = Math.min(1, Math.hypot(dx, dy) / (box.width / 2));
    update({ ...hsv, h, s });
  }

  const angle = (hsv.h * Math.PI) / 180;
  const knob = {
    left: `${50 + Math.cos(angle) * hsv.s * 50}%`,
    top: `${50 + Math.sin(angle) * hsv.s * 50}%`,
    background: value,
  };

  return (
    <div className="color-picker">
      <div
        className="wheel"
        role="slider"
        aria-label="Color"
        aria-valuetext={value}
        aria-valuenow={Math.round(hsv.h)}
        aria-valuemin={0}
        aria-valuemax={360}
        tabIndex={0}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          pick(e);
        }}
        onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && pick(e)}
        onKeyDown={(e) => {
          const step = e.shiftKey ? 10 : 2;
          if (e.key === "ArrowLeft" || e.key === "ArrowDown") update({ ...hsv, h: (hsv.h - step + 360) % 360 });
          else if (e.key === "ArrowRight" || e.key === "ArrowUp") update({ ...hsv, h: (hsv.h + step) % 360 });
          else return;
          e.preventDefault();
        }}
      >
        <canvas
          ref={canvas}
          width={SIZE * 2}
          height={SIZE * 2}
          style={{ filter: `brightness(${0.25 + hsv.v * 0.75})` }}
        />
        <span className="wheel-knob" style={knob} />
      </div>

      <div className="color-controls">
        <label>
          Brightness
          <Slider
            min={20}
            max={100}
            value={Math.round(hsv.v * 100)}
            onChange={(e) => update({ ...hsv, v: Number(e.target.value) / 100 })}
          />
        </label>
        <label>
          Color code
          <span>
            <span className="color-swatch" style={{ background: value }} />
            <input
              value={text}
              maxLength={7}
              spellCheck={false}
              style={{ width: "9ch" }}
              onChange={(e) => {
                const next = e.target.value.trim();
                setText(next);
                if (/^#[0-9a-f]{6}$/i.test(next)) onChange(next.toLowerCase());
              }}
            />
          </span>
        </label>
      </div>
    </div>
  );
}
