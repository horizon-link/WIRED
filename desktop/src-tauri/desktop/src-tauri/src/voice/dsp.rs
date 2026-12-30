//! The sound itself: cleaning up the microphone, compressing with Opus,
//! smoothing out network hiccups, and mixing friends together. No devices
//! here, so all of it can be tested with made-up audio.
//!
//! Everything runs at 48 kHz mono, in 10 ms blocks (480 samples). Opus packets
//! carry 20 ms (two blocks).

use std::collections::BTreeMap;

pub const RATE: u32 = 48_000;
/// One processing block: 10 ms.
pub const BLOCK: usize = 480;
/// One Opus packet: 20 ms.
pub const PACKET: usize = 960;

/// What to do to the microphone before sending it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Cleanup {
    /// Remove our own playback that leaks back into the mic.
    pub echo: bool,
    /// Remove background noise.
    pub noise: bool,
    /// With `noise`: DeepFilterNet instead of WebRTC/RNNoise. Also removes
    /// sudden and changing noise; costs more CPU and adds 30 ms.
    pub strong: bool,
    /// Even out quiet and loud microphones.
    pub auto_volume: bool,
}

impl Default for Cleanup {
    fn default() -> Self {
        Self {
            echo: true,
            noise: true,
            strong: false,
            auto_volume: true,
        }
    }
}

/// Is echo cancellation built into this copy of WIRED?
pub const HAS_ECHO_CANCELLATION: bool = cfg!(feature = "echo");

/// Without WebRTC: how quiet the gaps between words get (-12 dB), and how
/// long to stay open after a voiced sound (200 ms).
const GATE_FLOOR: f32 = 0.25;
const GATE_HOLD_BLOCKS: u32 = 20;

/// Strong noise suppression removes at most this much (dB). Without a limit
/// it also eats into the voice; 25 dB scored best in our tests.
const STRONG_LIMIT_DB: f32 = 25.0;

/// Cleans up 10 ms blocks of microphone audio.
///
/// - Standard: WebRTC does echo cancellation, noise suppression and
///   automatic volume in one go (RNNoise for the noise in builds without
///   WebRTC).
/// - Strong: echo cancellation, then DeepFilterNet, then automatic volume, so
///   the volume isn't raised on the noise.
///
/// It can also estimate how much of a block is speech (DeepFilterNet's local
/// SNR, in dB), so sounds that aren't speech don't count as talking.
/// Anything switched off costs nothing.
pub struct Cleaner {
    settings: Cleanup,
    speech_check: bool,
    #[cfg(feature = "echo")]
    webrtc: Option<webrtc_audio_processing::Processor>,
    /// Automatic volume after DeepFilterNet (Strong only).
    #[cfg(feature = "echo")]
    webrtc_gain: Option<webrtc_audio_processing::Processor>,
    rnnoise: Option<Box<nnnoiseless::DenoiseState<'static>>>,
    deep: Option<Deep>,
    gate: f32,
    gate_hold: u32,
    scratch: Vec<f32>,
}

/// DeepFilterNet, either cleaning (Strong) or only listening for speech.
struct Deep {
    model: deep_filter_rt::tract::DfTract,
    cleaning: bool,
    input: ndarray::Array2<f32>,
    output: ndarray::Array2<f32>,
}

impl Deep {
    fn new(cleaning: bool) -> Option<Self> {
        let mut model = deep_filter_rt::tract::DfTract::new(
            deep_filter_rt::tract::DfParams::default(),
            &deep_filter_rt::tract::RuntimeParams::default(),
        )
        .ok()?;
        model.set_atten_lim(STRONG_LIMIT_DB);
        Some(Self {
            model,
            cleaning,
            input: ndarray::Array2::zeros((1, BLOCK)),
            output: ndarray::Array2::zeros((1, BLOCK)),
        })
    }

    /// Returns the speech estimate; cleans `block` in place when cleaning.
    fn run(&mut self, block: &mut [f32]) -> Option<f32> {
        self.input.as_slice_mut()?.copy_from_slice(block);
        if self.cleaning {
            let snr = self
                .model
                .process(self.input.view(), self.output.view_mut())
                .ok()?;
            block.copy_from_slice(self.output.as_slice()?);
            Some(snr)
        } else {
            self.model.analyze(self.input.view()).ok()
        }
    }
}

impl Cleaner {
    pub fn new(settings: Cleanup, speech_check: bool) -> Self {
        let mut cleaner = Self {
            settings,
            speech_check,
            #[cfg(feature = "echo")]
            webrtc: None,
            #[cfg(feature = "echo")]
            webrtc_gain: None,
            rnnoise: None,
            deep: None,
            gate: 1.0,
            gate_hold: 0,
            scratch: vec![0.0; BLOCK],
        };
        cleaner.configure(settings, speech_check);
        cleaner
    }

