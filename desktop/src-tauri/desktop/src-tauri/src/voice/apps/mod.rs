//! Sharing one app's sound in a call: finding which apps play something, and
//! recording just that one.
//!
//! An app can have several streams (a browser has one per tab) and often opens
//! a new one for the next song. So sharing follows the app, not a stream.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use wired_core::Node;

use super::dsp::{PACKET, SharedEncoder, level_db};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "none.rs"]
mod system;

/// An app that's playing something.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// The program behind it: stays the same when it opens a new stream.
    pub id: String,
}

/// One stream of an app, as the system numbers it.
#[derive(Clone, Debug)]
struct Stream {
    key: u32,
    app: App,
}

/// 48 kHz stereo, left and right in turn.
type Samples = Arc<Mutex<VecDeque<f32>>>;

/// The apps that have sound right now, each once.
pub fn list() -> anyhow::Result<Vec<App>> {
    let mut apps: Vec<App> = system::System::new()?
        .streams()?
        .into_iter()
        .map(|s| s.app)
        .collect();
    apps.sort_by(|a, b| {
        let key = |x: &App| (x.name.to_lowercase(), x.id.clone());
        key(a).cmp(&key(b))
    });
    apps.dedup_by(|a, b| a.id == b.id);
    Ok(apps)
}

/// How often to look for streams the app opened or closed.
const LOOK_EVERY: Duration = Duration::from_millis(400);
/// Below this it's silence (dB), and after this long nothing is sent.
const SILENCE_DB: f32 = -90.0;
const SILENT_PACKETS: u32 = 50;

/// What to share the sound of.
#[derive(Clone, Debug)]
pub enum What {
    /// One app, for everyone in the call.
    App(App),
    /// What goes with a shared screen, for who watches it: one app by its id,
    /// or everything.
    Screen { only: Option<String> },
}

/// The app that's shared on its own (by its id). A shared screen leaves it out,
/// or whoever watches would hear it twice.
pub type OnItsOwn = Arc<Mutex<Option<String>>>;

