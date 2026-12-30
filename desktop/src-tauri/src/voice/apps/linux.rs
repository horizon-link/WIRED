//! Linux: PulseAudio's own way to record a single stream, which PipeWire also
//! understands.

use std::{
    ffi::CString,
    io::BufReader,
    os::unix::net::UnixStream,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use futures_util::FutureExt;
use pulseaudio::{
    Client, RecordStream,
    protocol::{
        self, AuthParams, ChannelMap, Command, Prop, Props, RecordStreamParams, SampleFormat,
        SampleSpec, SinkInputInfo,
        stream::{BufferAttr, StreamFlags},
    },
};

use super::{App, Samples, Source, Stream};

/// How long the sound server gets to answer.
const PATIENCE: Duration = Duration::from_secs(3);

pub struct System {
    client: Client,
    lister: Mutex<Lister>,
}

/// A second connection that only asks which apps play something, which the
/// library's own client can't.
struct Lister {
    socket: BufReader<UnixStream>,
    version: u16,
}

impl Lister {
    fn connect() -> anyhow::Result<Self> {
        let path = pulseaudio::socket_path_from_env()
            .ok_or_else(|| anyhow::anyhow!("No sound system found."))?;
        let socket = UnixStream::connect(path)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        socket.set_write_timeout(Some(PATIENCE))?;
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|path| std::fs::read(path).ok())
            .unwrap_or_default();
        let mut lister = Self {
            socket: BufReader::new(socket),
            version: protocol::MAX_VERSION,
        };
        let auth: protocol::AuthReply = lister.ask(Command::Auth(AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        }))?;
        lister.version = lister.version.min(auth.version);
        let mut props = Props::new();
        props.set(Prop::ApplicationName, CString::from(c"WIRED"));
        let _: protocol::SetClientNameReply = lister.ask(Command::SetClientName(props))?;
        Ok(lister)
    }

    fn ask<R: protocol::CommandReply>(&mut self, command: Command) -> anyhow::Result<R> {
        protocol::write_command_message(self.socket.get_mut(), 0, &command, self.version)?;
        let (_, reply) = protocol::read_reply_message::<R>(&mut self.socket, self.version)?;
        Ok(reply)
    }
}

pub struct Recording(#[allow(dead_code)] RecordStream);

/// Waits for the sound server, but not forever.
fn wait<T>(
    work: impl Future<Output = Result<T, pulseaudio::ClientError>> + Send,
) -> anyhow::Result<T> {
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(PATIENCE, work)
            .await
            .map_err(|_| anyhow::anyhow!("The sound system didn't answer."))?
            .map_err(Into::into)
    })
}

fn text(info: &SinkInputInfo, prop: Prop) -> Option<String> {
    let bytes = info.props.get(prop)?;
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Names that say which library plays the sound, not which app.
const VAGUE: [&str; 6] = [
    "chromium",
    "electron",
    "webrtc voiceengine",
    "audio stream",
    "playback",
    "sdl application",
];

/// What to call it: the name it gives itself, or its program's.
fn app(info: &SinkInputInfo) -> Option<App> {
    let given = text(info, Prop::ApplicationName);
    let program = text(info, Prop::ApplicationProcessBinary);
    let vague = |name: &String| {
        let name = name.to_lowercase();
        VAGUE.contains(&name.as_str()) || name.starts_with("alsa plug-in")
    };
    let is_browser = program.as_deref().is_some_and(|p| p.contains("chromium"));
    let name = match (&given, &program) {
        (Some(g), Some(p)) if vague(g) && !is_browser => p,
        (Some(g), _) => g,
        (None, Some(p)) => p,
        (None, None) => return None,
    };
    Some(App {
        name: name.clone(),
        id: program.or(given.clone())?,
    })
}

/// The process behind a stream. The library WIRED plays calls with doesn't say,
/// except in its name: "cpal-pulseaudio-1234".
fn process(info: &SinkInputInfo) -> Option<u32> {
    let said = text(info, Prop::ApplicationProcessId).and_then(|p| p.parse().ok());
    said.or_else(|| {
        let name = text(info, Prop::ApplicationName)?;
        name.strip_prefix("cpal-pulseaudio-")?.parse().ok()
    })
}

/// Whether a process is WIRED (this one or another that's open) or was started
/// by it: its window plays sound in a process of its own. Sharing that would
/// send everyone in the call their own voice back.
fn is_ours(mut pid: u32) -> bool {
    let me = std::process::id();
    for _ in 0..12 {
        let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
            return false;
        };
        let field = |name: &str| status.lines().find_map(|l| l.strip_prefix(name));
        if pid == me || field("Name:").is_some_and(|n| n.trim() == "wired-desktop") {
            return true;
        }
        match field("PPid:").and_then(|p| p.trim().parse().ok()) {
            Some(parent) if parent > 1 => pid = parent,
            _ => return false,
        }
    }
    false
}

