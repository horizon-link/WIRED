/**
 * Original line drawing: three utility poles receding toward the horizon, wires
 * sagging between them, and one pulse of signal travelling down the line.
 * This is the single decorative moment in the app; everything else stays quiet.
 */

// Crossarm tips for each pole (x positions) at the arm's height.
const POLES = [
  { x: 190, top: 70, arm: 124, tips: [122, 160, 220, 258], scale: 1 },
  { x: 640, top: 196, arm: 222, tips: [606, 626, 654, 674], scale: 0.55 },
  { x: 968, top: 262, arm: 280, tips: [950, 961, 975, 986], scale: 0.32 },
];

function sag(x1: number, y1: number, x2: number, y2: number, depth: number): string {
  const cx = (x1 + x2) / 2;
  const cy = Math.max(y1, y2) + depth;
  return `M${x1} ${y1} Q${cx} ${cy} ${x2} ${y2}`;
}

const spans: string[] = [];
for (let i = 0; i < 4; i++) {
  // off-canvas left into the first pole
  spans.push(sag(-40, 40 + i * 6, POLES[0].tips[i], POLES[0].arm, 70));
  for (let p = 0; p < POLES.length - 1; p++) {
    const a = POLES[p];
    const b = POLES[p + 1];
    spans.push(sag(a.tips[i], a.arm, b.tips[i], b.arm, 90 - p * 40));
  }
  // past the last pole, toward the horizon
  const last = POLES[POLES.length - 1];
  spans.push(sag(last.tips[i], last.arm, 1240, 300 + i * 2, 14));
}

const SIGNAL = [
  sag(-40, 52, POLES[0].tips[2], POLES[0].arm, 70),
  sag(POLES[0].tips[2], POLES[0].arm, POLES[1].tips[2], POLES[1].arm, 90),
  sag(POLES[1].tips[2], POLES[1].arm, POLES[2].tips[2], POLES[2].arm, 50),
  sag(POLES[2].tips[2], POLES[2].arm, 1240, 304, 14),
].join(" ");

export function Wires() {
  return (
    <svg className="wires" viewBox="0 0 1200 600" preserveAspectRatio="xMinYMax slice" aria-hidden="true">
      <defs>
        <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" style={{ stopColor: "var(--sky-top)" }} />
          <stop offset="0.7" style={{ stopColor: "var(--sky-bottom)" }} />
        </linearGradient>
        <filter id="glow" x="-50%" y="-50%" width="200%" height="200%">
          <feGaussianBlur stdDeviation="3" result="b" />
          <feMerge>
            <feMergeNode in="b" />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
      </defs>
      <rect className="sky" width="1200" height="600" fill="url(#sky)" />
      <line x1="0" y1="318" x2="1200" y2="318" className="horizon" />

      {POLES.map((p) => (
        <g key={p.x} className="pole">
          <rect x={p.x - 5 * p.scale} y={p.top} width={10 * p.scale} height={600 - p.top} />
          <rect x={p.tips[0] - 4} y={p.arm - 3 * p.scale} width={p.tips[3] - p.tips[0] + 8} height={6 * p.scale} />
          <rect
            x={p.tips[0] + 10 * p.scale}
            y={p.arm + 34 * p.scale}
            width={p.tips[3] - p.tips[0] - 20 * p.scale}
            height={5 * p.scale}
          />
          {p.tips.map((t) => (
            <rect key={t} x={t - 2.5 * p.scale} y={p.arm - 12 * p.scale} width={5 * p.scale} height={10 * p.scale} />
          ))}
        </g>
      ))}

      {spans.map((d) => (
        <path key={d} d={d} className="wire" />
      ))}
      <path d={SIGNAL} className="signal" pathLength={1000} filter="url(#glow)" />
    </svg>
  );
}