    pub fn configure(&mut self, settings: Cleanup, speech_check: bool) {
        self.settings = settings;
        self.speech_check = speech_check;
        let strong = settings.noise && settings.strong;

        // DeepFilterNet: cleaning for Strong, listening for the speech check.
        // A model in the wrong role is rebuilt (its state is one or the other).
        let want_deep = strong || speech_check;
        if !want_deep {
            self.deep = None;
        } else if self.deep.as_ref().is_none_or(|d| d.cleaning != strong) {
            self.deep = Deep::new(strong);
        }

        #[cfg(feature = "echo")]
        {
            use webrtc_audio_processing::config::{
                Config, EchoCanceller, GainController, GainController2, HighPassFilter,
                NoiseSuppression,
            };
            let gain = || {
                GainController::GainController2(GainController2 {
                    adaptive_digital: Some(Default::default()),
                    ..Default::default()
                })
            };
            let main_gain = settings.auto_volume && !strong;
            let any = settings.echo || (settings.noise && !strong) || main_gain || strong;
            if !any {
                self.webrtc = None;
            } else {
                if self.webrtc.is_none() {
                    self.webrtc = webrtc_audio_processing::Processor::new(RATE).ok();
                }
                if let Some(p) = &self.webrtc {
                    p.set_config(Config {
                        high_pass_filter: Some(HighPassFilter::default()),
                        echo_canceller: settings.echo.then(EchoCanceller::default),
                        noise_suppression: (settings.noise && !strong)
                            .then(NoiseSuppression::default),
                        gain_controller: main_gain.then(gain),
                        ..Default::default()
                    });
                }
            }
            if strong && settings.auto_volume {
                if self.webrtc_gain.is_none() {
                    self.webrtc_gain = webrtc_audio_processing::Processor::new(RATE).ok();
                }
                if let Some(p) = &self.webrtc_gain {
                    p.set_config(Config {
                        gain_controller: Some(gain()),
                        ..Default::default()
                    });
                }
            } else {
                self.webrtc_gain = None;
            }
            self.rnnoise = None;
        }
        #[cfg(not(feature = "echo"))]
        {
            self.rnnoise = (settings.noise && !strong).then(|| {
                self.rnnoise
                    .take()
                    .unwrap_or_else(nnnoiseless::DenoiseState::new)
            });
        }
    }

    /// The 10 ms we're about to play. The echo canceller needs it to know what
    /// to remove from the mic.
    pub fn played(&mut self, block: &[f32]) {
        #[cfg(feature = "echo")]
        if self.settings.echo
            && let Some(p) = &self.webrtc
        {
            let _ = p.analyze_render_frame([block]);
        }
        let _ = block;
    }

    /// Cleans 10 ms of microphone audio in place. Returns how much of it is
    /// speech (local SNR in dB) when the speech check or Strong is on.
    pub fn capture(&mut self, block: &mut [f32]) -> Option<f32> {
        debug_assert_eq!(block.len(), BLOCK);
        #[cfg(feature = "echo")]
        if let Some(p) = &self.webrtc {
            let _ = p.process_capture_frame([&mut *block]);
        }
        if let Some(rnnoise) = &mut self.rnnoise {
            // RNNoise works on 16-bit-sized values.
            for (s, x) in self.scratch.iter_mut().zip(block.iter()) {
                *s = x * 32768.0;
            }
            let voice = rnnoise.process_frame(block, &self.scratch);
            // RNNoise also says how sure it is that this is a voice. Between
            // words, turn the leftover noise down further; stay open for a
            // moment after the last voiced sound so word endings aren't cut.
            if voice > 0.5 {
                self.gate_hold = GATE_HOLD_BLOCKS;
            } else {
                self.gate_hold = self.gate_hold.saturating_sub(1);
            }
            let target = if self.gate_hold > 0 { 1.0 } else { GATE_FLOOR };
            let start = self.gate;
            // Open at once, close over about 100 ms.
            self.gate = if target > start {
                target
            } else {
                (start - 0.08).max(target)
            };
            let n = block.len() as f32;
            for (i, x) in block.iter_mut().enumerate() {
                let g = start + (self.gate - start) * i as f32 / n;
                *x = *x / 32768.0 * g;
            }
        }
        let speech = self.deep.as_mut().and_then(|d| d.run(block));
        #[cfg(feature = "echo")]
        if let Some(p) = &self.webrtc_gain {
            let _ = p.process_capture_frame([&mut *block]);
        }
        speech
    }
}

// --- levels and voice activity -----------------------------------------------------

/// Loudness of a block in dBFS (0 is the loudest possible, -100 is silence).
pub fn level_db(block: &[f32]) -> f32 {
    let power = block.iter().map(|x| x * x).sum::<f32>() / block.len().max(1) as f32;
    (10.0 * power.max(1e-10).log10()).max(-100.0)
}