impl System {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            client: Client::from_env(c"WIRED")
                .map_err(|e| anyhow::anyhow!("Couldn't reach the sound system: {e}"))?,
            lister: Mutex::new(Lister::connect()?),
        })
    }

    fn playing(&self) -> anyhow::Result<Vec<SinkInputInfo>> {
        let mut lister = self.lister.lock().unwrap_or_else(|e| e.into_inner());
        lister.ask(Command::GetSinkInputInfoList).or_else(|_| {
            // An answer that came too late would be taken for the next one.
            *lister = Lister::connect()?;
            lister.ask(Command::GetSinkInputInfoList)
        })
    }
}

impl Source for System {
    type Recording = Recording;

    fn streams(&self) -> anyhow::Result<Vec<Stream>> {
        let inputs = self.playing()?;
        Ok(inputs
            .iter()
            .filter(|i| {
                // PipeWire lists streams that aren't connected to an output yet.
                i.sink_index != u32::MAX && !process(i).is_some_and(is_ours)
            })
            .filter_map(|i| {
                Some(Stream {
                    key: i.index,
                    app: app(i)?,
                })
            })
            .collect())
    }

    fn record(&self, key: u32, into: Samples, give_up: &AtomicBool) -> anyhow::Result<Recording> {
        let playing = self.playing()?;
        let info = playing
            .iter()
            .find(|i| i.index == key)
            .ok_or_else(|| anyhow::anyhow!("It stopped playing."))?;
        let sink = wait(self.client.sink_info(info.sink_index))?;
        let params = RecordStreamParams {
            sample_spec: SampleSpec {
                format: SampleFormat::Float32Le,
                channels: 2,
                sample_rate: super::super::dsp::RATE,
            },
            channel_map: ChannelMap::stereo(),
            source_index: sink.monitor_source_index,
            direct_on_input_index: Some(key),
            buffer_attr: BufferAttr {
                // 10 ms at a time.
                fragment_size: 48_000 / 100 * 2 * 4,
                ..Default::default()
            },
            flags: StreamFlags {
                adjust_latency: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut rest: Vec<u8> = Vec::new();
        let stream = self
            .client
            .create_record_stream(params, move |data: &[u8]| {
                rest.extend_from_slice(data);
                let whole = rest.len() / 4 * 4;
                if let Ok(mut q) = into.lock() {
                    let samples = rest[..whole].as_chunks::<4>().0;
                    q.extend(samples.iter().map(|b| f32::from_le_bytes(*b)));
                    // Nobody took it for half a second: something is stuck.
                    let extra = q.len().saturating_sub(48_000) / 2 * 2;
                    q.drain(..extra);
                }
                rest.drain(..whole);
            });
        // The answer can take until the app plays again, so there's no limit.
        let mut stream = stream.boxed();
        tauri::async_runtime::block_on(async {
            loop {
                match tokio::time::timeout(Duration::from_millis(100), &mut stream).await {
                    Ok(started) => return Ok(Recording(started?)),
                    Err(_) if give_up.load(Ordering::Relaxed) => anyhow::bail!("It's gone."),
                    Err(_) => {}
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn apps_get_a_name_people_know() {
        let named = |name: &str, program: &str| {
            let mut info = SinkInputInfo::default();
            for (prop, value) in [
                (Prop::ApplicationName, name),
                (Prop::ApplicationProcessBinary, program),
            ] {
                if !value.is_empty() {
                    info.props.set(prop, CString::new(value).unwrap());
                }
            }
            app(&info).map(|a| (a.name, a.id))
        };
        let is = |name: &str, id: &str| Some((name.to_string(), id.to_string()));
        assert_eq!(named("Firefox", "firefox"), is("Firefox", "firefox"));
        assert_eq!(
            named("Chromium", "tidal-hifi"),
            is("tidal-hifi", "tidal-hifi")
        );
        assert_eq!(named("Chromium", "chromium"), is("Chromium", "chromium"));
        assert_eq!(named("ALSA plug-in [game]", "game"), is("game", "game"));
        assert_eq!(named("spotify", ""), is("spotify", "spotify"));
        assert_eq!(named("", ""), None);
    }

    #[test]
    fn our_own_sound_is_left_out() {
        // How the sound of a call shows up.
        let mut call = SinkInputInfo::default();
        let name = format!("cpal-pulseaudio-{}", std::process::id());
        call.props
            .set(Prop::ApplicationName, CString::new(name).unwrap());
        assert_eq!(process(&call), Some(std::process::id()));
        assert!(is_ours(std::process::id()));
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        assert!(is_ours(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!is_ours(1));
    }
}
