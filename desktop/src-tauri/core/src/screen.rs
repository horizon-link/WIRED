//! Sharing a screen in a call: how the video travels.
//!
//! The person sharing sends it straight to each friend who's watching, and to
//! nobody else. Every keyframe starts a new stream, so when a connection can't
//! keep up, the rest of the old one is dropped and the friend continues from
//! the next keyframe, instead of watching further and further behind.
//!
//! Nothing here touches the disk.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::sync::mpsc;

/// Larger than any sensible frame.
const MAX_VIDEO_FRAME: usize = 8 * 1024 * 1024;
/// A friend repeats that they're watching this often, with how far they got.
pub const WATCH_EVERY: Duration = Duration::from_millis(400);
/// Not heard from them for this long: they aren't watching anymore.
const WATCH_GONE: Duration = Duration::from_secs(8);
/// This far behind, they skip to the next keyframe.
const TOO_FAR_BEHIND: Duration = Duration::from_millis(1500);
const QUEUE: usize = 120;

/// One compressed picture.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// Counts up from 1.
    pub number: u64,
    /// A decoder can start here.
    pub key: bool,
    /// When it was captured, in microseconds since the share began.
    pub at: u64,
    pub data: Bytes,
}

/// How watching goes, for picking a bitrate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watching {
    pub viewers: usize,
    /// How old the last frame is that the slowest one got.
    pub behind: Duration,
    /// Someone has to skip ahead, or just started: make a keyframe.
    pub needs_key: bool,
}

/// A friend watching our screen.
pub struct Viewer {
    frames: mpsc::Sender<VideoFrame>,
    /// Skip what isn't sent yet.
    skip: Arc<AtomicBool>,
    waits_for_key: bool,
    /// Number and time of the frames sent and not confirmed yet.
    pending: std::collections::VecDeque<(u64, Instant)>,
    heard: Instant,
}

impl Viewer {
    pub fn start(conn: Connection) -> Self {
        let (frames, rx) = mpsc::channel(QUEUE);
        let skip = Arc::new(AtomicBool::new(false));
        tokio::spawn(send(conn, rx, skip.clone()));
        Self {
            frames,
            skip,
            waits_for_key: true,
            pending: Default::default(),
            heard: Instant::now(),
        }
    }

    /// They say they're still watching, and got everything up to `seen`.
    pub fn heard(&mut self, seen: u64) {
        self.heard = Instant::now();
        while self.pending.front().is_some_and(|(n, _)| *n <= seen) {
            self.pending.pop_front();
        }
    }

    pub fn is_gone(&self) -> bool {
        self.heard.elapsed() > WATCH_GONE || self.frames.is_closed()
    }

    pub fn behind(&self) -> Duration {
        let oldest = self.pending.front();
        oldest.map(|(_, at)| at.elapsed()).unwrap_or_default()
    }

    pub fn needs_key(&self) -> bool {
        self.waits_for_key
    }

    pub fn push(&mut self, frame: &VideoFrame) {
        if self.behind() > TOO_FAR_BEHIND {
            self.skip.store(true, Ordering::Relaxed);
            self.waits_for_key = true;
            self.pending.clear();
        }
        if self.waits_for_key && !frame.key {
            return;
        }
        match self.frames.try_send(frame.clone()) {
            Ok(()) => {
                self.waits_for_key = false;
                self.pending.push_back((frame.number, Instant::now()));
            }
            Err(_) => {
                self.skip.store(true, Ordering::Relaxed);
                self.waits_for_key = true;
                self.pending.clear();
            }
        }
    }
}

