import type { ComponentProps, CSSProperties } from "react";

/** A slider that looks the same on every system, filled up to its knob. */
export function Slider({ style, ...props }: Omit<ComponentProps<"input">, "type">) {
  const min = Number(props.min ?? 0);
  const max = Number(props.max ?? 100);
  const at = max > min ? (Number(props.value) - min) / (max - min) : 0;
  const filled = Math.max(0, Math.min(1, at || 0));
  return <input {...props} type="range" style={{ "--at": filled, ...style } as CSSProperties} />;
}
