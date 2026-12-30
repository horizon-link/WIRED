import { useEffect, useRef, useState, type PointerEvent, type WheelEvent } from "react";
import { createPortal } from "react-dom";
import { errorText } from "../bridge";
import { useBridge } from "../lib/context";
import type { FileView } from "../types";

const MIN = 0.1;
const MAX = 16;

/**
 * A picture over the whole window. Scroll to zoom toward the mouse, drag to
 * move around, double-click to switch between fitting the window and 100%.
 */
export function ImageViewer({ file, url, onClose }: { file: FileView; url: string; onClose: () => void }) {
  const bridge = useBridge();
  const stage = useRef<HTMLDivElement>(null);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [view, setView] = useState({ scale: 1, x: 0, y: 0 });
  const [fit, setFit] = useState(1);
  const drag = useRef<{ x: number; y: number; vx: number; vy: number; moved: boolean } | null>(null);
  const [note, setNote] = useState<string | null>(null);

  // Fill the window once the picture's size is known (small pictures are
  // enlarged too, up to 4×, so the viewer is always bigger than the preview).
  useEffect(() => {
    if (!natural || !stage.current) return;
    const box = stage.current.getBoundingClientRect();
    const f = Math.min(4, (box.width - 48) / natural.w, (box.height - 48) / natural.h);
    setFit(f);
    setView({ scale: f, x: 0, y: 0 });
  }, [natural]);

  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") onClose();
      if (e.key === "+" || e.key === "=") zoomBy(1.25);
      if (e.key === "-") zoomBy(0.8);
      if (e.key === "0") setView({ scale: fit, x: 0, y: 0 });
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  /** Zooms by `factor`, keeping the point under (cx, cy) in place. Offsets are from the centre. */
  function zoomBy(factor: number, cx = 0, cy = 0) {
    setView((v) => {
      const scale = Math.min(MAX, Math.max(MIN, v.scale * factor));
      const k = scale / v.scale;
      return { scale, x: cx - (cx - v.x) * k, y: cy - (cy - v.y) * k };
    });
  }

  function onWheel(e: WheelEvent<HTMLDivElement>) {
    const box = e.currentTarget.getBoundingClientRect();
    const cx = e.clientX - box.left - box.width / 2;
    const cy = e.clientY - box.top - box.height / 2;
    zoomBy(Math.exp(-e.deltaY * 0.0015), cx, cy);
  }

  function onPointerDown(e: PointerEvent<HTMLDivElement>) {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y, moved: false };
  }

  function onPointerMove(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) d.moved = true;
    setView((v) => ({ ...v, x: d.vx + dx, y: d.vy + dy }));
  }

  function onPointerUp(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    drag.current = null;
    // A plain click on the dark area (not the picture) closes the viewer.
    if (d && !d.moved && e.target === e.currentTarget) onClose();
  }

  const percent = Math.round(view.scale * 100);

  return createPortal(
    <div className="viewer" role="dialog" aria-label={file.name}>
      <div
        ref={stage}
        className="viewer-stage"
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onDoubleClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          const cx = e.clientX - box.left - box.width / 2;
          const cy = e.clientY - box.top - box.height / 2;
          if (Math.abs(view.scale - fit) < 0.01 && Math.abs(fit - 1) > 0.01) zoomBy(1 / view.scale, cx, cy);
          else setView({ scale: fit, x: 0, y: 0 });
        }}
      >
        <img
          src={url}
          alt={file.name}
          draggable={false}
          onLoad={(e) => setNatural({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          style={{
            width: natural ? natural.w : undefined,
            height: natural ? natural.h : undefined,
            transform: `translate(-50%, -50%) translate(${view.x}px, ${view.y}px) scale(${view.scale})`,
            visibility: natural ? "visible" : "hidden",
          }}
        />
      </div>

      <div className="viewer-bar">
        <span className="viewer-name" title={file.name}>
          {file.name}
        </span>
        <span className="viewer-zoom">
          <button type="button" className="ghost" onClick={() => zoomBy(0.8)} aria-label="Zoom out">
            −
          </button>
          <button
            type="button"
            className="ghost viewer-percent"
            onClick={() => setView({ scale: 1, x: 0, y: 0 })}
            title="Actual size"
          >
            {percent}%
          </button>
          <button type="button" className="ghost" onClick={() => zoomBy(1.25)} aria-label="Zoom in">
            +
          </button>
          <button type="button" className="ghost" onClick={() => setView({ scale: fit, x: 0, y: 0 })}>
            Fit
          </button>
        </span>
        <span className="viewer-actions">
          {note && <span className="viewer-note">{note}</span>}
          {!file.in_memory && (
            <button
              type="button"
              className="ghost"
              onClick={() => bridge.openFile(file.hash, file.name).catch((e) => setNote(errorText(e)))}
            >
              Open
            </button>
          )}
          <button
            type="button"
            className="ghost"
            onClick={() =>
              bridge
                .saveFile(file.hash, file.name)
                .then((saved) => saved && setNote("Saved"))
                .catch((e) => setNote(errorText(e)))
            }
          >
            Save
          </button>
          <button type="button" className="primary" onClick={onClose}>
            Close
          </button>
        </span>
      </div>
    </div>,
    document.body,
  );
}
