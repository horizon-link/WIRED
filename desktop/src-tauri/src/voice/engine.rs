//! The voice engine: one thread that runs only while you're in a voice channel
//! (or testing your microphone). Every 10 ms it takes a block from the mic,
//! cleans it, sends it if you're talking, and mixes everyone else's audio for
//! the speakers.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::sync::mpsc;
use wired_core::{Node, VoicePacket};

use super::{
    devices::{self, Queue},
    dsp::{
        BLOCK, Cleaner, Cleanup, Encoder, Jitter, PACKET, VoiceActivity, level_db, mix_into,
        soft_clip, unpack,
    },
};

/// What the engine is doing.
pub enum Mode {
    /// In a voice channel.
    Call(Node),
    /// Settings → Voice: show the mic level, and play it back if `hear` is on.
    Test { hear: bool },
}

/// Settings that can change while the engine runs.
#[derive(Clone, Debug)]
pub struct Live {
    pub cleanup: Cleanup,
    /// Only count as talking when it sounds like a voice.
    pub speech_check: bool,
    pub sensitivity: Option<f32>,
    pub volumes: HashMap<String, f32>,
    /// People you muted for yourself.
    pub muted_people: HashSet<String>,
    pub muted: bool,
    pub deafened: bool,
}

/// Sent to the UI about 10 times a second.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Levels {
    /// Your mic loudness after cleanup, in dB.
    pub mic_db: f32,
    /// Whether you count as talking right now.
    pub talking: bool,
    /// The level that counts as talking (set, or worked out automatically).
    pub threshold_db: f32,
    /// The background level between words.
    pub floor_db: f32,
    /// How much of your mic is speech (local SNR in dB), when the speech
    /// check or Strong noise suppression is on.
    pub speech_db: Option<f32>,
    /// Who else is talking.
    pub speaking: Vec<String>,
    /// Why there's no sound, if something went wrong.
    pub problem: Option<String>,
}

pub struct Engine {
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(
        mode: Mode,
        input: Option<String>,
        output: Option<String>,
        live: Live,
        on_levels: impl Fn(Levels) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(Mutex::new(live));
        let thread = {
            let (stop, live) = (stop.clone(), live.clone());
            std::thread::Builder::new()
                .name("wired-voice".into())
                .spawn(move || run(mode, input, output, live, stop, on_levels))
                .ok()
        };
        Self { stop, live, thread }
    }

