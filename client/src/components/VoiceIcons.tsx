/** Small line icons for voice. Drawn on a 16×16 grid, colored by `currentColor`. */

import type { ReactNode } from "react";

interface IconProps {
  size?: number;
}

function Svg({ size = 16, children }: IconProps & { children: ReactNode }) {
  return (
    <svg
      className="voice-icon"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export function SpeakerIcon({ off, ...props }: IconProps & { off?: boolean }) {
  return (
    <Svg {...props}>
      <path d="M2.5 6h2.5l3.5-3v10L5 10H2.5z" />
      <path d="M11 5.5a3.5 3.5 0 0 1 0 5" />
      <path d="M12.8 3.6a6 6 0 0 1 0 8.8" />
      {off && <path d="M2 2l12 12" />}
    </Svg>
  );
}

export function MicIcon({ off, ...props }: IconProps & { off?: boolean }) {
  return (
    <Svg {...props}>
      <rect x="5.75" y="1.75" width="4.5" height="8" rx="2.25" />
      <path d="M3.5 7.5a4.5 4.5 0 0 0 9 0" />
      <path d="M8 12v2.25" />
      {off && <path d="M2 2l12 12" />}
    </Svg>
  );
}

export function HeadphonesIcon({ off, ...props }: IconProps & { off?: boolean }) {
  return (
    <Svg {...props}>
      <path d="M2.5 11V8.5a5.5 5.5 0 0 1 11 0V11" />
      <rect x="2" y="9.5" width="3" height="4.5" rx="1" />
      <rect x="11" y="9.5" width="3" height="4.5" rx="1" />
      {off && <path d="M2 2l12 12" />}
    </Svg>
  );
}

export function MusicIcon({ off, ...props }: IconProps & { off?: boolean }) {
  return (
    <Svg {...props}>
      <path d="M6 12V3.5l7-1.5v8.5" />
      <circle cx="4.25" cy="12" r="1.75" />
      <circle cx="11.25" cy="10.5" r="1.75" />
      {off && <path d="M2 2l12 12" />}
    </Svg>
  );
}

export function LeaveIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <path d="M2 9.2c3.6-3 8.4-3 12 0l-1.6 2-2.4-1V8.6a8 8 0 0 0-4 0v1.6l-2.4 1z" />
    </Svg>
  );
}