async fn send(conn: Connection, mut frames: mpsc::Receiver<VideoFrame>, skip: Arc<AtomicBool>) {
    let mut stream: Option<SendStream> = None;
    while let Some(frame) = frames.recv().await {
        if skip.load(Ordering::Relaxed) {
            if let Some(mut old) = stream.take() {
                let _ = old.reset(0u32.into());
            }
            // Everything up to the newest keyframe is from before the skip.
            if !frame.key {
                continue;
            }
            skip.store(false, Ordering::Relaxed);
        }
        if frame.key {
            if let Some(mut old) = stream.take() {
                let _ = old.finish();
            }
            stream = match conn.open_uni().await {
                Ok(s) => Some(s),
                Err(_) => return,
            };
        }
        let Some(out) = &mut stream else { continue };
        let mut head = [0u8; 21];
        head[..4].copy_from_slice(&(frame.data.len() as u32).to_be_bytes());
        head[4..12].copy_from_slice(&frame.number.to_be_bytes());
        head[12..20].copy_from_slice(&frame.at.to_be_bytes());
        head[20] = frame.key as u8;
        let written = async {
            out.write_all(&head).await?;
            out.write_all(&frame.data).await
        };
        // A connection that's stuck shouldn't hold this up forever either.
        let written = tokio::time::timeout(TOO_FAR_BEHIND * 2, written).await;
        if !matches!(written, Ok(Ok(()))) {
            if let Some(mut old) = stream.take() {
                let _ = old.reset(0u32.into());
            }
            skip.store(true, Ordering::Relaxed);
        }
    }
    if let Some(mut last) = stream {
        let _ = last.finish();
    }
}

/// What we watch: whose screen, and where its frames go.
pub struct Watch {
    pub who: String,
    pub frames: mpsc::Sender<VideoFrame>,
    /// The number of the last frame we got.
    pub seen: Arc<AtomicU64>,
}

/// Reads the streams of someone's screen, one after the other.
pub async fn receive(
    conn: Connection,
    watch: impl Fn() -> Option<(mpsc::Sender<VideoFrame>, Arc<AtomicU64>)>,
) {
    while let Ok(mut stream) = conn.accept_uni().await {
        // Not watching (anymore): don't read what's left.
        let Some((frames, seen)) = watch() else {
            let _ = stream.stop(0u32.into());
            continue;
        };
        while let Some(frame) = read(&mut stream).await {
            let number = frame.number;
            if frames.send(frame).await.is_err() {
                let _ = stream.stop(0u32.into());
                break;
            }
            seen.fetch_max(number, Ordering::Relaxed);
        }
    }
}

async fn read(stream: &mut RecvStream) -> Option<VideoFrame> {
    let mut head = [0u8; 21];
    stream.read_exact(&mut head).await.ok()?;
    let len = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
    if len > MAX_VIDEO_FRAME {
        let _ = stream.stop(0u32.into());
        return None;
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data).await.ok()?;
    Some(VideoFrame {
        number: u64::from_be_bytes(head[4..12].try_into().ok()?),
        at: u64::from_be_bytes(head[12..20].try_into().ok()?),
        key: head[20] != 0,
        data: data.into(),
    })
}

/// Everyone watching our screen, by member id.
#[derive(Default)]
pub struct Viewers {
    viewers: std::collections::HashMap<String, Viewer>,
    number: u64,
}

impl Viewers {
    /// A friend started watching, or says how far they got.
    pub fn heard(&mut self, who: &str, conn: &Connection, seen: u64) -> bool {
        let new = self.viewers.get(who).is_none_or(Viewer::is_gone);
        if new {
            self.viewers
                .insert(who.to_string(), Viewer::start(conn.clone()));
        } else if let Some(v) = self.viewers.get_mut(who) {
            v.heard(seen);
        }
        new
    }

    pub fn remove(&mut self, who: &str) -> bool {
        self.viewers.remove(who).is_some()
    }

    pub fn has(&self, who: &str) -> bool {
        self.viewers.contains_key(who)
    }

    pub fn clear(&mut self) {
        self.viewers.clear();
    }

    pub fn state(&mut self) -> Watching {
        self.viewers.retain(|_, v| !v.is_gone());
        Watching {
            viewers: self.viewers.len(),
            behind: self
                .viewers
                .values()
                .map(Viewer::behind)
                .max()
                .unwrap_or_default(),
            needs_key: self.viewers.values().any(Viewer::needs_key),
        }
    }

    pub fn send(&mut self, key: bool, at: u64, data: Bytes) {
        self.number += 1;
        let frame = VideoFrame {
            number: self.number,
            key,
            at,
            data,
        };
        for viewer in self.viewers.values_mut() {
            viewer.push(&frame);
        }
    }
}

/// For [`Watch`] in a mutex.
pub type Watched = Mutex<Option<Watch>>;