/// Decides when you're talking, so silence isn't sent. Follows the room's
/// background level by itself, or uses a fixed threshold if one is set.
pub struct VoiceActivity {
    floor_db: f32,
    hangover: u32,
    /// Fixed threshold in dBFS, or `None` for automatic.
    pub threshold_db: Option<f32>,
}

/// Keep sending this many blocks (300 ms) after you stop, so words don't get cut.
const HANGOVER_BLOCKS: u32 = 30;
/// With the speech check, a block only counts as talking if DeepFilterNet
/// estimates at least this much speech over noise (dB). In tests, keyboard,
/// birds and traffic alone never went above -5 dB; speech was above 0 dB in
/// most blocks, and the 300 ms hold covers the rest.
pub const SPEECH_SNR_DB: f32 = 0.0;
/// Automatic threshold: this far above the background level, within limits.
const AUTO_MARGIN_DB: f32 = 12.0;
const AUTO_MIN_DB: f32 = -58.0;
const AUTO_MAX_DB: f32 = -30.0;

impl Default for VoiceActivity {
    fn default() -> Self {
        Self {
            floor_db: -60.0,
            hangover: 0,
            threshold_db: None,
        }
    }
}

impl VoiceActivity {
    /// `speech` is the speech estimate from [`Cleaner::capture`], if the
    /// speech check is on.
    pub fn talking(&mut self, db: f32, speech: Option<f32>) -> bool {
        // The floor drops quickly and rises slowly, so it tracks the quiet
        // between words rather than the words.
        if db < self.floor_db {
            self.floor_db = db;
        } else {
            self.floor_db += 0.02 * (db - self.floor_db).min(3.0);
        }
        if db > self.threshold() && speech.is_none_or(|s| s > SPEECH_SNR_DB) {
            self.hangover = HANGOVER_BLOCKS;
        } else if self.hangover > 0 {
            self.hangover -= 1;
        }
        self.hangover > 0
    }

    /// The level that counts as talking right now, in dBFS.
    pub fn threshold(&self) -> f32 {
        self.threshold_db
            .unwrap_or_else(|| (self.floor_db + AUTO_MARGIN_DB).clamp(AUTO_MIN_DB, AUTO_MAX_DB))
    }

    /// The background level it measured, in dBFS.
    pub fn floor(&self) -> f32 {
        self.floor_db
    }
}

// --- Opus ----------------------------------------------------------------------------

/// Packet layout: 2 bytes sequence number, then the Opus data.
pub fn packet(seq: u16, opus: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + opus.len());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(opus);
    out
}

pub fn unpack(data: &[u8]) -> Option<(u16, &[u8])> {
    (data.len() > 2).then(|| (u16::from_be_bytes([data[0], data[1]]), &data[2..]))
}

pub struct Encoder {
    opus: opus::Encoder,
    seq: u16,
    out: Vec<u8>,
}

impl Encoder {
    pub fn new() -> anyhow::Result<Self> {
        let mut opus = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)?;
        opus.set_bitrate(opus::Bitrate::Bits(40_000))?;
        // Extra data in each packet to rebuild a lost one, tuned for some loss.
        opus.set_inband_fec(true)?;
        opus.set_packet_loss_perc(10)?;
        Ok(Self {
            opus,
            seq: 0,
            out: vec![0; 1000],
        })
    }

    /// Encodes 20 ms into a packet ready to send.
    pub fn encode(&mut self, samples: &[f32]) -> anyhow::Result<Vec<u8>> {
        debug_assert_eq!(samples.len(), PACKET);
        let n = self.opus.encode_float(samples, &mut self.out)?;
        self.seq = self.seq.wrapping_add(1);
        Ok(packet(self.seq, &self.out[..n]))
    }
}

/// Encodes the sound of a shared app: music quality, in stereo.
pub struct SharedEncoder {
    opus: opus::Encoder,
    seq: u16,
    out: Vec<u8>,
    silence: super::apps::Silence,
}

impl SharedEncoder {
    pub fn new() -> anyhow::Result<Self> {
        let mut opus = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio)?;
        opus.set_bitrate(opus::Bitrate::Bits(160_000))?;
        opus.set_packet_loss_perc(5)?;
        Ok(Self {
            opus,
            seq: 0,
            out: vec![0; 1100],
            silence: Default::default(),
        })
    }

    /// Encodes 20 ms. Nothing while it's been silent for a while (paused).
    pub fn encode(&mut self, samples: &[f32]) -> Option<(u16, Vec<u8>)> {
        debug_assert_eq!(samples.len(), PACKET * 2);
        self.seq = self.seq.wrapping_add(1);
        let n = self.opus.encode_float(samples, &mut self.out).ok()?;
        let send = self.silence.check(samples);
        send.then(|| (self.seq, self.out[..n].to_vec()))
    }
}

// --- one friend's incoming audio --------------------------------------------------------