/// Shares sound with the call until it's dropped.
pub struct Sharing {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Sharing {
    /// `heard` also gets the sound (mono), so your microphone's echo
    /// cancellation knows about it when you use speakers.
    pub fn start(
        node: Node,
        what: What,
        on_its_own: OnItsOwn,
        heard: Samples,
    ) -> anyhow::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = std::sync::mpsc::channel();
        let thread = {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("wired-sharing".into())
                .spawn(move || {
                    let mut encoder = match SharedEncoder::new() {
                        Ok(e) => e,
                        Err(e) => {
                            let _ = ready.send(Err(e));
                            return;
                        }
                    };
                    // Also over when the call ended some other way (the
                    // channel or the group was deleted).
                    let in_call = || node.voice_state().channel.is_some();
                    let wanted = |app: &App| match &what {
                        What::App(one) => app.id == one.id,
                        What::Screen { only: Some(id) } => app.id == *id,
                        What::Screen { only: None } => {
                            on_its_own.lock().unwrap().as_ref() != Some(&app.id)
                        }
                    };
                    follow(wanted, &stop, in_call, ready, |samples| {
                        if let Ok(mut q) = heard.lock() {
                            q.extend(
                                samples
                                    .as_chunks::<2>()
                                    .0
                                    .iter()
                                    .map(|s| (s[0] + s[1]) / 2.0),
                            );
                            let extra = q.len().saturating_sub(PACKET * 5);
                            q.drain(..extra);
                        }
                        if let Some((seq, opus)) = encoder.encode(samples) {
                            match what {
                                What::App(_) => node.send_shared(seq, &opus),
                                What::Screen { .. } => node.send_screen_sound(seq, &opus),
                            }
                        }
                    });
                })?
        };
        let sharing = Self {
            stop,
            thread: Some(thread),
        };
        match started.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result.map(|()| sharing),
            Err(_) => anyhow::bail!("The sound system didn't answer."),
        }
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Records every stream of the apps, also ones they open later, and hands over
/// their mix 20 ms at a time.
fn follow(
    wanted: impl Fn(&App) -> bool,
    stop: &AtomicBool,
    go_on: impl Fn() -> bool,
    ready: std::sync::mpsc::Sender<anyhow::Result<()>>,
    mut each: impl FnMut(&[f32]),
) {
    let system = match system::System::new() {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let mut recording: HashMap<u32, (system::Recording, Samples)> = HashMap::new();
    let mut mixer = Mixer::default();
    let mut packet = Vec::with_capacity(PACKET * 2);
    let mut looked: Option<Instant> = None;
    let mut ready = Some(ready);
    while !stop.load(Ordering::Relaxed) {
        if looked.is_none_or(|t| t.elapsed() >= LOOK_EVERY) {
            looked = Some(Instant::now());
            if !go_on() {
                return;
            }
            if let Ok(streams) = system.streams() {
                let mine: Vec<u32> = streams
                    .iter()
                    .filter(|s| wanted(&s.app))
                    .map(|s| s.key)
                    .collect();
                recording.retain(|key, _| mine.contains(key));
                let mut problem = None;
                for key in mine {
                    if recording.contains_key(&key) {
                        continue;
                    }
                    let samples = Samples::default();
                    match system.record(key, samples.clone()) {
                        Ok(r) => {
                            recording.insert(key, (r, samples));
                        }
                        Err(e) => problem = Some(e),
                    }
                }
                // Only the first look decides whether it works. Later the app
                // may be closed and opened again.
                if let Some(ready) = ready.take() {
                    let result = match problem {
                        Some(e) if recording.is_empty() => Err(e),
                        _ => Ok(()),
                    };
                    let failed = result.is_err();
                    let _ = ready.send(result);
                    if failed {
                        return;
                    }
                }
            }
        }
        while mixer.next(recording.iter().map(|(k, (_, s))| (*k, s)), &mut packet) {
            each(&packet);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Adds an app's streams together. One of them sets the pace, because each
/// arrives at its own moments. The rest wait until they have a little spare,
/// so they don't stutter.
#[derive(Default)]
struct Mixer {
    lead: Option<u32>,
    joined: Vec<u32>,
    waited: Option<Instant>,
}

/// Interleaved samples in one packet.
const FULL: usize = PACKET * 2;
/// The one setting the pace is given up on after this long without sound.
const LEAD_GONE: Duration = Duration::from_millis(60);

impl Mixer {
    /// Takes the next 20 ms. False when there isn't enough yet.
    fn next<'a>(
        &mut self,
        streams: impl Iterator<Item = (u32, &'a Samples)>,
        out: &mut Vec<f32>,
    ) -> bool {
        let mut queues: Vec<_> = streams
            .filter_map(|(key, s)| Some((key, s.lock().ok()?)))
            .collect();
        queues.sort_by_key(|q| q.0);
        let len = |key: u32| queues.iter().find(|q| q.0 == key).map(|q| q.1.len());
        match self.lead.and_then(len) {
            Some(n) if n >= FULL => self.waited = None,
            Some(_) if self.waited.get_or_insert_with(Instant::now).elapsed() < LEAD_GONE => {
                return false;
            }
            _ => {
                self.waited = None;
                self.lead = queues.iter().find(|q| q.1.len() >= FULL).map(|q| q.0);
                if self.lead.is_none() {
                    return false;
                }
            }
        }
        self.joined
            .retain(|key| len(*key).is_some_and(|n| n >= FULL));
        out.clear();
        out.resize(FULL, 0.0);
        for (key, queue) in &mut queues {
            let is_lead = self.lead == Some(*key);
            if !is_lead && !self.joined.contains(key) {
                if queue.len() < FULL * 2 {
                    continue;
                }
                self.joined.push(*key);
            }
            for (o, s) in out.iter_mut().zip(queue.drain(..FULL)) {
                *o += s;
            }
            // Never fall behind: something held us up.
            let extra = queue.len().saturating_sub(FULL * 8);
            queue.drain(..extra);
        }
        true
    }
}

/// Counts quiet packets, to stop sending while the music is paused.
#[derive(Default)]
pub struct Silence(u32);

impl Silence {
    /// Whether this packet is worth sending.
    pub fn check(&mut self, samples: &[f32]) -> bool {
        self.0 = if level_db(samples) > SILENCE_DB {
            0
        } else {
            self.0.saturating_add(1)
        };
        self.0 < SILENT_PACKETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(value: f32, packets: usize) -> Samples {
        Arc::new(Mutex::new(vec![value; FULL * packets].into()))
    }

    #[test]
    fn streams_of_one_app_are_added_together() {
        let (a, b) = (queue(0.25, 4), queue(0.5, 1));
        let mut mixer = Mixer::default();
        let mut out = Vec::new();
        let both = |a, b| [(1, a), (2, b)].into_iter();
        // The second one joins once it has some spare.
        assert!(mixer.next(both(&a, &b), &mut out));
        assert_eq!((out.len(), out[0]), (FULL, 0.25));
        b.lock().unwrap().extend(vec![0.5; FULL * 2]);
        assert!(mixer.next(both(&a, &b), &mut out));
        assert_eq!(out[0], 0.75);
        // The first one ends (the next song has a new stream): the other goes on.
        assert!(mixer.next(both(&a, &b), &mut out));
        assert!(mixer.next(both(&a, &b), &mut out));
        b.lock().unwrap().extend(vec![0.5; FULL * 2]);
        assert!(!mixer.next(both(&a, &b), &mut out), "it may only be late");
        std::thread::sleep(LEAD_GONE);
        assert!(mixer.next(both(&a, &b), &mut out));
        assert_eq!(out[0], 0.5);
    }

    #[test]
    fn a_pause_stops_sending_but_a_short_gap_does_not() {
        let mut silence = Silence::default();
        assert!((0..SILENT_PACKETS - 1).all(|_| silence.check(&[0.0; FULL])));
        assert!(!silence.check(&[0.0; FULL]));
        assert!(silence.check(&[0.1; FULL]));
    }

    /// Needs a sound server playing the program in `APP`:
    /// `APP=pw-cat cargo test records_only_one_app -- --ignored`
    #[test]
    #[ignore]
    fn records_only_one_app() {
        let apps = list().unwrap();
        println!("apps: {apps:?}");
        let id = std::env::var("APP").unwrap();
        assert!(apps.iter().any(|a| a.id == id), "{id} isn't playing");
        let stop = AtomicBool::new(false);
        let mut heard: Vec<f32> = Vec::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let started = Instant::now();
        follow(
            |a: &App| a.id == id,
            &stop,
            || true,
            tx,
            |samples| {
                if heard.is_empty() {
                    println!("first sound after {:?}", started.elapsed());
                }
                heard.extend_from_slice(samples);
                if started.elapsed() > Duration::from_secs(5) {
                    stop.store(true, Ordering::Relaxed);
                }
            },
        );
        rx.recv().unwrap().unwrap();
        let seconds = heard.len() as f32 / 96_000.0;
        // How strong a tone is, on each side.
        let tone = |side: usize, hz: f32| {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            let one: Vec<f32> = heard.iter().skip(side).step_by(2).copied().collect();
            for (i, s) in one.iter().enumerate() {
                let t = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
                re += s * t.cos();
                im += s * t.sin();
            }
            (re * re + im * im).sqrt() * 2.0 / one.len() as f32
        };
        for hz in [440.0, 660.0, 1000.0] {
            println!("{hz} Hz: left {:.3}, right {:.3}", tone(0, hz), tone(1, hz));
        }
        println!("{seconds:.2} s recorded");
        assert!(seconds > 3.5 && seconds < 5.5);
    }
}
