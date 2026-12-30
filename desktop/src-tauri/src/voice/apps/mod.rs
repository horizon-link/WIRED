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
        mpsc::RecvTimeoutError,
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

/// Where the sound of other apps comes from.
trait Source: Send + Sync + 'static {
    /// Records until it's dropped.
    type Recording: Send + 'static;

    fn streams(&self) -> anyhow::Result<Vec<Stream>>;

    /// Starts recording one stream. That can take long, so it has to stop trying
    /// once `give_up` is set.
    fn record(
        &self,
        key: u32,
        into: Samples,
        give_up: &AtomicBool,
    ) -> anyhow::Result<Self::Recording>;
}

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
/// A stream that couldn't be recorded gets another try after this long.
const TRY_AGAIN: Duration = Duration::from_secs(5);
/// Longer than this, and the app is probably paused. Then it's shared already,
/// and heard once it plays.
const FIRST_SOUND: Duration = Duration::from_secs(1);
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
                    let system = match system::System::new() {
                        Ok(s) => Arc::new(s),
                        Err(e) => {
                            let _ = ready.send(Err(e));
                            return;
                        }
                    };
                    // With a screen, one app that can't be recorded is no
                    // reason to go without the others.
                    let picky = matches!(what, What::App(_));
                    follow(&system, wanted, picky, &stop, in_call, ready, |samples| {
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

/// A stream we record, or try to.
enum Take<R> {
    /// On a thread of its own: one app that doesn't answer must not hold up the
    /// sound of the others.
    Starting(Arc<AtomicBool>),
    Recording(#[allow(dead_code)] R, Samples),
    Failed(Instant),
}

impl<R> Drop for Take<R> {
    fn drop(&mut self) {
        if let Take::Starting(give_up) = self {
            give_up.store(true, Ordering::Relaxed);
        }
    }
}

/// Records every stream of the apps, also ones they open later, and hands over
/// their mix 20 ms at a time. With `picky`, it fails when nothing can be
/// recorded at first.
fn follow<S: Source>(
    system: &Arc<S>,
    wanted: impl Fn(&App) -> bool,
    picky: bool,
    stop: &AtomicBool,
    go_on: impl Fn() -> bool,
    ready: std::sync::mpsc::Sender<anyhow::Result<()>>,
    mut each: impl FnMut(&[f32]),
) {
    let mut takes: HashMap<u32, Take<S::Recording>> = HashMap::new();
    let (started, starting) = std::sync::mpsc::channel();
    let mut mixer = Mixer::default();
    let mut packet = Vec::with_capacity(PACKET * 2);
    let mut ready = Some(ready);
    let mut problem = None;
    let began = Instant::now();
    // Looks for streams on a thread of its own too, which ends with `look`.
    let (look, looking) = std::sync::mpsc::channel::<()>();
    let (found, streams) = std::sync::mpsc::channel();
    let looker = {
        let system = system.clone();
        std::thread::Builder::new()
            .name("wired-streams".into())
            .spawn(move || {
                loop {
                    let _ = found.send(system.streams());
                    if looking.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            })
    };
    if let Err(e) = looker {
        let _ = ready.take().map(|r| r.send(Err(e.into())));
        return;
    }
    let mut looked = false;
    let mut checked = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if checked.elapsed() >= LOOK_EVERY {
            checked = Instant::now();
            if !go_on() {
                break;
            }
        }
        if let Ok(streams) = streams.try_recv() {
            looked = true;
            if let Ok(streams) = streams {
                let mine: Vec<u32> = streams
                    .iter()
                    .filter(|s| wanted(&s.app))
                    .map(|s| s.key)
                    .collect();
                takes.retain(|key, take| {
                    mine.contains(key)
                        && !matches!(take, Take::Failed(at) if at.elapsed() > TRY_AGAIN)
                });
                for key in mine {
                    if takes.contains_key(&key) {
                        continue;
                    }
                    let give_up = Arc::new(AtomicBool::new(false));
                    takes.insert(key, Take::Starting(give_up.clone()));
                    let (system, started) = (system.clone(), started.clone());
                    let spawned = std::thread::Builder::new()
                        .name("wired-record".into())
                        .spawn(move || {
                            let samples = Samples::default();
                            let result = system.record(key, samples.clone(), &give_up);
                            let _ = started.send((key, give_up, result.map(|r| (r, samples))));
                        });
                    if spawned.is_err() {
                        takes.insert(key, Take::Failed(Instant::now()));
                    }
                }
            }
        }
        while let Ok((key, give_up, result)) = starting.try_recv() {
            // It closed in the meantime.
            if give_up.load(Ordering::Relaxed) {
                continue;
            }
            let take = match result {
                Ok((recording, samples)) => Take::Recording(recording, samples),
                Err(e) => {
                    eprintln!("sound: couldn't record an app: {e:#}");
                    problem = Some(e);
                    Take::Failed(Instant::now())
                }
            };
            takes.insert(key, take);
        }
        // Only the start decides whether it works. Later the app may be closed
        // and opened again.
        if ready.is_some() {
            let any = |f: fn(&Take<S::Recording>) -> bool| takes.values().any(f);
            let waiting = !looked || any(|t| matches!(t, Take::Starting(_)));
            let result = if !picky || any(|t| matches!(t, Take::Recording(..))) {
                Some(Ok(()))
            } else if waiting && began.elapsed() < FIRST_SOUND {
                None
            } else {
                Some(problem.take().map_or(Ok(()), Err))
            };
            if let Some(result) = result {
                let failed = result.is_err();
                let _ = ready.take().map(|r| r.send(result));
                if failed {
                    break;
                }
            }
        }
        let recording = || {
            takes.iter().filter_map(|(key, take)| match take {
                Take::Recording(_, samples) => Some((*key, samples)),
                _ => None,
            })
        };
        while mixer.next(recording(), &mut packet) {
            each(&packet);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    drop(look);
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

    /// Three apps: 1 plays, 2 never answers, 3 can't be recorded.
    struct Fake;

    struct Playing(Arc<AtomicBool>);

    impl Drop for Playing {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    impl Source for Fake {
        type Recording = Playing;

        fn streams(&self) -> anyhow::Result<Vec<Stream>> {
            Ok((1..=3)
                .map(|key| Stream {
                    key,
                    app: App {
                        name: key.to_string(),
                        id: key.to_string(),
                    },
                })
                .collect())
        }

        fn record(&self, key: u32, into: Samples, give_up: &AtomicBool) -> anyhow::Result<Playing> {
            match key {
                1 => {
                    let stop = Arc::new(AtomicBool::new(false));
                    let over = stop.clone();
                    std::thread::spawn(move || {
                        while !over.load(Ordering::Relaxed) {
                            into.lock().unwrap().extend([0.25; FULL]);
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    });
                    Ok(Playing(stop))
                }
                2 => {
                    while !give_up.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    anyhow::bail!("gone")
                }
                _ => anyhow::bail!("broken"),
            }
        }
    }

    /// Follows some of the fake apps for this long: how it started, and when
    /// each packet came.
    fn follow_fake(apps: &[&str], picky: bool, ms: u64) -> (anyhow::Result<()>, Vec<Instant>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (stop, began, mut heard) = (AtomicBool::new(false), Instant::now(), Vec::new());
        let fake = Arc::new(Fake);
        follow(
            &fake,
            |a| apps.contains(&a.id.as_str()),
            picky,
            &stop,
            || began.elapsed() < Duration::from_millis(ms),
            tx,
            |_| heard.push(Instant::now()),
        );
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(Arc::strong_count(&fake), 1, "a thread stayed behind");
        (rx.recv().unwrap(), heard)
    }

    #[test]
    fn an_app_that_hangs_does_not_hold_up_the_others() {
        let (started, heard) = follow_fake(&["1", "2", "3"], false, 1500);
        started.unwrap();
        assert!(heard.len() > 25, "{}", heard.len());
        let gap = heard.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(gap < Duration::from_millis(300), "{gap:?}");
    }

    #[test]
    fn one_app_that_cannot_be_recorded_says_so() {
        assert!(follow_fake(&["3"], true, 1500).0.is_err());
        // It may only be paused.
        assert!(follow_fake(&["2"], true, 1500).0.is_ok());
        // With a screen, the picture is what matters.
        assert!(follow_fake(&["3"], false, 500).0.is_ok());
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
            &Arc::new(system::System::new().unwrap()),
            |a: &App| a.id == id,
            true,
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
