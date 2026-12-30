//! Sharing your screen in a call, and watching someone else's.
//!
//! Capturing and compressing (H.264) happen here, on a thread of their own. The
//! graphics card does the compressing when it can. If there's none, or it fails,
//! even in the middle of a share, the processor takes over. The window decodes
//! what arrives by itself (`ScreenView.tsx`).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use moq_net::{Timestamp, bandwidth::Rate};
use moq_video::{
    Frame, FrameRate, Size, Surface, capture, decode,
    encode::{Backend, Config, Encoder},
};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, State,
    ipc::{Channel, InvokeResponseBody},
};
use wired_core::{Node, VoiceState, node::ScreenInfo};

use crate::{
    AppState, Res,
    voice::apps::{Sharing, What},
};

/// What to share, as picked in the window.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Picked {
    /// Linux: the system asks which screen.
    AnyScreen,
    /// Linux: the system asks which window.
    AnyWindow,
    Screen(String),
    Window(String),
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PickedSound {
    None,
    /// Every app but WIRED itself, so nobody hears their own voice back.
    All,
    /// One app, by its id.
    App(String),
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Quality {
    /// Lines, like 1080.
    height: u32,
    fps: u32,
}

impl Quality {
    fn sane(self) -> Self {
        Self {
            height: self.height.clamp(360, 2160),
            fps: self.fps.clamp(5, 60),
        }
    }

    /// Bits per second at best. A bad connection gets less.
    fn most(self) -> u64 {
        let pixels = u64::from(self.height) * u64::from(self.height) * 16 / 9;
        // 6 Mbit/s for 1080p at 30, 9 at 60.
        let at_30 = pixels * 3;
        if self.fps > 30 { at_30 * 3 / 2 } else { at_30 }
    }
}

/// The size to send: the screen's shape, no larger than asked. Even, as H.264
/// needs.
fn fit(source: Size, height: u32) -> (u32, u32) {
    let (w, h) = (f64::from(source.width), f64::from(source.height));
    // An upright or very wide screen gets the same number of pixels.
    let most = f64::from(height) * f64::from(height) * 16.0 / 9.0;
    let scale = (most / (w * h)).sqrt().min(1.0);
    let even = |x: f64| ((x * scale / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// Who compresses. Each one that fails leaves it to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Gpu,
    /// The graphics card, but with pictures copied from memory: on a laptop with
    /// two cards, the one that encodes can't always read the other's.
    GpuCopied,
    Cpu,
}

impl By {
    fn next(self) -> Option<Self> {
        match self {
            By::Gpu => Some(By::GpuCopied),
            By::GpuCopied => Some(By::Cpu),
            By::Cpu => None,
        }
    }
}

/// How the share is going, for the person sharing.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub viewers: usize,
    /// "GPU" or "CPU", once someone watches.
    pub by: Option<&'static str>,
    pub width: u32,
    pub height: u32,
    /// At most. The processor stops at 30.
    pub fps: u32,
}

struct Compressor {
    quality: Quality,
    by: By,
    encoder: Option<(Encoder, Size)>,
    /// Pictures in, and packets out, since it was opened.
    given: u32,
    got: u32,
    rate: u64,
    checked: Instant,
    /// Stands in for a graphics card that breaks at this picture.
    #[cfg(test)]
    breaks_at: Option<u32>,
}

/// A graphics card that takes this many pictures and returns nothing is broken.
const NOTHING_BACK: u32 = 45;
const LEAST_RATE: u64 = 700_000;

impl Compressor {
    fn new(quality: Quality) -> Self {
        Self {
            quality,
            by: By::Gpu,
            encoder: None,
            given: 0,
            got: 0,
            rate: quality.most(),
            checked: Instant::now(),
            #[cfg(test)]
            breaks_at: None,
        }
    }

    fn open(&mut self, frame: &Frame) -> anyhow::Result<()> {
        let source = frame.size();
        let (width, height) = fit(source, self.quality.height);
        // The processor manages 1080p, but not twice as often.
        let fps = match self.by {
            By::Cpu => self.quality.fps.min(30),
            _ => self.quality.fps,
        };
        let mut config = Config::new(width, height, FrameRate::new(fps, 1)?);
        config.backend = match self.by {
            By::Cpu => Backend::Software,
            _ => Backend::Hardware,
        };
        #[cfg(test)]
        if self.breaks_at.is_some() {
            config.backend = Backend::Software;
        }
        config.bitrate = Some(Rate::from_bps(self.rate));
        config.resize = Some(Default::default());
        config.color = frame.surface.color();
        let encoder = Encoder::new(&config)?;
        eprintln!(
            "screen: {}x{} at {fps} fps, compressed by {}",
            width,
            height,
            encoder.name()
        );
        self.encoder = Some((encoder, source));
        self.given = 0;
        self.got = 0;
        Ok(())
    }

    /// Frees the graphics card while nobody watches.
    fn rest(&mut self) {
        self.encoder = None;
    }

    fn fps(&self) -> u32 {
        match self.by {
            By::Cpu => self.quality.fps.min(30),
            _ => self.quality.fps,
        }
    }

    fn try_encode(
        &mut self,
        frame: &Frame,
        key: bool,
        each: &mut impl FnMut(bool, bytes::Bytes),
    ) -> anyhow::Result<()> {
        let size = frame.size();
        if self.encoder.as_ref().is_none_or(|(_, s)| *s != size) {
            self.open(frame)?;
        }
        let Some((encoder, _)) = &mut self.encoder else {
            anyhow::bail!("no encoder");
        };
        #[cfg(test)]
        if self.by != By::Cpu && self.breaks_at == Some(self.given) {
            anyhow::bail!("broken on purpose");
        }
        if key {
            // Without this it still makes one every two seconds.
            let _ = encoder.cut();
        }
        if self.by == By::GpuCopied {
            let copy = Surface::I420(frame.surface.to_i420()?.into_owned());
            encoder.encode(&Frame::new(frame.timestamp, copy))?;
        } else {
            encoder.encode(frame)?;
        }
        self.given += 1;
        while let Some(packet) = encoder.receive()? {
            self.got += 1;
            each(packet.keyframe, packet.payload);
        }
        if self.got == 0 && self.given >= NOTHING_BACK {
            anyhow::bail!("nothing came back");
        }
        Ok(())
    }

    /// Compresses a picture. When that fails, the next one in line does it.
    fn encode(
        &mut self,
        frame: &Frame,
        key: bool,
        each: &mut impl FnMut(bool, bytes::Bytes),
    ) -> anyhow::Result<()> {
        loop {
            let Err(e) = self.try_encode(frame, key, each) else {
                return Ok(());
            };
            eprintln!("screen: {:?} failed: {e:#}", self.by);
            self.encoder = None;
            match self.by.next() {
                Some(next) => self.by = next,
                None => return Err(e),
            }
        }
    }

    /// Less data when it arrives late, more again when it's fine.
    fn adapt(&mut self, behind: Duration) {
        if self.checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.checked = Instant::now();
        let rate = next_rate(self.rate, self.quality.most(), behind);
        if rate != self.rate {
            self.rate = rate;
            if let Some((encoder, _)) = &mut self.encoder {
                let _ = encoder.set_bitrate(Rate::from_bps(rate));
            }
        }
    }
}

fn next_rate(rate: u64, most: u64, behind: Duration) -> u64 {
    match behind.as_millis() {
        ..=700 => rate + rate / 12,
        701..=1000 => rate,
        _ => rate * 7 / 10,
    }
    .clamp(LEAST_RATE.min(most), most)
}

/// A share that's running. Dropping it ends it.
pub struct Share {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    status: Arc<Mutex<Status>>,
    _sound: Option<Sharing>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn source(picked: &Picked) -> capture::Source {
    match picked {
        #[cfg(target_os = "linux")]
        Picked::AnyScreen | Picked::AnyWindow => {
            use capture::portal::{Kind, Selection};
            capture::Source::Portal(Selection::new(match picked {
                Picked::AnyWindow => Kind::Window,
                _ => Kind::Screen,
            }))
        }
        #[cfg(not(target_os = "linux"))]
        Picked::AnyScreen | Picked::AnyWindow => capture::Source::Display(Default::default()),
        Picked::Screen(id) => capture::Source::Display(capture::DisplaySelection::new(id.as_str())),
        Picked::Window(id) => capture::Source::Window(id.clone()),
    }
}

/// What the person sharing reads when it doesn't start.
fn explain(e: &moq_video::Error) -> String {
    match e {
        moq_video::Error::PermissionDenied(_) => String::new(),
        moq_video::Error::SourceUnavailable(_) => "That window is closed or minimized.".into(),
        moq_video::Error::Unsupported(_) if cfg!(windows) => {
            "Sharing your screen needs Windows 10 version 2004 or later.".into()
        }
        e => format!("Couldn't share the screen: {e}"),
    }
}

/// Opens what was picked. X11 desktops may have no dialog of the system's; there
/// the whole screen can be captured without one.
async fn open(
    config: &mut capture::Config,
    picked: &Picked,
) -> Result<capture::Stream, moq_video::Error> {
    let opened = capture::open(config).await;
    let refused = matches!(opened, Err(moq_video::Error::PermissionDenied(_)));
    let x11 = cfg!(target_os = "linux")
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var_os("DISPLAY").is_some();
    if opened.is_ok() || refused || !x11 || !matches!(picked, Picked::AnyScreen) {
        return opened;
    }
    config.source = capture::Source::Display(Default::default());
    capture::open(config).await
}

/// Captures and compresses until told to stop, or the window closes.
async fn run(
    node: &Node,
    picked: Picked,
    quality: Quality,
    stop: &AtomicBool,
    status: &Mutex<Status>,
    ready: tokio::sync::oneshot::Sender<Result<(), String>>,
) -> anyhow::Result<()> {
    let mut config = capture::Config::default();
    config.source = source(&picked);
    config.framerate = FrameRate::new(quality.fps, 1).ok();
    let opened = tokio::select! {
        opened = open(&mut config, &picked) => opened,
        // They left the call while the system was asking what to share.
        _ = async { while !stop.load(Ordering::Relaxed) { tokio::time::sleep(Duration::from_millis(100)).await } } => {
            let _ = ready.send(Err(String::new()));
            return Ok(());
        }
    };
    let mut stream = match opened {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(explain(&e)));
            return Ok(());
        }
    };
    let _ = ready.send(Ok(()));

    let began = Instant::now();
    let mut compressor = Compressor::new(quality);
    let mut last: Option<Frame> = None;
    let mut sent_at: Option<Instant> = None;
    // Nothing moves: the last picture is sent again a few times, because
    // decoders like to hold on to the newest one.
    let mut repeats = 0;
    let mut reopened = 0;
    while !stop.load(Ordering::Relaxed) {
        let fresh = match tokio::time::timeout(Duration::from_millis(60), stream.read()).await {
            Ok(Ok(Some(frame))) => {
                last = Some(frame);
                reopened = 0;
                true
            }
            // It changed size or format: open it again, without asking again.
            Ok(Ok(None)) => {
                reopened += 1;
                if reopened > 5 {
                    anyhow::bail!("it kept closing");
                }
                drop(stream);
                tokio::time::sleep(Duration::from_millis(100)).await;
                stream = capture::open(&config).await?;
                continue;
            }
            Ok(Err(e)) => return Err(e.into()),
            Err(_) => false,
        };
        let watching = node.screen_watching();
        if node.voice_state().channel.is_none() {
            return Ok(());
        }
        if watching.viewers == 0 {
            compressor.rest();
        } else if let Some(frame) = &mut last {
            // A 180 Hz monitor delivers more than we send.
            let gap = Duration::from_secs(1) / compressor.fps();
            let early = sent_at.is_some_and(|t| t.elapsed() + Duration::from_millis(3) < gap);
            repeats = if fresh { 0 } else { repeats + 1 };
            if watching.needs_key || (!early && (fresh || repeats <= 4)) {
                sent_at = Some(Instant::now());
                let at = began.elapsed().as_micros() as u64;
                frame.timestamp = Timestamp::from_micros(at)?;
                compressor.encode(frame, watching.needs_key, &mut |key, data| {
                    node.send_screen(key, at, data);
                })?;
                compressor.adapt(watching.behind);
            }
        }
        let now = Status {
            viewers: watching.viewers,
            by: compressor.encoder.as_ref().map(|_| match compressor.by {
                By::Cpu => "CPU",
                _ => "GPU",
            }),
            width: compressor.encoder.as_ref().map_or(0, |e| e.0.size().width),
            height: compressor.encoder.as_ref().map_or(0, |e| e.0.size().height),
            fps: compressor.fps(),
        };
        let mut status = status.lock().unwrap();
        if *status != now {
            *status = now;
        }
    }
    Ok(())
}

/// Media Foundation wants this set up on the thread that uses it.
#[cfg(windows)]
fn prepare_thread() {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    // SAFETY: a plain call.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

#[cfg(not(windows))]
fn prepare_thread() {}

// --- commands ---------------------------------------------------------------------

#[derive(Serialize)]
pub struct Source {
    id: String,
    name: String,
}

#[derive(Serialize, Default)]
pub struct Options {
    /// The system asks what to share, after you start.
    system_asks: bool,
    screens: Vec<Source>,
    windows: Vec<Source>,
}

/// What can be shared. On Linux the system asks that itself.
#[tauri::command]
pub async fn screen_options() -> Res<Options> {
    if cfg!(target_os = "linux") {
        return Ok(Options {
            system_asks: true,
            ..Default::default()
        });
    }
    let screens = capture::displays().await.map_err(|e| e.to_string())?;
    let windows = capture::windows().await.unwrap_or_default();
    Ok(Options {
        system_asks: false,
        screens: screens
            .into_iter()
            .map(|d| Source {
                id: d.id,
                name: format!("{} ({}×{})", d.name, d.width, d.height),
            })
            .collect(),
        windows: windows
            .into_iter()
            .filter(|w| !w.title.is_empty() && w.title != "WIRED")
            .map(|w| Source {
                id: w.id,
                name: w.title,
            })
            .collect(),
    })
}

/// Starts sharing. False if they changed their mind in the system's dialog.
#[tauri::command]
pub async fn screen_start(
    app: AppHandle,
    picked: Picked,
    quality: Quality,
    sound: PickedSound,
) -> Res<bool> {
    let state = app.state::<AppState>();
    let node = crate::node(&state).await;
    if node.voice_state().channel.is_none() {
        return Err("Join a voice channel first.".into());
    }
    stop_sharing(&app).await;
    let quality = quality.sane();
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(Status::default()));
    // Leaving the call while the system still asks ends it too.
    *state.screen.starting.lock().unwrap() = Some(stop.clone());
    let (ready, started) = tokio::sync::oneshot::channel();
    let thread = {
        let (app, node, stop, status) = (app.clone(), node.clone(), stop.clone(), status.clone());
        std::thread::Builder::new()
            .name("wired-screen".into())
            .spawn(move || {
                prepare_thread();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let Ok(runtime) = runtime else { return };
                let result = runtime.block_on(run(&node, picked, quality, &stop, &status, ready));
                // Ended by itself: the window closed, or everything failed.
                if !stop.load(Ordering::Relaxed) {
                    if node
                        .voice_state()
                        .members
                        .iter()
                        .any(|m| m.me && m.screen.is_some())
                    {
                        let _ = node.screen_share(None);
                    }
                    let why = result.err().map(|e| {
                        eprintln!("screen: {e:#}");
                        "Your screen isn't shared anymore: the window closed, or the video failed."
                    });
                    let _ = app.emit("wired-screen-ended", why);
                    // Also ends its sound. Not from here: that waits for this thread.
                    std::thread::spawn(move || {
                        app.state::<AppState>().screen.stop_one(&stop);
                    });
                }
            })
            .map_err(|e| e.to_string())?
    };
    let mut share = Share {
        stop,
        thread: Some(thread),
        status,
        _sound: None,
    };
    let result = started.await.unwrap_or(Err(String::new()));
    if let Err(why) = result {
        let _ = tauri::async_runtime::spawn_blocking(move || drop(share)).await;
        return if why.is_empty() { Ok(false) } else { Err(why) };
    }
    // The sound may fail without taking the picture with it.
    let what = match sound {
        PickedSound::None => None,
        PickedSound::All => Some(What::Screen { only: None }),
        PickedSound::App(id) => Some(What::Screen { only: Some(id) }),
    };
    let mut has_sound = false;
    if let Some(what) = what {
        let started = tauri::async_runtime::spawn_blocking({
            let (app, node) = (app.clone(), node.clone());
            move || app.state::<AppState>().voice.start_sound(node, what)
        })
        .await
        .map_err(|e| e.to_string())?;
        match started {
            Ok(sound) => {
                share._sound = Some(sound);
                has_sound = true;
            }
            Err(e) => eprintln!("screen: no sound: {e:#}"),
        }
    }
    if let Err(e) = node.screen_share(Some(ScreenInfo { sound: has_sound })) {
        let _ = tauri::async_runtime::spawn_blocking(move || drop(share)).await;
        return Err(e.to_string());
    }
    *state.screen.sharing.lock().unwrap() = Some(share);
    Ok(true)
}

async fn stop_sharing(app: &AppHandle) {
    let app = app.clone();
    // Waits for the thread, which may be busy for a moment.
    let _ = tauri::async_runtime::spawn_blocking(move || {
        app.state::<AppState>().screen.stop();
    })
    .await;
}

#[tauri::command]
pub async fn screen_stop(app: AppHandle) -> Res<VoiceState> {
    let state = app.state::<AppState>();
    let node = crate::node(&state).await;
    let _ = node.screen_share(None);
    stop_sharing(&app).await;
    Ok(node.voice_state())
}

#[tauri::command]
pub async fn screen_status(state: State<'_, AppState>) -> Res<Option<Status>> {
    let sharing = state.screen.sharing.lock().unwrap();
    Ok(sharing.as_ref().map(|s| s.status.lock().unwrap().clone()))
}

/// What decodes a shared screen here, instead of the window.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum DecodeBy {
    Gpu,
    Cpu,
}

