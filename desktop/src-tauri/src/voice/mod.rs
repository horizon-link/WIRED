//! Voice channels: settings, the commands the UI calls, and the engine that
//! runs while you're in a channel.

pub mod apps;
pub mod devices;
pub mod dsp;
pub mod engine;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use wired_core::{Node, VoiceState};

use crate::{AppState, Res};
use apps::{App, OnItsOwn, Sharing, What};
use dsp::{Cleanup, HAS_ECHO_CANCELLATION};
use engine::{Engine, Live, Mode, usual_volume};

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
    /// The app whose sound you share in the call.
    sharing: Mutex<Option<Sharing>>,
    on_its_own: OnItsOwn,
    /// The sound of that app and of your shared screen, on the way to the echo
    /// cancellation.
    shared_sound: [devices::Queue; 2],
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
            sharing: Mutex::new(None),
            on_its_own: Default::default(),
            shared_sound: Default::default(),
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
        self.stop_engine();
        let sharing = self.shared_sound.clone();
        let engine = Engine::start(mode, s.input, s.output, live, sharing, move |levels| {
            let _ = app.emit("wired-voice-levels", levels);
        });
        *self.engine.lock().unwrap() = Some((engine, in_call));
    }

    fn stop_engine(&self) {
        let old = self.engine.lock().unwrap().take();
        drop(old);
    }

    /// Ends the call here: your mic, everyone's sound, and what you share.
    pub fn stop(&self) {
        self.stop_sharing();
        self.stop_engine();
    }

    fn stop_sharing(&self) {
        let old = self.sharing.lock().unwrap().take();
        drop(old);
        *self.on_its_own.lock().unwrap() = None;
        self.shared_sound[0].lock().unwrap().clear();
    }

    pub fn start_sound(&self, node: Node, what: What) -> anyhow::Result<Sharing> {
        let heard = match &what {
            What::App(app) => {
                *self.on_its_own.lock().unwrap() = Some(app.id.clone());
                &self.shared_sound[0]
            }
            What::Screen { .. } => &self.shared_sound[1],
        };
        Sharing::start(node, what, self.on_its_own.clone(), heard.clone())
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
pub async fn voice_leave(app: AppHandle) -> Res<VoiceState> {
    let node = crate::node(&app.state::<AppState>()).await;
    node.voice_leave();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state.screen.stop();
        state.voice.stop();
    })
    .await;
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

/// The apps that are playing something, to pick one to share.
#[tauri::command]
pub async fn voice_apps() -> Res<Vec<App>> {
    tauri::async_runtime::spawn_blocking(apps::list)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Shares an app's sound with everyone in the call, or stops with none.
#[tauri::command]
pub async fn voice_share(app: AppHandle, app_to_share: Option<App>) -> Res<VoiceState> {
    let state = app.state::<AppState>();
    let node = crate::node(&state).await;
    let Some(wanted) = app_to_share else {
        node.voice_share(None).map_err(|e| e.to_string())?;
        tauri::async_runtime::spawn_blocking({
            let app = app.clone();
            move || app.state::<AppState>().voice.stop_sharing()
        })
        .await
        .map_err(|e| e.to_string())?;
        return Ok(node.voice_state());
    };
    node.voice_share(Some(&wanted.name))
        .map_err(|e| e.to_string())?;
    let started = tauri::async_runtime::spawn_blocking({
        let (app, node) = (app.clone(), node.clone());
        move || {
            let voice = &app.state::<AppState>().voice;
            voice.stop_sharing();
            let sharing = voice.start_sound(node, What::App(wanted))?;
            *voice.sharing.lock().unwrap() = Some(sharing);
            anyhow::Ok(())
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Err(e) = started {
        let _ = node.voice_share(None);
        return Err(e.to_string());
    }
    Ok(node.voice_state())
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
        if (volume - usual_volume(&member)).abs() < 0.01 {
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
