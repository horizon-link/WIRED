import { useEffect, useRef, type ReactNode } from "react";

export function Dialog({
  title,
  onClose,
  wide = false,
  className,
  onEscape,
  children,
}: {
  title: string;
  onClose: () => void;
  wide?: boolean;
  /** Extra class, for a dialog that needs its own size. */
  className?: string;
  /** Escape does this instead of closing, when given. */
  onEscape?: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  // Only a click that starts and ends on the backdrop closes: not a drag
  // that started inside and let go outside.
  const pressedBackdrop = useRef(false);

  useEffect(() => {
    const el = ref.current;
    if (el && !el.open) el.showModal();
    // Opening focuses the first button or box, unless the dialog marks another one.
    el?.querySelector<HTMLElement>("[data-focus]")?.focus();
    return () => el?.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className={["dialog", wide && "wide", className].filter(Boolean).join(" ")}
      onClose={() => {
        // React's dev mode closes and reopens on mount; only a real close counts.
        if (!ref.current?.open) onClose();
      }}
      onCancel={(e) => {
        if (onEscape) {
          e.preventDefault();
          onEscape();
        }
      }}
      onPointerDown={(e) => {
        pressedBackdrop.current = e.target === ref.current;
      }}
      onClick={(e) => {
        if (e.target === ref.current && pressedBackdrop.current) onClose(); // click on the backdrop
      }}
      aria-labelledby="dialog-title"
    >
      <div className="dialog-body">
        <h2 id="dialog-title">{title}</h2>
        {children}
      </div>
    </dialog>
  );
}