/// Starts watching someone's screen. Each message starts with what it is (1 byte)
/// and when it was captured (8 bytes, little endian, in microseconds):
///
/// - 0 and 1: a compressed picture (H.264). A decoder can start at a 1.
/// - 2: a picture to show, with `decode`: width and height (4 bytes each), then
///   its pixels as I420.
///
/// An empty one means it's over. A single byte means `decode` doesn't work here,
/// so the window has to ask for something else.
#[tauri::command]
pub async fn screen_watch(
    state: State<'_, AppState>,
    member: String,
    decode: Option<DecodeBy>,
    frames: Channel<InvokeResponseBody>,
) -> Res<()> {
    let node = crate::node(&state).await;
    let mut incoming = node.watch(&member).map_err(|e| e.to_string())?;
    if let Some(by) = decode {
        state.screen.shown.store(0, Ordering::Relaxed);
        let shown = state.screen.shown.clone();
        std::thread::Builder::new()
            .name("wired-screen-view".into())
            .spawn(move || {
                prepare_thread();
                let last = match play(incoming, by, &shown, &frames) {
                    Ok(()) => Vec::new(),
                    Err(e) => {
                        eprintln!("screen: the {by:?} can't decode it: {e:#}");
                        vec![0]
                    }
                };
                let _ = frames.send(InvokeResponseBody::Raw(last));
            })
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    tauri::async_runtime::spawn(async move {
        while let Some(frame) = incoming.recv().await {
            let mut message = Vec::with_capacity(9 + frame.data.len());
            message.push(frame.key as u8);
            message.extend_from_slice(&frame.at.to_le_bytes());
            message.extend_from_slice(&frame.data);
            if frames.send(InvokeResponseBody::Raw(message)).is_err() {
                return;
            }
        }
        let _ = frames.send(InvokeResponseBody::Raw(Vec::new()));
    });
    Ok(())
}

/// The window has shown this many decoded pictures.
#[tauri::command]
pub fn screen_shown(state: State<'_, AppState>, count: u32) {
    state.screen.shown.store(count, Ordering::Relaxed);
}

/// Pictures the window may have waiting. More only adds delay.
const WAITING: u32 = 3;
/// Nothing came out this long after the first one went in: it doesn't work.
const NOTHING_AFTER: Duration = Duration::from_millis(1500);
/// This many errors in a row, too.
const ERRORS: u32 = 3;

/// Decodes and hands over pictures until the share ends. Fails when this way of
/// decoding doesn't work.
fn play(
    mut incoming: tokio::sync::mpsc::Receiver<wired_core::screen::VideoFrame>,
    by: DecodeBy,
    shown: &AtomicU32,
    frames: &Channel<InvokeResponseBody>,
) -> anyhow::Result<()> {
    let mut decoder: Option<Decoder> = None;
    let mut began: Option<Instant> = None;
    let (mut got, mut sent, mut errors) = (0u32, 0u32, 0u32);
    let mut closed = false;
    while !closed {
        let next = tauri::async_runtime::block_on(async {
            tokio::time::timeout(Duration::from_millis(200), incoming.recv()).await
        });
        if got == 0 && began.is_some_and(|t| t.elapsed() > NOTHING_AFTER) {
            anyhow::bail!("nothing came out");
        }
        let frame = match next {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(_) => continue,
        };
        if decoder.is_none() && frame.key {
            let new = Decoder::new(by, &frame.data)?;
            if began.is_none() {
                eprintln!("screen: decoded by {}", new.name());
            }
            decoder = Some(new);
        }
        let Some(d) = &mut decoder else { continue };
        began.get_or_insert_with(Instant::now);
        let result = d.decode(&frame, &mut |at, size, planes| {
            got += 1;
            errors = 0;
            // Every picture has to be decoded, but not every one has to be shown.
            if sent.saturating_sub(shown.load(Ordering::Relaxed)) < WAITING {
                sent += 1;
                let message = InvokeResponseBody::Raw(as_message(at, size, planes));
                closed |= frames.send(message).is_err();
            }
        });
        if let Err(e) = result {
            errors += 1;
            if got == 0 || errors >= ERRORS {
                return Err(e);
            }
            // Go on from the next full one.
            decoder = None;
        }
    }
    Ok(())
}

/// Y, U and V, each with the length of its rows.
type Planes<'a> = [(&'a [u8], usize); 3];
/// Gets a decoded picture: when it was captured, its size, and its pixels.
type Each<'a> = dyn FnMut(u64, (usize, usize), Planes) + 'a;

