import { useState, type CSSProperties } from "react";
import { errorText, type Bridge } from "../bridge";
import { avatarHue } from "../lib/appearance";
import type { Channel, VoiceLevels, VoiceMember, VoiceState } from "../types";
import { HeadphonesIcon, LeaveIcon, MicIcon, SpeakerIcon } from "./VoiceIcons";
import { Wires } from "./Wires";
import { useOpenPerson } from "../lib/context";
import { MutedForMe } from "./PersonCard";
import { Face } from "./Avatar";

interface Props {
  bridge: Bridge;
  channel: Channel;
  voice: VoiceState;
  levels: VoiceLevels | null;
  channels: Channel[];
  volumes: Record<string, number>;
  mutedPeople: string[];
  onVolume: (member: string, volume: number) => void;
  onError: (text: string) => void;
}

/** The call screen: who's in the voice channel, who's talking, and the controls. */
export function VoiceRoom({ bridge, channel, voice, levels, channels, volumes, mutedPeople, onVolume, onError }: Props) {
  const here = voice.members.filter((m) => m.channel === channel.id);
  const joined = voice.channel === channel.id;
  const elsewhere = voice.channel && !joined ? channels.find((c) => c.id === voice.channel) : null;
  const [busy, setBusy] = useState(false);

  async function join() {
    setBusy(true);
    try {
      await bridge.voiceJoin(channel.id);
    } catch (err) {
      onError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="voice-room" aria-label={`Voice channel ${channel.name}`}>
      <div className="voice-scene" aria-hidden="true">
        <div className="voice-picture" />
        <Wires />
      </div>
      <header className="room-head voice-head">
        <h1>
          <SpeakerIcon />
          {channel.name}
        </h1>
        <span className="voice-count">
          {here.length === 0 ? "Nobody here yet" : here.length === 1 ? "1 person" : `${here.length} people`}
        </span>
      </header>

      {joined && levels?.problem && (
        <div className="banner" role="status">
          {levels.problem} Check Settings, Voice.
        </div>
      )}

      <ul className="voice-tiles">
        {here.map((m) => (
          <Tile
            key={m.id}
            member={m}
            talking={m.me ? !!levels?.talking : !!levels?.speaking.includes(m.id)}
            volume={volumes[m.id] ?? 1}
            mutedForMe={mutedPeople.includes(m.id)}
            canAdjust={joined && !m.me && !mutedPeople.includes(m.id)}
            onVolume={(v) => onVolume(m.id, v)}
          />
        ))}
      </ul>

      <footer className="voice-controls">
        {joined ? (
          <VoiceButtons bridge={bridge} voice={voice} large />
        ) : (
          <button type="button" className="primary voice-join" onClick={join} disabled={busy}>
            {elsewhere ? `Switch from ${elsewhere.name}` : "Join voice"}
          </button>
        )}
      </footer>
    </section>
  );
}

function Tile({
  member,
  talking,
  volume,
  mutedForMe,
  canAdjust,
  onVolume,
}: {
  member: VoiceMember;
  talking: boolean;
  volume: number;
  mutedForMe: boolean;
  canAdjust: boolean;
  onVolume: (v: number) => void;
}) {
  const state = member.deafened ? "deafened" : member.muted ? "muted" : null;
  const openPerson = useOpenPerson();
  return (
    <li className={`voice-tile${talking && !member.muted && !mutedForMe ? " talking" : ""}`}>
      <button
        type="button"
        className="voice-avatar"
        style={{ "--hue": avatarHue(member.id) } as CSSProperties}
        onClick={(e) => openPerson(member.id, e.currentTarget)}
        aria-label={member.name}
      >
        <Face id={member.id} name={member.name} />
      </button>
      {mutedForMe && <MutedForMe size={14} />}
      <span className="voice-name">
        {member.name}
        {member.me && <span className="muted"> (you)</span>}
      </span>
      {state && (
        <span className={`voice-state ${state}`} title={state === "deafened" ? "Deafened" : "Muted"}>
          {state === "deafened" ? <HeadphonesIcon off size={14} /> : <MicIcon off size={14} />}
        </span>
      )}
      {canAdjust && (
        <label className="voice-volume">
          <span className="sr-only">Volume for {member.name}</span>
          <input
            type="range"
            min={0}
            max={200}
            step={5}
            value={Math.round(volume * 100)}
            onChange={(e) => onVolume(Number(e.target.value) / 100)}
          />
          <span className="voice-volume-value">{Math.round(volume * 100)}%</span>
        </label>
      )}
    </li>
  );
}

/** Mute, deafen and leave. Used on the call screen and in the connected bar. */
export function VoiceButtons({ bridge, voice, large }: { bridge: Bridge; voice: VoiceState; large?: boolean }) {
  const set = (muted: boolean, deafened: boolean) => bridge.voiceSet(muted, deafened).catch(() => undefined);
  const size = large ? 18 : 15;
  return (
    <div className={`voice-buttons${large ? " large" : ""}`}>
      <button
        type="button"
        className={`voice-button${voice.muted ? " off" : ""}`}
        aria-pressed={voice.muted}
        onClick={() => set(!voice.muted, false)}
        title={voice.muted ? "Unmute" : "Mute"}
      >
        <MicIcon off={voice.muted} size={size} />
        {large && <span>{voice.muted ? "Unmute" : "Mute"}</span>}
      </button>
      <button
        type="button"
        className={`voice-button${voice.deafened ? " off" : ""}`}
        aria-pressed={voice.deafened}
        onClick={() => (voice.deafened ? set(false, false) : set(true, true))}
        title={voice.deafened ? "Undeafen" : "Deafen"}
      >
        <HeadphonesIcon off={voice.deafened} size={size} />
        {large && <span>{voice.deafened ? "Undeafen" : "Deafen"}</span>}
      </button>
      <button
        type="button"
        className="voice-button leave"
        onClick={() => bridge.voiceLeave().catch(() => undefined)}
        title="Leave voice"
      >
        <LeaveIcon size={size} />
        {large && <span>Leave</span>}
      </button>
    </div>
  );
}
