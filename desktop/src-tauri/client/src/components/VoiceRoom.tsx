import { Fragment, useEffect, useState, type CSSProperties } from "react";
import { errorText, type Bridge } from "../bridge";
import { avatarHue } from "../lib/appearance";
import { SHARED_VOLUME, sharedId, type Channel, type ScreenStatus, type VoiceLevels, type VoiceMember, type VoiceState } from "../types";
import { ShareSoundDialog } from "./ShareSoundDialog";
import { HeadphonesIcon, LeaveIcon, MicIcon, MusicIcon, ScreenIcon, SpeakerIcon } from "./VoiceIcons";
import { ShareScreenDialog } from "./ShareScreenDialog";
import { Wires } from "./Wires";
import { useOpenPerson } from "../lib/context";
import { MutedForMe } from "./PersonCard";
import { Face } from "./Avatar";
import { Slider } from "./Slider";

interface Props {
  bridge: Bridge;
  channel: Channel;
  voice: VoiceState;
  levels: VoiceLevels | null;
  channels: Channel[];
  volumes: Record<string, number>;
  mutedPeople: string[];
  onVolume: (member: string, volume: number) => void;
  onMute: (member: string, muted: boolean) => void;
  /** Whose screen you're watching. */
  watching: string | null;
  onWatch: (member: string) => void;
  /** The space for that screen. */
  onStage: (stage: HTMLElement | null) => void;
  onError: (text: string) => void;
}

/** The call screen: who's in the voice channel, who's talking, and the controls. */
export function VoiceRoom(props: Props) {
  const { bridge, channel, voice, levels, channels, volumes, mutedPeople, watching } = props;
  const { onVolume, onMute, onWatch, onStage, onError } = props;
  const here = voice.members.filter((m) => m.channel === channel.id);
  const joined = voice.channel === channel.id;
  const elsewhere = voice.channel && !joined ? channels.find((c) => c.id === voice.channel) : null;
  const [busy, setBusy] = useState(false);
  const [picking, setPicking] = useState<"sound" | "screen" | null>(null);
  const mine = here.find((m) => m.me);
  const sharing = mine?.sharing;
  const screens = joined ? here.filter((m) => !m.me && m.screen && m.id !== watching) : [];
  const stopScreen = () => bridge.screenStop().catch((e) => onError(errorText(e)));
  const stopSharing = () => bridge.voiceShare(null).catch((e) => onError(errorText(e)));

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

      {joined && mine?.screen && <OwnScreen bridge={bridge} onStop={stopScreen} />}
      {screens.map((m) => (
        <div key={m.id} className="screen-bar">
          <ScreenIcon size={15} />
          <span>{m.name} is sharing their screen</span>
          <button type="button" className="primary" onClick={() => onWatch(m.id)}>
            Watch
          </button>
        </div>
      ))}

      {watching && joined && <div className="screen-stage" ref={onStage} />}

      <ul className={`voice-tiles${watching && joined ? " strip" : ""}`}>
        {here.map((m) => (
          <Fragment key={m.id}>
            <Tile
              member={m}
              talking={m.me ? !!levels?.talking : !!levels?.speaking.includes(m.id)}
              volume={volumes[m.id] ?? 1}
              mutedForMe={mutedPeople.includes(m.id)}
              canAdjust={joined && !m.me && !mutedPeople.includes(m.id)}
              onVolume={(v) => onVolume(m.id, v)}
            />
            {m.sharing && (
              <SoundTile
                member={m}
                app={m.sharing}
                playing={joined && !m.me && !!levels?.speaking.includes(sharedId(m.id))}
                volume={volumes[sharedId(m.id)] ?? SHARED_VOLUME}
                muted={mutedPeople.includes(sharedId(m.id))}
                canAdjust={joined && !m.me}
                onVolume={(v) => onVolume(sharedId(m.id), v)}
                onMute={(muted) => onMute(sharedId(m.id), muted)}
                onStop={stopSharing}
              />
            )}
          </Fragment>
        ))}
      </ul>

      <footer className="voice-controls">
        {joined ? (
          <div className="voice-buttons large">
            <VoiceButtons bridge={bridge} voice={voice} large />
            <button
              type="button"
              className={`voice-button share${sharing ? " on" : ""}`}
              aria-pressed={!!sharing}
              onClick={() => (sharing ? stopSharing() : setPicking("sound"))}
            >
              <MusicIcon size={18} />
              <span>{sharing ? "Stop sound" : "Share sound"}</span>
            </button>
            <button
              type="button"
              className={`voice-button share${mine?.screen ? " on" : ""}`}
              aria-pressed={!!mine?.screen}
              onClick={() => (mine?.screen ? stopScreen() : setPicking("screen"))}
            >
              <ScreenIcon size={18} />
              <span>{mine?.screen ? "Stop screen" : "Share screen"}</span>
            </button>
          </div>
        ) : (
          <button type="button" className="primary voice-join" onClick={join} disabled={busy}>
            {elsewhere ? `Switch from ${elsewhere.name}` : "Join voice"}
          </button>
        )}
      </footer>
      {picking === "sound" && joined && <ShareSoundDialog bridge={bridge} onClose={() => setPicking(null)} />}
      {picking === "screen" && joined && <ShareScreenDialog bridge={bridge} onClose={() => setPicking(null)} />}
    </section>
  );
}