/// Holds a friend's packets briefly so they can be played evenly even though
/// the network delivers them unevenly, and fills in lost ones.
pub struct Jitter {
    decoder: opus::Decoder,
    packets: BTreeMap<u16, Vec<u8>>,
    next: Option<u16>,
    /// Packets to collect before starting a stretch of talking.
    depth: usize,
    /// More than this many waiting is too much delay.
    most: usize,
    channels: usize,
    /// Packets that weren't there when needed, in a row.
    missing: u32,
    /// Loudness of the last played 20 ms, for the "speaking" glow.
    pub level_db: f32,
}

/// Start playing once this many packets (60 ms) are waiting.
const START_DEPTH: usize = 3;
const MOST: usize = 8;
/// Music isn't a conversation: 120 ms, so a bad network doesn't cut it.
const SHARED_DEPTH: usize = 6;
const SHARED_MOST: usize = 14;
/// A screen's sound has to stay with its picture: 80 ms.
const SCREEN_DEPTH: usize = 4;
const SCREEN_MOST: usize = 10;
/// After this many missing packets in a row, they stopped talking.
const GIVE_UP: u32 = 10;

impl Jitter {
    pub fn new() -> anyhow::Result<Self> {
        Self::with(opus::Channels::Mono, START_DEPTH, MOST)
    }

    /// For the sound of a shared app.
    pub fn shared() -> anyhow::Result<Self> {
        Self::with(opus::Channels::Stereo, SHARED_DEPTH, SHARED_MOST)
    }

    /// For the sound of a shared screen.
    pub fn screen() -> anyhow::Result<Self> {
        Self::with(opus::Channels::Stereo, SCREEN_DEPTH, SCREEN_MOST)
    }

    fn with(channels: opus::Channels, depth: usize, most: usize) -> anyhow::Result<Self> {
        Ok(Self {
            decoder: opus::Decoder::new(RATE, channels)?,
            packets: BTreeMap::new(),
            next: None,
            depth,
            most,
            channels: channels as usize,
            missing: 0,
            level_db: -100.0,
        })
    }

    pub fn push(&mut self, seq: u16, opus: &[u8]) {
        // Too late to play: drop it.
        if let Some(next) = self.next
            && seq.wrapping_sub(next) > u16::MAX / 2
        {
            return;
        }
        if self.packets.len() < 50 {
            self.packets.insert(seq, opus.to_vec());
        }
    }

    fn oldest(&self) -> Option<u16> {
        // Sequence numbers wrap; pick the one that comes first.
        let first = *self.packets.keys().next()?;
        let last = *self.packets.keys().next_back()?;
        Some(if last.wrapping_sub(first) > u16::MAX / 2 {
            *self
                .packets
                .keys()
                .find(|&&s| s > u16::MAX / 2)
                .unwrap_or(&first)
        } else {
            first
        })
    }

    /// The next 20 ms to play, or `None` if they're quiet.
    pub fn pull(&mut self, out: &mut [f32]) -> bool {
        debug_assert_eq!(out.len(), PACKET * self.channels);
        let next = match self.next {
            Some(n) => n,
            None => {
                if self.packets.len() < self.depth {
                    return false;
                }
                let Some(first) = self.oldest() else {
                    return false;
                };
                first
            }
        };
        // A new stretch of talking started (their numbering jumps ahead):
        // go straight to it instead of filling in the gap.
        let mut next = next;
        if !self.packets.contains_key(&next)
            && let Some(oldest) = self.oldest()
            && (4..u16::MAX / 2).contains(&oldest.wrapping_sub(next))
        {
            next = oldest;
            self.missing = 0;
        }
        let played = if let Some(data) = self.packets.remove(&next) {
            self.missing = 0;
            self.decoder.decode_float(&data, out, false).is_ok()
        } else if self.packets.is_empty() && self.next.is_some() && self.missing >= GIVE_UP {
            // They stopped talking. Wait for the next stretch.
            self.next = None;
            self.level_db = -100.0;
            return false;
        } else {
            self.missing += 1;
            // Rebuild the lost packet from the next one's spare data if it's
            // here, otherwise let Opus smooth over the gap.
            let following = self.packets.get(&next.wrapping_add(1));
            match following {
                Some(data) => self.decoder.decode_float(data, out, true).is_ok(),
                None => self.decoder.decode_float(&[], out, false).is_ok(),
            }
        };
        self.next = Some(next.wrapping_add(1));
        // If too much piled up (their clock runs fast, or a burst arrived),
        // skip ahead so the delay doesn't grow.
        while self.packets.len() > self.most {
            if let Some(old) = self.oldest() {
                self.packets.remove(&old);
                self.next = self.oldest();
            }
        }
        if !played {
            out.fill(0.0);
        }
        self.level_db = level_db(out);
        true
    }
}

/// Adds friends' audio together, with each one's volume, without harsh clipping.
pub fn mix_into(out: &mut [f32], add: &[f32], volume: f32) {
    for (o, a) in out.iter_mut().zip(add) {
        *o += a * volume;
    }
}