    pub fn update(&self, change: impl FnOnce(&mut Live)) {
        if let Ok(mut live) = self.live.lock() {
            change(&mut live);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Keep at most this much audio waiting for the speakers (60 ms); more means
/// the clocks drifted and we'd slowly add delay.
const MAX_PLAYBACK_QUEUE: usize = BLOCK * 6;

struct Friend {
    jitter: Jitter,
    /// The 20 ms decoded last, played as two 10 ms halves.
    decoded: Vec<f32>,
    has_audio: bool,
}

fn run(
    mode: Mode,
    input: Option<String>,
    output: Option<String>,
    live: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
    on_levels: impl Fn(Levels),
) {
    let mic: Queue = Default::default();
    let speakers: Queue = Default::default();
    let mut problem = None;

    let _mic_stream = match devices::open_input(input.as_deref(), mic.clone()) {
        Ok((s, _)) => Some(s),
        Err(e) => {
            problem = Some(e.to_string());
            None
        }
    };
    let _speaker_stream = match devices::open_output(output.as_deref(), speakers.clone()) {
        Ok((s, _)) => Some(s),
        Err(e) => {
            problem.get_or_insert(e.to_string());
            None
        }
    };
    let have_mic = _mic_stream.is_some();

    let mut settings = live
        .lock()
        .map(|l| l.clone())
        .unwrap_or_else(|e| e.into_inner().clone());
    let mut cleaner = Cleaner::new(settings.cleanup, settings.speech_check);
    let mut activity = VoiceActivity::default();
    activity.threshold_db = settings.sensitivity;
    let Ok(mut encoder) = Encoder::new() else {
        return;
    };

    let node = match &mode {
        Mode::Call(node) => Some(node.clone()),
        Mode::Test { .. } => None,
    };
    let hear_yourself = matches!(mode, Mode::Test { hear: true });
    let mut incoming: Option<mpsc::Receiver<VoicePacket>> =
        node.as_ref().map(|n| n.voice_packets());
    let mut friends: HashMap<String, Friend> = HashMap::new();

    let mut block = vec![0.0f32; BLOCK];
    let mut outgoing = Vec::with_capacity(PACKET);
    let mut outgoing_talking = false;
    let mut was_talking = false;
    let mut previous: Option<Vec<u8>> = None;
    let mut last_speech: Option<f32> = None;
    let mut half = 0usize;
    let mut play = vec![0.0f32; BLOCK];
    let mut last_levels = Instant::now();
    let mut level_peak = -100.0f32;
    let mut talking_seen = false;
    let mut clock = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        // 1. Wait for the next 10 ms of mic audio. If the mic is missing or
        //    stalls (unplugged, a Bluetooth hiccup), keep time ourselves so
        //    you can still hear everyone.
        let mut from_mic = false;
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if have_mic
                && let Ok(mut q) = mic.lock()
                && q.len() >= BLOCK
            {
                for (b, s) in block.iter_mut().zip(q.drain(..BLOCK)) {
                    *b = s;
                }
                from_mic = true;
                break;
            }
            let late = if have_mic {
                Duration::from_millis(40)
            } else {
                Duration::from_millis(10)
            };
            if clock.elapsed() >= late {
                block.fill(0.0);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        clock = if from_mic {
            Instant::now()
        } else {
            (clock + Duration::from_millis(10)).max(Instant::now() - Duration::from_millis(50))
        };

        // Pick up setting changes.
        if let Ok(l) = live.lock()
            && (l.cleanup != settings.cleanup
                || l.speech_check != settings.speech_check
                || l.sensitivity != settings.sensitivity
                || l.volumes != settings.volumes
                || l.muted_people != settings.muted_people
                || l.muted != settings.muted
                || l.deafened != settings.deafened)
        {
            if l.cleanup != settings.cleanup || l.speech_check != settings.speech_check {
                cleaner.configure(l.cleanup, l.speech_check);
            }
            activity.threshold_db = l.sensitivity;
            settings = l.clone();
        }

        // 2. Everyone else: collect packets, play the next 10 ms.
        if let Some(rx) = &mut incoming {
            loop {
                match rx.try_recv() {
                    Ok(p) => {
                        let Some((seq, opus)) = unpack(&p.data) else {
                            continue;
                        };
                        let friend = match friends.get_mut(&p.from) {
                            Some(f) => f,
                            None => {
                                let Ok(jitter) = Jitter::new() else { continue };
                                friends.entry(p.from.clone()).or_insert(Friend {
                                    jitter,
                                    decoded: vec![0.0; PACKET],
                                    has_audio: false,
                                })
                            }
                        };
                        friend.jitter.push(seq, opus);
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        incoming = None;
                        break;
                    }
                }
            }
        }
        play.fill(0.0);
        for (id, friend) in friends.iter_mut() {
            if half == 0 {
                friend.has_audio = friend.jitter.pull(&mut friend.decoded);
            }
            if friend.has_audio && !settings.deafened && !settings.muted_people.contains(id) {
                let volume = settings.volumes.get(id).copied().unwrap_or(1.0);
                mix_into(
                    &mut play,
                    &friend.decoded[half * BLOCK..(half + 1) * BLOCK],
                    volume,
                );
            }
        }

        // 3. Clean your mic, decide if you're talking.
        cleaner.played(&play);
        let speech = if from_mic {
            cleaner.capture(&mut block)
        } else {
            None
        };
        if speech.is_some() {
            last_speech = speech;
        }
        let db = level_db(&block);
        let check = if settings.speech_check { speech } else { None };
        let talking = from_mic && activity.talking(db, check) && !settings.muted;
        level_peak = level_peak.max(db);
        talking_seen |= talking;

        if hear_yourself {
            mix_into(&mut play, &block, 1.0);
        }
        soft_clip(&mut play);
        if let Ok(mut q) = speakers.lock() {
            q.extend(play.iter().copied());
            let extra = q.len().saturating_sub(MAX_PLAYBACK_QUEUE);
            q.drain(..extra);
        }

        // 4. Every 20 ms, encode, and send it if you were talking. Encoding
        //    all the time keeps the codec warmed up and the numbering
        //    continuous, and lets us send the 20 ms just before you started
        //    (the speech check needs a moment to be sure).
        outgoing.extend_from_slice(&block);
        outgoing_talking |= talking;
        if outgoing.len() >= PACKET {
            if let Some(node) = &node
                && let Ok(packet) = encoder.encode(&outgoing)
            {
                if outgoing_talking {
                    if !was_talking && let Some(before) = previous.take() {
                        node.send_voice(before.into());
                    }
                    node.send_voice(packet.into());
                } else {
                    previous = Some(packet);
                }
            }
            was_talking = outgoing_talking;
            outgoing.clear();
            outgoing_talking = false;
        }
        half = (half + 1) % 2;

        // 5. Tell the UI who's talking.
        if last_levels.elapsed() >= Duration::from_millis(100) {
            last_levels = Instant::now();
            let speaking = friends
                .iter()
                .filter(|(_, f)| f.has_audio && f.jitter.level_db > -50.0)
                .map(|(id, _)| id.clone())
                .collect();
            on_levels(Levels {
                mic_db: level_peak,
                talking: talking_seen,
                threshold_db: activity.threshold(),
                floor_db: activity.floor(),
                speech_db: last_speech.take(),
                speaking,
                problem: problem.clone(),
            });
            level_peak = -100.0;
            talking_seen = false;
            // Left the channel some other way (it was deleted, the group was
            // wiped): stop.
            if let Some(node) = &node
                && node.voice_state().channel.is_none()
            {
                break;
            }
        }
    }
    on_levels(Levels::default());
}

#[cfg(test)]
mod tests {
    //! Sends speech through real (virtual) sound devices from one node to
    //! another. Skipped by default since it needs a sound server with four
    //! null sinks (toneout, aout, bout, quiet), e.g.
    //! `pactl load-module module-null-sink sink_name=toneout`, then:
    //!
    //! ```sh
    //! TALK=speech.wav HEARD=/tmp/heard.raw A_MIC="Monitor of ToneOut" A_OUT=AOut \
    //!   B_MIC="Monitor of Quiet" B_OUT=BOut cargo test a_voice_goes -- --ignored
    //! ```
    use super::*;
    use std::time::Duration;
    use wired_core::{Network, Options};

    async fn open(dir: &std::path::Path) -> Node {
        Node::open(
            dir,
            Options {
                network: Network::LocalOnly,
                redial_every: Duration::from_millis(150),
            },
        )
        .await
        .unwrap()
    }

    async fn until(what: &str, check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for: {what}");
    }

    fn live() -> Live {
        Live {
            cleanup: Cleanup::default(),
            speech_check: true,
            sensitivity: None,
            volumes: HashMap::new(),
            muted_people: HashSet::new(),
            muted: false,
            deafened: false,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn a_voice_goes_from_one_computer_to_the_other() {
        println!("devices: {:?}", devices::list());
        let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let a = open(da.path()).await;
        a.create_group("friends", "ana").unwrap();
        let invite = a.create_invite(24).await.unwrap();
        let b = open(db.path()).await;
        b.join(&invite, "kei").unwrap();
        until("joined", || b.channels().iter().any(|c| c.voice)).await;
        until("a sees b", || {
            a.members().iter().any(|m| m.online && m.name == "kei")
        })
        .await;
        let voice = a.channels().into_iter().find(|c| c.voice).unwrap().id;
        a.voice_join(&voice).unwrap();
        b.voice_join(&voice).unwrap();
        until("both in voice", || {
            a.voice_state().members.len() == 2 && b.voice_state().members.len() == 2
        })
        .await;

        let heard = Arc::new(Mutex::new(Vec::<Levels>::new()));
        let log = heard.clone();
        let _ea = Engine::start(
            Mode::Call(a.clone()),
            Some(std::env::var("A_MIC").unwrap()),
            Some(std::env::var("A_OUT").unwrap()),
            live(),
            |_| {},
        );
        let _eb = Engine::start(
            Mode::Call(b.clone()),
            Some(std::env::var("B_MIC").unwrap()),
            Some(std::env::var("B_OUT").unwrap()),
            live(),
            move |l| log.lock().unwrap().push(l),
        );
        // Let the streams settle, then "talk" into A's mic and record B's speakers.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut rec = std::process::Command::new("parecord")
            .args([
                "-d",
                "bout.monitor",
                "--rate=48000",
                "--channels=1",
                "--format=s16le",
                "--raw",
            ])
            .arg(std::env::var("HEARD").unwrap())
            .spawn()
            .unwrap();
        let mut talk = std::process::Command::new("paplay")
            .args(["-d", "toneout"])
            .arg(std::env::var("TALK").unwrap())
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_secs(
            std::env::var("SECONDS_RUN")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(6),
        ))
        .await;
        let _ = talk.kill();
        let _ = rec.kill();
        let _ = (talk.wait(), rec.wait());
        let levels = heard.lock().unwrap();
        let problems: Vec<_> = levels.iter().filter_map(|l| l.problem.clone()).collect();
        assert!(problems.is_empty(), "{problems:?}");
        let speaking = levels
            .iter()
            .filter(|l| l.speaking.contains(&a.id().to_string()))
            .count();
        println!("b saw a speaking in {speaking} of {} updates", levels.len());
        assert!(speaking > 5);
    }
}
