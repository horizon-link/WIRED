import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import type { Crop } from "../lib/avatar";
import { Slider } from "./Slider";

/** How far in you can zoom, past the size where the picture just fills the circle. */
const MAX_ZOOM = 10;

interface Stage {
  width: number;
  height: number;
  /** The circle's diameter. It sits in the middle of the stage. */
  circle: number;
}

/** As big as the window allows, so a whole wallpaper fits around the circle. */
function stageFor(): Stage {
  const width = Math.round(Math.max(300, Math.min(760, window.innerWidth - 112)));
  const height = Math.round(Math.max(260, Math.min(480, window.innerHeight - 270)));
  return { width, height, circle: Math.round(Math.min(height - 40, width - 40, 400)) };
}

interface Place {
  zoom: number;
  /** Where the picture's top left corner is, relative to the stage's. */
  x: number;
  y: number;
}

interface Size {
  width: number;
  height: number;
}

/** Pixels on screen per pixel of the picture. At zoom 1 the picture just covers the circle. */
function scaleOf(stage: Stage, size: Size, zoom: number): number {
  return (stage.circle / Math.min(size.width, size.height)) * zoom;
}

/** Keeps the circle covered by the picture. */
function clamp(place: Place, stage: Stage, size: Size): Place {
  const zoom = Math.min(MAX_ZOOM, Math.max(1, place.zoom));
  const scale = scaleOf(stage, size, zoom);
  const left = (stage.width - stage.circle) / 2;
  const top = (stage.height - stage.circle) / 2;
  return {
    zoom,
    x: Math.min(left, Math.max(left + stage.circle - size.width * scale, place.x)),
    y: Math.min(top, Math.max(top + stage.circle - size.height * scale, place.y)),
  };
}

/** Zooms to `zoom` keeping the point (fx, fy) of the stage where it is. */
function zoomAt(place: Place, zoom: number, fx: number, fy: number, stage: Stage, size: Size): Place {
  const next = Math.min(MAX_ZOOM, Math.max(1, zoom));
  const ratio = next / place.zoom;
  return clamp({ zoom: next, x: fx - (fx - place.x) * ratio, y: fy - (fy - place.y) * ratio }, stage, size);
}

/** The whole picture, centered on the circle. */
function centered(stage: Stage, size: Size): Place {
  const scale = scaleOf(stage, size, 1);
  return { zoom: 1, x: (stage.width - size.width * scale) / 2, y: (stage.height - size.height * scale) / 2 };
}

/**
 * Shows the whole picture with a circle in the middle. Drag to move it, scroll
 * or use the slider to zoom, then pick the part inside the circle.
 */
