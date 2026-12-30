import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { avatarHue } from "../lib/appearance";
import type { Member } from "../types";
import { MicIcon } from "./VoiceIcons";
import { Face } from "./Avatar";
import { Slider } from "./Slider";

interface Props {
  member: Member;
  anchor: HTMLElement;
  volume: number;
  mutedForMe: boolean;
  /** You own the group, so you can make others admins. */
  canGrant: boolean;
  onVolume: (volume: number) => void;
  onMute: (muted: boolean) => void;
  onAdmin: (admin: boolean) => void;
  /** Missing when you can't remove them. */
  onRemove?: () => void;
  onClose: () => void;
}

const dateFormat = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });

/** A person's card: who they are, and what you can change for yourself. */
export function PersonCard({ member, anchor, volume, mutedForMe, canGrant, onVolume, onMute, onAdmin, onRemove, onClose }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  // Next to what was clicked, kept inside the window.
  useLayoutEffect(() => {
    const card = ref.current;
    if (!card) return;
    const a = anchor.getBoundingClientRect();
    const { width, height } = card.getBoundingClientRect();
    const gap = 8;
    let left = a.right + gap;
    if (left + width > window.innerWidth - gap) left = a.left - width - gap;
    left = Math.max(gap, Math.min(left, window.innerWidth - width - gap));
    const top = Math.max(gap, Math.min(a.top, window.innerHeight - height - gap));
    setPos({ left, top });
  }, [anchor]);

  useEffect(() => {
    const away = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node) && !anchor.contains(e.target as Node)) onClose();
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", key);
    };
  }, [anchor, onClose]);

  const role = member.creator ? "Owner" : member.admin ? "Admin" : "Member";
  const online = member.me || member.online;

  return (
    <div
      ref={ref}
      className="person-card"
      role="dialog"
      aria-label={member.name}
      style={pos ? { left: pos.left, top: pos.top } : { visibility: "hidden" }}
    >
      <header className="person-head">
        <span className="person-avatar" style={{ "--hue": avatarHue(member.id) } as CSSProperties}>
          <Face id={member.id} name={member.name} />
        </span>
        <div className="person-who">
          <span className="person-name">{member.name}</span>
          <span className="person-role">
            {role}
            {member.me && " (you)"}
          </span>
        </div>
      </header>

      <dl className="person-facts">
        <div>
          <dt>Status</dt>
          <dd className={online ? "on" : undefined}>{online ? "Online" : "Offline"}</dd>
        </div>
        {member.joined && (
          <div>
            <dt>Joined</dt>
            <dd>{dateFormat.format(new Date(member.joined))}</dd>
          </div>
        )}
      </dl>

      {!member.me && (
        <div className="person-controls">
          <label className="check">
            <input type="checkbox" checked={mutedForMe} onChange={(e) => onMute(e.target.checked)} />
            <span>Mute for me</span>
          </label>
          <label className="person-volume">
            <span>Volume</span>
            <Slider
              min={0}
              max={200}
              step={5}
              value={Math.round(volume * 100)}
              disabled={mutedForMe}
              onChange={(e) => onVolume(Number(e.target.value) / 100)}
            />
            <span className="person-volume-value">{Math.round(volume * 100)}%</span>
          </label>
          {canGrant && (
            <button type="button" className="ghost" onClick={() => onAdmin(!member.admin)}>
              {member.admin ? "Remove admin" : "Make admin"}
            </button>
          )}
          {onRemove && (
            <button type="button" className="ghost danger-text" onClick={onRemove}>
              Remove from group
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Small marker for someone you muted. */
export function MutedForMe({ size = 12 }: { size?: number }) {
  return (
    <span className="voice-state muted-for-me" title="Muted for you">
      <MicIcon off size={size} />
    </span>
  );
}