enum Decoder {
    Library(Box<decode::Decoder>),
    OpenH264(Box<openh264::decoder::Decoder>),
}

impl Decoder {
    /// `data` is the first picture, which starts with the video's settings.
    fn new(by: DecodeBy, data: &[u8]) -> anyhow::Result<Self> {
        Ok(match by {
            DecodeBy::Gpu => Self::library(decode::Backend::Hardware, data)?,
            DecodeBy::Cpu => Self::OpenH264(Box::new(openh264::decoder::Decoder::new()?)),
        })
    }

    fn library(backend: decode::Backend, data: &[u8]) -> anyhow::Result<Self> {
        let settings = data
            .windows(7)
            .find(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7);
        let Some(&[_, _, _, _, profile, constraints, level]) = settings else {
            anyhow::bail!("the video's settings are missing");
        };
        let codec = hang::catalog::H264 {
            in_band: true,
            profile,
            constraints,
            level,
        };
        let mut config = decode::Config::new();
        config.backend = backend;
        config.output = moq_video::Output::Cpu;
        let decoder = decode::Decoder::new(&hang::catalog::VideoConfig::new(codec), &config)?;
        Ok(Self::Library(Box::new(decoder)))
    }

    fn name(&self) -> &str {
        match self {
            Self::Library(d) => d.name(),
            Self::OpenH264(_) => "openh264",
        }
    }

