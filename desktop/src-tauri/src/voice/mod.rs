//! Voice channels: settings, the commands the UI calls, and the engine that
//! runs while you're in a channel.

pub mod devices;
pub mod dsp;
pub mod engine;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use wired_core::{Node, VoiceState};

use crate::{AppState, Res};
use dsp::{Cleanup, HAS_ECHO_CANCELLATION};
use engine::{Engine, Live, Mode};

const SETTINGS_FILE: &str = "voice.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VoiceSettings {
    /// Microphone by name; none means the system default.
    pub input: Option<String>,
    pub output: Option<String>,
    pub cleanup: Cleanup,
    /// Only send when it sounds like a voice.
    pub speech_check: bool,
    /// How loud you must be to count as talking, in dB. None means automatic.
    pub sensitivity: Option<f32>,
    /// Per-person volume, 0.0–2.0, by member id.
    pub volumes: HashMap<String, f32>,
    /// People muted for you only, by member id.
    pub muted_people: HashSet<String>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            cleanup: Cleanup::default(),
            speech_check: true,
            sensitivity: None,
            volumes: HashMap::new(),
            muted_people: HashSet::new(),
        }
    }
}

#[derive(Serialize)]
pub struct VoiceSettingsView {
    #[serde(flatten)]
    settings: VoiceSettings,
    /// False in builds without WebRTC (echo cancellation can't be turned on).
    echo_available: bool,
}

pub struct Voice {
    path: PathBuf,
    settings: Mutex<VoiceSettings>,
    engine: Mutex<Option<(Engine, bool)>>,
}

impl Voice {
    pub fn new(dir: &std::path::Path) -> Self {
        let path = dir.join(SETTINGS_FILE);
        let settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            settings: Mutex::new(settings),
            engine: Mutex::new(None),
        }
    }

    fn settings(&self) -> VoiceSettings {
        self.settings.lock().unwrap().clone()
    }

    fn live(&self, node: Option<&Node>) -> Live {
        let s = self.settings();
        let state = node.map(|n| n.voice_state()).unwrap_or_default();
        Live {
            cleanup: s.cleanup,
            speech_check: s.speech_check,
            sensitivity: s.sensitivity,
            volumes: s.volumes,
            muted_people: s.muted_people,
            muted: state.muted,
            deafened: state.deafened,
        }
    }

    fn start(&self, app: &AppHandle, mode: Mode) {
        let in_call = matches!(mode, Mode::Call(_));
        let live = self.live(match &mode {
            Mode::Call(n) => Some(n),
            Mode::Test { .. } => None,
        });
        let s = self.settings();
        let app = app.clone();
        // Stop the old one first so the devices are free.
        self.stop();
        let engine = Engine::start(mode, s.input, s.output, live, move |levels| {
            let _ = app.emit("wired-voice-levels", levels);
        });
        *self.engine.lock().unwrap() = Some((engine, in_call));
    }

    pub fn stop(&self) {
        let old = self.engine.lock().unwrap().take();
        drop(old);
    }

    fn in_call(&self) -> bool {
        matches!(&*self.engine.lock().unwrap(), Some((_, true)))
    }

    fn update(&self, change: impl FnOnce(&mut Live)) {
        if let Some((engine, _)) = &*self.engine.lock().unwrap() {
            engine.update(change);
        }
    }

    fn save(&self) {
        let json =
            serde_json::to_string_pretty(&*self.settings.lock().unwrap()).unwrap_or_default();
        let _ = std::fs::write(&self.path, json);
    }
}

// --- commands ---------------------------------------------------------------------

#[tauri::command]
pub async fn voice_join(
    app: AppHandle,
    state: State<'_, AppState>,
    channel: String,
) -> Res<VoiceState> {
    let node = crate::node(&state).await;
    node.voice_join(&channel).map_err(|e| e.to_string())?;
    state.voice.start(&app, Mode::Call(node.clone()));
    Ok(node.voice_state())
}

#[tauri::command]
pub async fn voice_leave(state: State<'_, AppState>) -> Res<VoiceState> {
    let node = crate::node(&state).await;
    node.voice_leave();
    state.voice.stop();
    Ok(node.voice_state())
}

#[tauri::command]
pub async fn voice_set(state: State<'_, AppState>, muted: bool, deafened: bool) -> Res<VoiceState> {
    let node = crate::node(&state).await;
    node.voice_set(muted, deafened);
    let now = node.voice_state();
    state.voice.update(|l| {
        l.muted = now.muted;
        l.deafened = now.deafened;
    });
    Ok(now)
}

#[tauri::command]
pub async fn voice_state(state: State<'_, AppState>) -> Res<VoiceState> {
    Ok(crate::node(&state).await.voice_state())
}

#[tauri::command]
pub async fn voice_devices() -> Res<devices::DeviceList> {
    tauri::async_runtime::spawn_blocking(devices::list)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn voice_settings(state: State<'_, AppState>) -> Res<VoiceSettingsView> {
    Ok(VoiceSettingsView {
        settings: state.voice.settings(),
        echo_available: HAS_ECHO_CANCELLATION,
    })
}

#[tauri::command]
pub async fn set_voice_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: VoiceSettings,
) -> Res<()> {
    let voice = &state.voice;
    let old = voice.settings();
    let mut settings = settings;
    if !HAS_ECHO_CANCELLATION {
        settings.cleanup.echo = false;
    }
    if let Some(v) = settings.sensitivity {
        settings.sensitivity = Some(v.clamp(-80.0, 0.0));
    }
    *voice.settings.lock().unwrap() = settings.clone();
    voice.save();
    let devices_changed = old.input != settings.input || old.output != settings.output;
    if devices_changed && voice.in_call() {
        let node = crate::node(&state).await;
        voice.start(&app, Mode::Call(node));
    } else {
        voice.update(|l| {
            l.cleanup = settings.cleanup;
            l.speech_check = settings.speech_check;
            l.sensitivity = settings.sensitivity;
            l.volumes = settings.volumes.clone();
            l.muted_people = settings.muted_people.clone();
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_volume(state: State<'_, AppState>, member: String, volume: f32) -> Res<()> {
    let voice = &state.voice;
    let volume = volume.clamp(0.0, 2.0);
    let volumes = {
        let mut s = voice.settings.lock().unwrap();
        if (volume - 1.0).abs() < 0.01 {
            s.volumes.remove(&member);
        } else {
            s.volumes.insert(member, volume);
        }
        s.volumes.clone()
    };
    voice.save();
    voice.update(|l| l.volumes = volumes);
    Ok(())
}

/// Stops (or starts again) hearing someone, on this computer only.
#[tauri::command]
pub async fn voice_mute_person(state: State<'_, AppState>, member: String, muted: bool) -> Res<()> {
    let voice = &state.voice;
    let muted_people = {
        let mut s = voice.settings.lock().unwrap();
        if muted {
            s.muted_people.insert(member);
        } else {
            s.muted_people.remove(&member);
        }
        s.muted_people.clone()
    };
    voice.save();
    voice.update(|l| l.muted_people = muted_people);
    Ok(())
}

/// Settings → Voice: start or stop the mic test. Does nothing during a call
/// (the call already shows your level).
#[tauri::command]
pub async fn mic_test(app: AppHandle, state: State<'_, AppState>, on: bool, hear: bool) -> Res<()> {
    let voice = &state.voice;
    if voice.in_call() {
        return Ok(());
    }
    if on {
        voice.start(&app, Mode::Test { hear });
    } else {
        voice.stop();
    }
    Ok(())
}