/// The same for a stereo output: a voice comes from the middle.
pub fn mix_voice_into(out: &mut [f32], voice: &[f32], volume: f32) {
    for (o, v) in out.as_chunks_mut::<2>().0.iter_mut().zip(voice) {
        o[0] += v * volume;
        o[1] += v * volume;
    }
}

/// Stereo to mono.
pub fn to_mono(stereo: &[f32], out: &mut [f32]) {
    for (o, s) in out.iter_mut().zip(stereo.as_chunks::<2>().0) {
        *o = (s[0] + s[1]) / 2.0;
    }
}

pub fn soft_clip(samples: &mut [f32]) {
    for s in samples {
        if s.abs() > 0.9 {
            *s = s.signum() * (0.9 + 0.1 * ((s.abs() - 0.9) * 10.0).tanh());
        }
    }
}

// --- sample rate conversion ---------------------------------------------------------------

/// Converts between a device's sample rate and 48 kHz, as a stream. Linear
/// interpolation: fine for voice, and most devices already run at 48 kHz.
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            step: from as f64 / to as f64,
            pos: 0.0,
            last: 0.0,
        }
    }

    pub fn is_identity(&self) -> bool {
        (self.step - 1.0).abs() < 1e-9
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.is_identity() {
            out.extend_from_slice(input);
            return;
        }
        // `pos` is measured from `last` (the sample before `input[0]`).
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.last } else { input[i - 1] };
            let b = input[i];
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(&l) = input.last() {
            self.last = l;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(freq: f32, len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (TAU * freq * i as f32 / RATE as f32).sin())
            .collect()
    }

    /// Speech-like noise: random, but shaped like a voice's frequencies.
    fn babble(len: usize, seed: u32, amp: f32) -> Vec<f32> {
        let mut x = seed.max(1);
        let mut low = 0.0f32;
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let white = (x as f32 / u32::MAX as f32) * 2.0 - 1.0;
            low += 0.2 * (white - low);
            // syllables: loudness rises and falls a few times a second
            let envelope = 0.5 + 0.5 * (TAU * 3.0 * i as f32 / RATE as f32).sin().abs();
            out.push(amp * low * envelope);
        }
        out
    }

    /// Steady noise like a fan or a PC's cooling: no rhythm, mostly low pitched.
    fn fan(len: usize, amp: f32) -> Vec<f32> {
        fan_from(len, amp, 7)
    }

    fn fan_from(len: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut x = seed;
        let mut low = 0.0f32;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let white = (x as f32 / u32::MAX as f32) * 2.0 - 1.0;
                low += 0.1 * (white - low);
                amp * low
            })
            .collect()
    }

    fn correlation(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        dot / (na * nb).max(1e-9)
    }

    #[test]
    fn opus_round_trip_keeps_the_sound() {
        let input = tone(440.0, PACKET * 50, 0.3);
        let mut enc = Encoder::new().unwrap();
        let mut jitter = Jitter::new().unwrap();
        let mut output = Vec::new();
        let mut buf = vec![0.0; PACKET];
        for chunk in input.chunks(PACKET) {
            let p = enc.encode(chunk).unwrap();
            assert!(p.len() < 200, "about 100 bytes per 20 ms at 40 kbit/s");
            let (seq, data) = unpack(&p).unwrap();
            jitter.push(seq, data);
            if jitter.pull(&mut buf) {
                output.extend_from_slice(&buf);
            }
        }
        // Opus adds a few ms of delay; line the two up before comparing.
        let best = (0..2000)
            .map(|d| {
                correlation(
                    &input[PACKET * 10..PACKET * 30],
                    &output[PACKET * 10 - d..PACKET * 30 - d],
                )
            })
            .fold(0.0f32, f32::max);
        assert!(best > 0.9, "correlation {best}");
    }

    #[test]
    fn lost_and_shuffled_packets_still_play_smoothly() {
        let input = babble(PACKET * 100, 7, 0.3);
        let mut enc = Encoder::new().unwrap();
        let packets: Vec<Vec<u8>> = input
            .chunks(PACKET)
            .map(|c| enc.encode(c).unwrap())
            .collect();
        let mut jitter = Jitter::new().unwrap();
        let mut buf = vec![0.0; PACKET];
        let mut played = 0;
        // Deliver in pairs swapped, dropping every 7th: the network at its worst-ish.
        let mut order: Vec<usize> = (0..packets.len()).collect();
        for pair in order.chunks_mut(2) {
            pair.reverse();
        }
        for (n, &i) in order.iter().enumerate() {
            if i % 7 != 3 {
                let (seq, data) = unpack(&packets[i]).unwrap();
                jitter.push(seq, data);
            }
            if n >= 3 && jitter.pull(&mut buf) {
                played += 1;
                assert!(buf.iter().all(|x| x.is_finite() && x.abs() <= 1.5));
            }
        }
        assert!(played >= 95, "played {played} of 100 blocks");
    }

    #[test]
    fn silence_ends_a_stretch_and_the_next_one_starts_cleanly() {
        let mut enc = Encoder::new().unwrap();
        let mut jitter = Jitter::new().unwrap();
        let mut buf = vec![0.0; PACKET];
        for c in tone(300.0, PACKET * 10, 0.2).chunks(PACKET) {
            let p = enc.encode(c).unwrap();
            let (s, d) = unpack(&p).unwrap();
            jitter.push(s, d);
            jitter.pull(&mut buf);
        }
        // nothing arrives for a while
        let mut quiet = false;
        for _ in 0..20 {
            if !jitter.pull(&mut buf) {
                quiet = true;
            }
        }
        assert!(quiet, "notices they stopped");
        // The sender kept encoding during the pause without sending.
        for c in tone(300.0, PACKET * 30, 0.0).chunks(PACKET) {
            enc.encode(c).unwrap();
        }
        let mut resumed = 0;
        for c in tone(300.0, PACKET * 10, 0.2).chunks(PACKET) {
            let p = enc.encode(c).unwrap();
            let (s, d) = unpack(&p).unwrap();
            jitter.push(s, d);
            if jitter.pull(&mut buf) {
                resumed += 1;
            }
        }
        assert!(resumed >= 7, "resumed {resumed}");
    }

    #[test]
    fn voice_activity_ignores_steady_noise() {
        let mut vad = VoiceActivity::default();
        let hum = babble(BLOCK * 300, 3, 0.003); // a fan
        let mut talking_during_hum = 0;
        for b in hum.chunks(BLOCK) {
            if vad.talking(level_db(b), None) {
                talking_during_hum += 1;
            }
        }
        assert!(
            talking_during_hum < 40,
            "{talking_during_hum} blocks of fan counted as talking"
        );
        let voice = babble(BLOCK * 50, 9, 0.3);
        let talking = voice
            .chunks(BLOCK)
            .filter(|b| vad.talking(level_db(b), None))
            .count();
        assert!(talking > 45);
    }

    #[test]
    fn resampling_keeps_the_pitch() {
        let input: Vec<f32> = (0..44_100)
            .map(|i| (TAU * 1000.0 * i as f32 / 44_100.0).sin())
            .collect();
        let mut r = Resampler::new(44_100, RATE);
        let mut out = Vec::new();
        for c in input.chunks(441) {
            r.process(c, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() < 3, "{}", out.len());
        let reference = tone(1000.0, 48_000, 1.0);
        assert!(correlation(&out[1000..40_000], &reference[1000..40_000]) > 0.98);
    }

    #[test]
    fn shared_sound_keeps_left_and_right_apart() {
        let (left, right) = (
            tone(440.0, PACKET * 40, 0.4),
            tone(1000.0, PACKET * 40, 0.4),
        );
        let both: Vec<f32> = left
            .iter()
            .zip(&right)
            .flat_map(|(l, r)| [*l, *r])
            .collect();
        let mut encoder = SharedEncoder::new().unwrap();
        let mut jitter = Jitter::shared().unwrap();
        let mut heard = Vec::new();
        let mut out = vec![0.0; PACKET * 2];
        for (i, chunk) in both.chunks(PACKET * 2).enumerate() {
            let (seq, opus) = encoder.encode(chunk).unwrap();
            assert!(opus.len() < 1000, "{} bytes", opus.len());
            // Now and then one gets lost.
            if i != 20 {
                jitter.push(seq, &opus);
            }
            if jitter.pull(&mut out) {
                heard.extend_from_slice(&out);
            }
        }
        let side = |n: usize| -> Vec<f32> { heard.iter().skip(n).step_by(2).copied().collect() };
        let strength = |s: &[f32], hz: f32| {
            let part = |f: fn(f32) -> f32| -> f32 {
                let turn = |i: usize| f(TAU * hz * i as f32 / RATE as f32);
                s.iter().enumerate().map(|(i, x)| x * turn(i)).sum()
            };
            part(f32::cos).hypot(part(f32::sin)) * 2.0 / s.len() as f32
        };
        let (l, r) = (side(0), side(1));
        assert!(strength(&l, 440.0) > 0.3 && strength(&l, 1000.0) < 0.03);
        assert!(strength(&r, 1000.0) > 0.3 && strength(&r, 440.0) < 0.03);
    }

    #[test]
    fn mixing_never_clips_hard() {
        let mut out = vec![0.0; 100];
        mix_into(&mut out, &[0.8; 100], 1.0);
        mix_into(&mut out, &[0.8; 100], 1.0);
        soft_clip(&mut out);
        assert!(out.iter().all(|x| *x <= 1.0 && *x > 0.9));
    }

    /// A sung-ish vowel sound with syllables, like `talk.wav` in the device test.
    fn voice(len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let f0 = 150.0 + 30.0 * (TAU * 0.7 * t).sin();
                let env = (0.5 + 0.5 * (TAU * 4.0 * t).sin()).powi(2);
                (1..8)
                    .map(|k| (TAU * f0 * k as f32 * t).sin() / k as f32)
                    .sum::<f32>()
                    * amp
                    * env
            })
            .collect()
    }

    #[test]
    fn noise_suppression_quiets_a_fan_and_keeps_the_voice() {
        let mut cleaner = Cleaner::new(
            Cleanup {
                echo: false,
                noise: true,
                auto_volume: false,
                ..Default::default()
            },
            false,
        );
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        // Five seconds of fan to get used to it, then two measured.
        let fan = fan(BLOCK * 700, 0.06);
        let (mut before, mut after) = (0.0, 0.0);
        for (i, b) in fan.chunks(BLOCK).enumerate() {
            let mut block = b.to_vec();
            cleaner.capture(&mut block);
            if i >= 500 {
                before += power(b);
                after += power(&block);
            }
        }
        let reduction = 10.0 * (before / after.max(1e-12)).log10();
        assert!(reduction > 10.0, "fan only {reduction:.1} dB quieter");

        // Now someone talks over the fan: the voice should mostly survive.
        let talk = voice(BLOCK * 200, 0.1);
        let more_fan = fan_from(BLOCK * 200, 0.06, 99);
        let (mut voice_in, mut voice_out) = (0.0, 0.0);
        for (i, (v, f)) in talk.chunks(BLOCK).zip(more_fan.chunks(BLOCK)).enumerate() {
            let mut block: Vec<f32> = v.iter().zip(f).map(|(a, b)| a + b).collect();
            cleaner.capture(&mut block);
            if i >= 50 {
                voice_in += power(v);
                voice_out += power(&block);
            }
        }
        let lost = 10.0 * (voice_in / voice_out.max(1e-12)).log10();
        assert!(lost < 3.0, "the voice got {lost:.1} dB quieter");
    }

    /// Keyboard clicks: short bursts with a ring, about 8 a second.
    fn clicks(len: usize, amp: f32) -> Vec<f32> {
        let mut out = vec![0.0f32; len];
        let mut x = 99u32;
        let mut rand = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32
        };
        let mut pos = 0usize;
        while pos + 400 < len {
            for i in 0..300 {
                let env = (-(i as f32) / 40.0).exp();
                let ring = (TAU * 3200.0 * i as f32 / RATE as f32).sin();
                out[pos + i] += amp * env * ((rand() * 2.0 - 1.0) + 0.6 * ring);
            }
            pos += (RATE as f32 * (0.04 + 0.2 * rand())) as usize;
        }
        out
    }

    /// Birds: phrases of quick chirps sweeping between 2.5 and 6 kHz.
    fn birds(len: usize, amp: f32) -> Vec<f32> {
        let mut out = vec![0.0f32; len];
        let mut pos = RATE as usize / 4;
        let mut k = 0u32;
        while pos + RATE as usize / 5 < len {
            k += 1;
            let n = RATE as usize * (6 + (k % 9) as usize) / 100;
            let (f0, f1) = (
                2500.0 + 300.0 * (k % 5) as f32,
                6000.0 - 400.0 * (k % 7) as f32,
            );
            let mut phase = 0.0f32;
            for i in 0..n {
                let f = f0 + (f1 - f0) * i as f32 / n as f32;
                phase += TAU * f / RATE as f32;
                let env = (std::f32::consts::PI * i as f32 / n as f32).sin().powi(2);
                out[pos + i] += amp * env * phase.sin();
            }
            pos += n + RATE as usize * if k.is_multiple_of(5) { 80 } else { 5 } / 100;
        }
        out
    }

    /// How many blocks count as talking, after a second to settle.
    fn talking_blocks(sound: &[f32], cleanup: Cleanup, check: bool) -> usize {
        let mut cleaner = Cleaner::new(cleanup, check);
        let mut vad = VoiceActivity::default();
        let mut count = 0;
        for (i, b) in sound.chunks(BLOCK).enumerate() {
            let mut block = b.to_vec();
            let speech = cleaner.capture(&mut block);
            let talking = vad.talking(level_db(&block), if check { speech } else { None });
            if i >= 100 && talking {
                count += 1;
            }
        }
        count
    }

    #[test]
    fn the_speech_check_ignores_clicks_and_birds_but_not_a_voice() {
        let standard = Cleanup {
            echo: false,
            ..Default::default()
        };
        let len = BLOCK * 600;
        for (name, noise) in [("keyboard", clicks(len, 0.08)), ("birds", birds(len, 0.05))] {
            let without = talking_blocks(&noise, standard, false);
            let with = talking_blocks(&noise, standard, true);
            assert!(
                without > 100,
                "{name}: the test noise should be loud enough ({without})"
            );
            assert!(with < 10, "{name}: {with} blocks counted as talking");
        }
        let talk = voice(len, 0.1);
        let with = talking_blocks(&talk, standard, true);
        assert!(with > 400, "only {with} of 500 blocks of voice counted");
    }

    #[test]
    fn strong_noise_suppression_removes_clicks_and_keeps_the_voice() {
        let strong = Cleanup {
            echo: false,
            strong: true,
            auto_volume: false,
            ..Default::default()
        };
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let len = BLOCK * 400;
        let noise = clicks(len, 0.08);
        let mut cleaner = Cleaner::new(strong, false);
        let (mut before, mut after) = (0.0, 0.0);
        for (i, b) in noise.chunks(BLOCK).enumerate() {
            let mut block = b.to_vec();
            cleaner.capture(&mut block);
            if i >= 100 {
                before += power(b);
                after += power(&block);
            }
        }
        let removed = 10.0 * (before / after.max(1e-12)).log10();
        assert!(removed > 15.0, "clicks only {removed:.1} dB quieter");

        let talk = voice(len, 0.1);
        let mut cleaner = Cleaner::new(strong, false);
        let (mut voice_in, mut voice_out) = (0.0, 0.0);
        for (i, (v, n)) in talk.chunks(BLOCK).zip(noise.chunks(BLOCK)).enumerate() {
            let mut block: Vec<f32> = v.iter().zip(n).map(|(a, b)| a + b).collect();
            cleaner.capture(&mut block);
            if i >= 100 {
                voice_in += power(v);
                voice_out += power(&block);
            }
        }
        // This made-up voice is harder on the model than real speech (it was
        // trained on people), so the limit is loose. With synthesized speech
        // and the 25 dB limit, quality scored PESQ 3.6 without noise.
        let lost = 10.0 * (voice_in / voice_out.max(1e-12)).log10();
        assert!(lost < 6.0, "the voice got {lost:.1} dB quieter");
    }

    #[cfg(feature = "echo")]
    #[test]
    fn echo_cancellation_removes_our_own_playback() {
        // A friend talks through our speakers; the mic hears it 40 ms later,
        // quieter and a bit muffled. We say nothing.
        let mut cleaner = Cleaner::new(
            Cleanup {
                echo: true,
                noise: true,
                auto_volume: false,
                ..Default::default()
            },
            false,
        );
        let friend = babble(BLOCK * 1000, 5, 0.3);
        let delay = 40 * RATE as usize / 1000;
        let mut mic: Vec<f32> = vec![0.0; delay];
        mic.extend(friend.iter().map(|x| x * 0.5));
        let mut smoothed = 0.0;
        for x in mic.iter_mut() {
            smoothed += 0.6 * (*x - smoothed);
            *x = smoothed;
        }

        let (mut before, mut after) = (0.0, 0.0);
        for i in 0..1000 {
            let played = &friend[i * BLOCK..(i + 1) * BLOCK];
            cleaner.played(played);
            let mut block = mic[i * BLOCK..(i + 1) * BLOCK].to_vec();
            let original: f32 = block.iter().map(|x| x * x).sum();
            cleaner.capture(&mut block);
            if i >= 500 {
                before += original;
                after += block.iter().map(|x| x * x).sum::<f32>();
            }
        }
        let reduction = 10.0 * (before / after.max(1e-12)).log10();
        assert!(reduction > 20.0, "echo only {reduction:.1} dB quieter");
    }

    #[cfg(feature = "echo")]
    #[test]
    fn echo_cancellation_keeps_your_voice_when_both_talk() {
        let mut cleaner = Cleaner::new(
            Cleanup {
                echo: true,
                noise: false,
                auto_volume: false,
                ..Default::default()
            },
            false,
        );
        let friend = babble(BLOCK * 1000, 5, 0.3);
        let me = tone(220.0, BLOCK * 1000, 0.2);
        let delay = 40 * RATE as usize / 1000;
        let mut out = Vec::new();
        for i in 0..1000 {
            cleaner.played(&friend[i * BLOCK..(i + 1) * BLOCK]);
            let mut block: Vec<f32> = (0..BLOCK)
                .map(|j| {
                    let t = i * BLOCK + j;
                    let echo = if t >= delay {
                        friend[t - delay] * 0.5
                    } else {
                        0.0
                    };
                    // you only talk in the second half
                    echo + if i >= 600 { me[t] } else { 0.0 }
                })
                .collect();
            cleaner.capture(&mut block);
            out.extend(block);
        }
        let mine = &me[BLOCK * 700..BLOCK * 1000];
        let kept = (0..200)
            .map(|d| correlation(mine, &out[BLOCK * 700 - d..BLOCK * 1000 - d]))
            .fold(0.0f32, f32::max);
        assert!(kept > 0.8, "your voice correlation {kept}");
    }
}
