import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type WheelEvent } from "react";
import type { Crop } from "../lib/avatar";

/** The frame you line the picture up in, in pixels. */
const FRAME = 260;
/** How far in you can zoom, past the size where the picture just fills the frame. */
const MAX_ZOOM = 8;

interface Place {
  zoom: number;
  /** Where the picture's top left corner is, relative to the frame's. */
  x: number;
  y: number;
}

/** Keeps the picture covering the whole frame. */
function clamp(place: Place, width: number, height: number): Place {
  const zoom = Math.min(MAX_ZOOM, Math.max(1, place.zoom));
  const scale = (FRAME / Math.min(width, height)) * zoom;
  const w = width * scale;
  const h = height * scale;
  return {
    zoom,
    x: Math.min(0, Math.max(FRAME - w, place.x)),
    y: Math.min(0, Math.max(FRAME - h, place.y)),
  };
}

/** Zooms to `zoom` keeping the point (fx, fy) of the frame where it is. */
function zoomAt(place: Place, zoom: number, fx: number, fy: number, width: number, height: number): Place {
  const next = Math.min(MAX_ZOOM, Math.max(1, zoom));
  const ratio = next / place.zoom;
  return clamp({ zoom: next, x: fx - (fx - place.x) * ratio, y: fy - (fy - place.y) * ratio }, width, height);
}

/**
 * Shows a picture behind a round frame. Drag to move it, scroll or use the
 * slider to zoom, then pick the part inside the frame.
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
  const [size, setSize] = useState<{ width: number; height: number } | null>(null);
  const [place, setPlace] = useState<Place>({ zoom: 1, x: 0, y: 0 });
  const [failed, setFailed] = useState(false);
  const drag = useRef<{ id: number; x: number; y: number; from: Place } | null>(null);

  useEffect(() => {
    const u = URL.createObjectURL(file);
    setUrl(u);
    return () => URL.revokeObjectURL(u);
  }, [file]);

  function loaded(img: HTMLImageElement) {
    const width = img.naturalWidth;
    const height = img.naturalHeight;
    setSize({ width, height });
    // Start centered.
    const scale = FRAME / Math.min(width, height);
    setPlace({ zoom: 1, x: (FRAME - width * scale) / 2, y: (FRAME - height * scale) / 2 });
  }

  function onPointerDown(e: PointerEvent<HTMLDivElement>) {
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { id: e.pointerId, x: e.clientX, y: e.clientY, from: place };
  }

  function onPointerMove(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.id !== e.pointerId || !size) return;
    setPlace(clamp({ ...d.from, x: d.from.x + e.clientX - d.x, y: d.from.y + e.clientY - d.y }, size.width, size.height));
  }

  function onWheel(e: WheelEvent<HTMLDivElement>) {
    if (!size) return;
    const box = e.currentTarget.getBoundingClientRect();
    const factor = Math.exp(-e.deltaY / 400);
    setPlace((p) => zoomAt(p, p.zoom * factor, e.clientX - box.left, e.clientY - box.top, size.width, size.height));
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
    if (move) {
      e.preventDefault();
      setPlace((p) => clamp({ ...p, x: p.x + move[0], y: p.y + move[1] }, size.width, size.height));
    } else if (e.key === "+" || e.key === "=" || e.key === "-") {
      e.preventDefault();
      const factor = e.key === "-" ? 1 / 1.15 : 1.15;
      setPlace((p) => zoomAt(p, p.zoom * factor, FRAME / 2, FRAME / 2, size.width, size.height));
    }
  }

  function pick() {
    if (!size) return;
    const scale = (FRAME / Math.min(size.width, size.height)) * place.zoom;
    onPick({ x: -place.x / scale, y: -place.y / scale, side: FRAME / scale });
  }

  const scale = size ? (FRAME / Math.min(size.width, size.height)) * place.zoom : 1;
  return (
    <div className="cropper">
      <div
        className="crop-frame"
        style={{ width: FRAME, height: FRAME }}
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
                ? { width: size.width * scale, height: size.height * scale, transform: `translate(${place.x}px, ${place.y}px)` }
                : { visibility: "hidden" }
            }
          />
        )}
        <div className="crop-mask" aria-hidden="true" />
      </div>
      {failed && <p className="form-error">That file isn't a picture WIRED can read.</p>}
      <label className="crop-zoom">
        <span>Zoom</span>
        <input
          type="range"
          min={1}
          max={MAX_ZOOM}
          step={0.01}
          value={place.zoom}
          disabled={!size}
          onChange={(e) =>
            size && setPlace((p) => zoomAt(p, Number(e.target.value), FRAME / 2, FRAME / 2, size.width, size.height))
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
  );
}