    fn decode(
        &mut self,
        frame: &wired_core::screen::VideoFrame,
        each: &mut Each,
    ) -> anyhow::Result<()> {
        match self {
            Self::Library(d) => {
                d.decode(&frame.data, Timestamp::from_micros(frame.at)?, frame.key)?;
                while let Some(picture) = d.receive()? {
                    let at = picture.timestamp.as_micros()? as u64;
                    let picture = picture.surface.into_i420()?;
                    let (w, h) = (picture.width() as usize, picture.height() as usize);
                    let (y, colors) = picture.data().split_at(w * h);
                    let (u, v) = colors.split_at(w / 2 * (h / 2));
                    each(at, (w, h), [(y, w), (u, w / 2), (v, w / 2)]);
                }
            }
            Self::OpenH264(d) => {
                use openh264::formats::YUVSource;
                if let Some(p) = d.decode(&frame.data)? {
                    let (y, u, v) = p.strides();
                    each(
                        frame.at,
                        p.dimensions(),
                        [(p.y(), y), (p.u(), u), (p.v(), v)],
                    );
                }
            }
        }
        Ok(())
    }
}

fn as_message(at: u64, (width, height): (usize, usize), planes: Planes) -> Vec<u8> {
    let mut message = Vec::with_capacity(17 + width * height * 3 / 2);
    message.push(2);
    message.extend_from_slice(&at.to_le_bytes());
    message.extend_from_slice(&(width as u32).to_le_bytes());
    message.extend_from_slice(&(height as u32).to_le_bytes());
    for (n, (plane, stride)) in planes.into_iter().enumerate() {
        let (w, h) = if n == 0 {
            (width, height)
        } else {
            (width / 2, height / 2)
        };
        for row in plane.chunks(stride).take(h) {
            message.extend_from_slice(&row[..w]);
        }
    }
    message
}