export function ImageCropper({
  file,
  onCancel,
  onPick,
}: {
  file: Blob;
  onCancel: () => void;
  onPick: (crop: Crop) => void;
}) {
  const [url, setUrl] = useState<string | null>(null);
  const [size, setSize] = useState<Size | null>(null);
  const [stage, setStage] = useState<Stage>(stageFor);
  const [place, setPlace] = useState<Place>({ zoom: 1, x: 0, y: 0 });
  const [failed, setFailed] = useState(false);
  const drag = useRef<{ id: number; x: number; y: number; from: Place } | null>(null);

  useEffect(() => {
    const u = URL.createObjectURL(file);
    setUrl(u);
    return () => URL.revokeObjectURL(u);
  }, [file]);

  // A resized window gets a resized stage; the picture keeps its spot on the circle.
  useEffect(() => {
    const resize = () => setStage(stageFor());
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  const shown = useRef<Stage>(stage);
  useEffect(() => {
    const old = shown.current;
    shown.current = stage;
    if (!size || old === stage) return;
    setPlace((p) => {
      // Same part under the circle as before.
      const ratio = stage.circle / old.circle;
      const ox = (old.width - old.circle) / 2;
      const oy = (old.height - old.circle) / 2;
      const nx = (stage.width - stage.circle) / 2;
      const ny = (stage.height - stage.circle) / 2;
      return clamp({ zoom: p.zoom, x: nx + (p.x - ox) * ratio, y: ny + (p.y - oy) * ratio }, stage, size);
    });
  }, [stage, size]);

  function loaded(img: HTMLImageElement) {
    const next = { width: img.naturalWidth, height: img.naturalHeight };
    setSize(next);
    setPlace(centered(stage, next));
  }

  function onPointerDown(e: PointerEvent<HTMLDivElement>) {
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { id: e.pointerId, x: e.clientX, y: e.clientY, from: place };
  }

  function onPointerMove(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.id !== e.pointerId || !size) return;
    setPlace(clamp({ ...d.from, x: d.from.x + e.clientX - d.x, y: d.from.y + e.clientY - d.y }, stage, size));
  }

  function onWheel(e: WheelEvent<HTMLDivElement>) {
    if (!size) return;
    const box = e.currentTarget.getBoundingClientRect();
    // Mice report a notch in lines or pixels, and some send big jumps: turn it
    // into pixels and cap it, so one notch is always a small step (about 12%).
    const pixels = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaMode === 2 ? e.deltaY * 400 : e.deltaY;
    const step = Math.max(-100, Math.min(100, pixels));
    const factor = Math.exp(-step / 900);
    setPlace((p) => zoomAt(p, p.zoom * factor, e.clientX - box.left, e.clientY - box.top, stage, size));
  }

  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (!size) return;
    const step = e.shiftKey ? 40 : 10;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [step, 0],
      ArrowRight: [-step, 0],
      ArrowUp: [0, step],
      ArrowDown: [0, -step],
    };
    const move = moves[e.key];
    const middle = [stage.width / 2, stage.height / 2] as const;
    if (move) {
      e.preventDefault();
      setPlace((p) => clamp({ ...p, x: p.x + move[0], y: p.y + move[1] }, stage, size));
    } else if (e.key === "+" || e.key === "=" || e.key === "-") {
      e.preventDefault();
      const factor = e.key === "-" ? 1 / 1.15 : 1.15;
      setPlace((p) => zoomAt(p, p.zoom * factor, ...middle, stage, size));
    }
  }

  function pick() {
    if (!size) return;
    const scale = scaleOf(stage, size, place.zoom);
    const left = (stage.width - stage.circle) / 2;
    const top = (stage.height - stage.circle) / 2;
    onPick({ x: (left - place.x) / scale, y: (top - place.y) / scale, side: stage.circle / scale });
  }

  const scale = size ? scaleOf(stage, size, place.zoom) : 1;
  return (
    <div className="cropper">
      <div
        className="crop-stage"
        style={{ width: stage.width, height: stage.height }}
        tabIndex={0}
        role="application"
        aria-label="Picture. Drag or use the arrow keys to move it, scroll or use + and - to zoom."
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
        onWheel={onWheel}
        onKeyDown={onKeyDown}
      >
        {url && !failed && (
          <img
            src={url}
            alt=""
            draggable={false}
            onLoad={(e) => loaded(e.currentTarget)}
            onError={() => setFailed(true)}
            style={
              size
                ? {
                    width: size.width * scale,
                    height: size.height * scale,
                    transform: `translate(${place.x}px, ${place.y}px)`,
                  }
                : { visibility: "hidden" }
            }
          />
        )}
        <div
          className="crop-mask"
          aria-hidden="true"
          style={{
            width: stage.circle,
            height: stage.circle,
            left: (stage.width - stage.circle) / 2,
            top: (stage.height - stage.circle) / 2,
          }}
        />
      </div>
      {failed && <p className="form-error">That file isn't a picture WIRED can read.</p>}
      <div className="crop-controls">
        <label className="crop-zoom">
          <span>Zoom</span>
          <Slider
            min={1}
            max={MAX_ZOOM}
            step={0.01}
            value={place.zoom}
            disabled={!size}
            onChange={(e) =>
              size &&
              setPlace((p) => zoomAt(p, Number(e.target.value), stage.width / 2, stage.height / 2, stage, size))
            }
          />
        </label>
        <div className="dialog-actions">
          <button type="button" className="ghost" onClick={onCancel}>
            Back
          </button>
          <button type="button" className="primary" onClick={pick} disabled={!size}>
            Use this part
          </button>
        </div>
      </div>
    </div>
  );
}
