import { useEffect, useState } from "react";
import type { Bridge } from "../bridge";
import type { DeviceList, VoiceLevels, VoiceSettingsView } from "../types";
import { Slider } from "./Slider";

/** The meter and the threshold slider share this scale, in dBFS. */
const MIN_DB = -70;
const MAX_DB = 0;
const TICKS = [-70, -60, -50, -40, -30, -20, -10, 0];
const pct = (db: number) => Math.max(0, Math.min(100, ((db - MIN_DB) / (MAX_DB - MIN_DB)) * 100));
const dB = (db: number) => `${Math.round(db)} dB`.replace("-", "−");

/** Settings → Voice: devices, voice activation with a live meter, and processing. */
export function VoicePanel({ bridge, inCall }: { bridge: Bridge; inCall: boolean }) {
  const [settings, setSettings] = useState<VoiceSettingsView | null>(null);
  const [devices, setDevices] = useState<DeviceList | null>(null);
  const [levels, setLevels] = useState<VoiceLevels | null>(null);
  const [testing, setTesting] = useState(false);
  const [hear, setHear] = useState(false);

  useEffect(() => {
    bridge.voiceSettings().then(setSettings).catch(() => undefined);
    bridge.voiceDevices().then(setDevices).catch(() => undefined);
    const stop = bridge.onVoiceLevels(setLevels);
    return () => {
      stop.then((f) => f());
    };
  }, [bridge]);

  // Stop the check when leaving this tab or closing Settings.
  useEffect(() => {
    if (inCall || !testing) return;
    bridge.micTest(true, hear).catch(() => undefined);
    return () => {
      bridge.micTest(false, false).catch(() => undefined);
    };
  }, [bridge, testing, hear, inCall]);

  if (!settings) return null;

  function change(next: Partial<VoiceSettingsView>) {
    if (!settings) return;
    const merged = { ...settings, ...next };
    setSettings(merged);
    const { echo_available: _, ...plain } = merged;
    bridge.setVoiceSettings(plain).catch(() => undefined);
  }

  const cleanup = settings.cleanup;
  const live = (inCall || testing) && levels && levels.mic_db > -100 ? levels : null;
  const automatic = settings.sensitivity === null;
  const threshold = automatic ? live?.threshold_db : settings.sensitivity!;

  return (
    <div className="voice-panel">
      <section className="settings-section" aria-labelledby="voice-devices">
        <h3 id="voice-devices">Devices</h3>
        <label className="choice">
          <span>Microphone</span>
          <DeviceSelect
            value={settings.input}
            options={devices?.inputs ?? []}
            fallback={devices?.default_input ?? null}
            onChange={(input) => change({ input })}
          />
        </label>
        <label className="choice">
          <span>Speakers</span>
          <DeviceSelect
            value={settings.output}
            options={devices?.outputs ?? []}
            fallback={devices?.default_output ?? null}
            onChange={(output) => change({ output })}
          />
        </label>
      </section>

      <section className="settings-section" aria-labelledby="voice-activation">
        <h3 id="voice-activation">Voice activation</h3>
        <div className="segmented" role="radiogroup" aria-label="Threshold">
          <button
            type="button"
            role="radio"
            aria-checked={automatic}
            onClick={() => change({ sensitivity: null })}
          >
            Automatic
          </button>
          <button
            type="button"
            role="radio"
            aria-checked={!automatic}
            onClick={() => change({ sensitivity: Math.round(live?.threshold_db ?? -45) })}
          >
            Manual
          </button>
        </div>

        <div className="vad">
          <div
            className={`meter${live?.talking ? " talking" : ""}`}
            role="meter"
            aria-label="Microphone level"
            aria-valuemin={MIN_DB}
            aria-valuemax={MAX_DB}
            aria-valuenow={Math.round(live?.mic_db ?? MIN_DB)}
          >
            {automatic && live && <span className="meter-floor" style={{ width: `${pct(live.floor_db)}%` }} />}
            <span className="meter-fill" style={{ width: `${live ? pct(live.mic_db) : 0}%` }} />
            {threshold !== undefined && <span className="meter-mark" style={{ left: `${pct(threshold)}%` }} />}
          </div>
          {!automatic && (
            <Slider
              className="vad-slider"
              aria-label="Threshold"
              min={MIN_DB}
              max={MAX_DB}
              value={settings.sensitivity!}
              onChange={(e) => change({ sensitivity: Number(e.target.value) })}
            />
          )}
          <div className="meter-scale" aria-hidden="true">
            {TICKS.map((t) => (
              <span key={t} style={{ left: `${pct(t)}%` }}>
                {t === 0 ? "0 dB" : `−${-t}`}
              </span>
            ))}
          </div>
        </div>

        <dl className="vad-readout">
          <div>
            <dt>Level</dt>
            <dd>{live ? dB(live.mic_db) : "—"}</dd>
          </div>
          <div>
            <dt>Threshold</dt>
            <dd>{threshold !== undefined ? dB(threshold) : "—"}</dd>
          </div>
          {automatic && (
            <div>
              <dt>Background</dt>
              <dd>{live ? dB(live.floor_db) : "—"}</dd>
            </div>
          )}
          {settings.speech_check && (
            <div>
              <dt>Speech</dt>
              <dd>{live?.speech_db != null ? dB(live.speech_db) : "—"}</dd>
            </div>
          )}
          <div>
            <dt>Sending</dt>
            <dd className={live?.talking ? "on" : undefined}>{live ? (live.talking ? "yes" : "no") : "—"}</dd>
          </div>
        </dl>

        <label className="check">
          <input
            type="checkbox"
            checked={settings.speech_check}
            onChange={(e) => change({ speech_check: e.target.checked })}
          />
          <span>Only send when it sounds like a voice</span>
        </label>

        <p className="field-hint">
          {automatic ? "Threshold sits 12 dB above your background noise." : "Sends while your level is above the threshold."}
          {settings.speech_check && " Sounds that aren't speech are ignored."} Stops 300 ms after you go quiet.
        </p>

        {!inCall && (
          <div className="settings-actions">
            <button type="button" className={testing ? "primary" : "ghost"} onClick={() => setTesting(!testing)}>
              {testing ? "Stop check" : "Check microphone"}
            </button>
            <label className="check">
              <input type="checkbox" checked={hear} onChange={(e) => setHear(e.target.checked)} />
              <span>Hear yourself</span>
            </label>
          </div>
        )}
        {levels?.problem && (inCall || testing) && <p className="form-error">{levels.problem}</p>}
      </section>

      <section className="settings-section" aria-labelledby="voice-cleanup">
        <h3 id="voice-cleanup">Processing</h3>
        <label className="check">
          <input
            type="checkbox"
            checked={cleanup.echo && settings.echo_available}
            disabled={!settings.echo_available}
            onChange={(e) => change({ cleanup: { ...cleanup, echo: e.target.checked } })}
          />
          <span>
            Echo cancellation
            {!settings.echo_available && (
              <span className="field-hint block">Not in this build. Use headphones.</span>
            )}
          </span>
        </label>
        <div className="choice noise-choice">
          <span>Noise suppression</span>
          <div className="segmented" role="radiogroup" aria-label="Noise suppression">
            {(
              [
                ["Off", { noise: false, strong: false }],
                ["Standard", { noise: true, strong: false }],
                ["Strong", { noise: true, strong: true }],
              ] as const
            ).map(([label, value]) => (
              <button
                key={label}
                type="button"
                role="radio"
                aria-checked={cleanup.noise === value.noise && (!cleanup.noise || cleanup.strong === value.strong)}
                onClick={() => change({ cleanup: { ...cleanup, ...value } })}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        {cleanup.noise && (
          <p className="field-hint">
            {cleanup.strong
              ? "DeepFilterNet, a neural network. Also removes sudden and changing noise, even while you talk. About 2% CPU, adds 30 ms."
              : `${settings.echo_available ? "WebRTC" : "RNNoise"}. Removes steady noise like fans and hum. Under 1% CPU.`}
          </p>
        )}
        <label className="check">
          <input
            type="checkbox"
            checked={cleanup.auto_volume && settings.echo_available}
            disabled={!settings.echo_available}
            onChange={(e) => change({ cleanup: { ...cleanup, auto_volume: e.target.checked } })}
          />
          <span>Automatic gain</span>
        </label>
      </section>
    </div>
  );
}

function DeviceSelect({
  value,
  options,
  fallback,
  onChange,
}: {
  value: string | null;
  options: string[];
  fallback: string | null;
  onChange: (value: string | null) => void;
}) {
  // A saved device that's unplugged still shows, so it isn't silently replaced.
  const all = value && !options.includes(value) ? [value, ...options] : options;
  return (
    <select value={value ?? ""} onChange={(e) => onChange(e.target.value || null)}>
      <option value="">Default{fallback ? ` (${fallback})` : ""}</option>
      {all.map((name) => (
        <option key={name} value={name}>
          {name}
          {!options.includes(name) ? " (not connected)" : ""}
        </option>
      ))}
    </select>
  );
}