#[tauri::command]
pub async fn screen_unwatch(state: State<'_, AppState>, member: String) -> Res<()> {
    let node = crate::node(&state).await;
    // They may be watching someone else by now.
    if node.watching().as_ref() == Some(&member) {
        node.watch_stop();
    }
    Ok(())
}

/// Fills the whole screen with the window, for watching.
#[tauri::command]
pub async fn window_fullscreen(window: tauri::WebviewWindow, on: bool) -> Res<()> {
    window.set_fullscreen(on).map_err(|e| e.to_string())
}

#[derive(Default)]
pub struct Screens {
    starting: Mutex<Option<Arc<AtomicBool>>>,
    sharing: Mutex<Option<Share>>,
    /// Decoded pictures the window has shown of what we watch.
    shown: Arc<AtomicU32>,
}

impl Screens {
    pub fn stop(&self) {
        if let Some(starting) = self.starting.lock().unwrap().take() {
            starting.store(true, Ordering::Relaxed);
        }
        let old = self.sharing.lock().unwrap().take();
        drop(old);
    }

    /// Ends this share, unless another one replaced it already.
    fn stop_one(&self, which: &Arc<AtomicBool>) {
        let old = {
            let mut sharing = self.sharing.lock().unwrap();
            sharing.take_if(|s| Arc::ptr_eq(&s.stop, which))
        };
        drop(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_shape_and_never_enlarges() {
        let size = |w, h| Size::new(w, h);
        assert_eq!(fit(size(1920, 1080), 1080), (1920, 1080));
        assert_eq!(fit(size(2560, 1440), 1080), (1920, 1080));
        assert_eq!(fit(size(1366, 768), 1080), (1366, 768));
        assert_eq!(fit(size(1081, 1921), 720), (720, 1280));
        let (w, h) = fit(size(3440, 1440), 1080);
        assert!(w % 2 == 0 && h % 2 == 0 && w * h <= 1920 * 1082);
    }

    #[test]
    fn a_slow_connection_gets_less_and_recovers() {
        let quality = Quality {
            height: 1080,
            fps: 30,
        };
        let most = quality.most();
        assert!((5_500_000..6_500_000).contains(&most), "{most}");
        let mut rate = most;
        for _ in 0..20 {
            rate = next_rate(rate, most, Duration::from_secs(2));
        }
        assert_eq!(rate, LEAST_RATE);
        for _ in 0..60 {
            rate = next_rate(rate, most, Duration::from_millis(100));
        }
        assert_eq!(rate, most);
    }

    fn picture(size: Size, n: u32) -> Frame {
        let pixels: Vec<u8> = (0..size.width * size.height)
            .flat_map(|i| {
                let v = ((i % size.width) / 5 + n * 3) as u8;
                [v, 255 - v, 80, 255]
            })
            .collect();
        let at = Timestamp::from_micros(u64::from(n) * 33_333).unwrap();
        Frame::new(at, Surface::rgba(&pixels, size).unwrap())
    }

    /// Where there's no graphics card (as here and in CI), it ends up on the
    /// processor, and still works. With one, it stays there.
    #[test]
    fn someone_always_compresses_it() {
        let mut compressor = Compressor::new(Quality {
            height: 720,
            fps: 30,
        });
        let (mut keys, mut packets) = (0, 0);
        for n in 0..20 {
            // The window changes size halfway.
            let size = if n < 10 {
                Size::new(800, 600)
            } else {
                Size::new(1000, 500)
            };
            compressor
                .encode(&picture(size, n), n == 5, &mut |key, data| {
                    packets += 1;
                    keys += u32::from(key);
                    assert!(!data.is_empty());
                })
                .unwrap();
        }
        println!(
            "by {:?}: {packets} packets, {keys} keyframes",
            compressor.by
        );
        assert!(packets >= 15 && keys >= 3);
    }

    #[test]
    fn a_card_that_breaks_in_the_middle_is_replaced() {
        let mut compressor = Compressor::new(Quality {
            height: 720,
            fps: 30,
        });
        compressor.breaks_at = Some(6);
        let mut sent = Vec::new();
        for n in 0..20 {
            let before = compressor.by;
            compressor
                .encode(&picture(Size::new(640, 360), n), n == 0, &mut |key, _| {
                    sent.push((n, key))
                })
                .unwrap();
            if compressor.by != before {
                // Whoever watches can go on from the very same picture.
                assert_eq!(sent.last(), Some(&(n, true)), "{:?}", compressor.by);
            }
        }
        assert_eq!(compressor.by, By::Cpu);
        let pictures: Vec<u32> = sent.iter().map(|s| s.0).collect();
        assert_eq!(pictures, (0..20).collect::<Vec<_>>(), "none is missing");
    }

    /// What we compress comes out the same when WIRED decodes it itself: with
    /// OpenH264, and through the library that uses the graphics card.
    #[test]
    fn wired_can_decode_it_itself() {
        let size = Size::new(642, 362);
        let mut compressor = Compressor::new(Quality {
            height: 720,
            fps: 30,
        });
        // A graphics card may hold a few pictures back.
        compressor.by = By::Cpu;
        let mut video = Vec::new();
        for n in 0..12u32 {
            compressor
                .encode(&picture(size, n), n == 0, &mut |key, data| {
                    video.push(wired_core::screen::VideoFrame {
                        number: u64::from(n) + 1,
                        key,
                        at: u64::from(n) * 33_333,
                        data,
                    })
                })
                .unwrap();
        }
        let first = &video[0].data;
        for mut decoder in [
            Decoder::new(DecodeBy::Cpu, first).unwrap(),
            Decoder::library(decode::Backend::Software, first).unwrap(),
        ] {
            let mut messages = Vec::new();
            for frame in &video {
                decoder
                    .decode(frame, &mut |at, size, planes| {
                        messages.push((at, as_message(at, size, planes)))
                    })
                    .unwrap();
            }
            assert!(messages.len() >= 10, "{}", messages.len());
            let (at, last) = messages.last().unwrap();
            assert_eq!(last.len(), 17 + 642 * 362 * 3 / 2);
            let wanted = picture(size, (at / 33_333) as u32)
                .surface
                .into_i420()
                .unwrap();
            let off: f64 = last[17..]
                .iter()
                .zip(wanted.data())
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>()
                / wanted.data().len() as f64;
            assert!(off < 12.0, "{}: off by {off} on average", decoder.name());
        }
    }

    /// 1440p works on the processor too, at 30.
    #[test]
    fn the_largest_choice_works_on_the_processor() {
        let mut compressor = Compressor::new(Quality {
            height: 1440,
            fps: 60,
        });
        compressor.by = By::Cpu;
        assert_eq!(compressor.fps(), 30);
        let mut decoder = openh264::decoder::Decoder::new().unwrap();
        let mut size = None;
        for n in 0..5 {
            let picture = picture(Size::new(2560, 1440), n);
            compressor
                .encode(&picture, n == 0, &mut |_, data| {
                    if let Some(p) = decoder.decode(&data).unwrap() {
                        use openh264::formats::YUVSource;
                        size = Some(p.dimensions());
                    }
                })
                .unwrap();
        }
        assert_eq!(size, Some((2560, 1440)));
    }
}