/** Says that your screen is shared, and how it goes. */
function OwnScreen({ bridge, onStop }: { bridge: Bridge; onStop: () => void }) {
  const [status, setStatus] = useState<ScreenStatus | null>(null);
  useEffect(() => {
    let open = true;
    const look = () =>
      bridge
        .screenStatus()
        .then((s) => open && setStatus(s))
        .catch(() => undefined);
    look();
    const timer = setInterval(look, 1000);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [bridge]);
  const viewers = status?.viewers ?? 0;
  return (
    <div className="screen-bar own">
      <ScreenIcon size={15} />
      <span>
        You're sharing your screen
        <span className="screen-facts">
          {viewers === 0 ? "Nobody is watching yet" : `${viewers} watching`}
          {viewers > 0 && status?.by && `, ${status.width}×${status.height}, ${status.fps} FPS, ${status.by}`}
        </span>
      </span>
      <button type="button" className="ghost" onClick={onStop}>
        Stop
      </button>
    </div>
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
      {canAdjust && <Volume label={member.name} volume={volume} onVolume={onVolume} />}
    </li>
  );
}

/** An app someone shares: in the call like a person, with its own volume. */
function SoundTile({
  member,
  app,
  playing,
  volume,
  muted,
  canAdjust,
  onVolume,
  onMute,
  onStop,
}: {
  member: VoiceMember;
  app: string;
  playing: boolean;
  volume: number;
  muted: boolean;
  canAdjust: boolean;
  onVolume: (v: number) => void;
  onMute: (muted: boolean) => void;
  onStop: () => void;
}) {
  return (
    <li className={`voice-tile sound${playing && !muted ? " talking" : ""}`}>
      <span className="voice-avatar" style={{ "--hue": avatarHue(member.id) } as CSSProperties} aria-hidden="true">
        <MusicIcon size={28} />
      </span>
      <span className="voice-name" title={app}>
        {app}
      </span>
      <span className="sound-from">{member.me ? "Shared by you" : `Shared by ${member.name}`}</span>
      {member.me && (
        <button type="button" className="ghost sound-stop" onClick={onStop}>
          Stop
        </button>
      )}
      {canAdjust && (
        <>
          <button
            type="button"
            className={`voice-state sound-mute${muted ? " muted" : ""}`}
            aria-pressed={muted}
            onClick={() => onMute(!muted)}
            title={muted ? "Unmute" : "Mute for me"}
            aria-label={`${muted ? "Unmute" : "Mute"} ${app}`}
          >
            <SpeakerIcon off={muted} size={15} />
          </button>
          <Volume label={app} volume={volume} disabled={muted} onVolume={onVolume} />
        </>
      )}
    </li>
  );
}

function Volume({
  label,
  volume,
  disabled,
  onVolume,
}: {
  label: string;
  volume: number;
  disabled?: boolean;
  onVolume: (v: number) => void;
}) {
  return (
    <label className="voice-volume">
      <span className="sr-only">Volume for {label}</span>
      <Slider
        min={0}
        max={200}
        step={5}
        disabled={disabled}
        value={Math.round(volume * 100)}
        onChange={(e) => onVolume(Number(e.target.value) / 100)}
      />
      <span className="voice-volume-value">{Math.round(volume * 100)}%</span>
    </label>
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
