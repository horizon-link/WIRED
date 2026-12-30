//! A WIRED node: one person's app. It keeps the local copy of the group, talks
//! to the other members over iroh, and syncs whatever either side is missing.
//!
//! Sync works like this. Each side says how far it has read each author
//! ("I have Ana up to 41, Kei up to 7"), and the other sends whatever is past
//! that. New events are then pushed live, and passed along to everyone else
//! who's connected. So a message reaches you as long as anyone who has it is
//! online at the same time as you.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::{
    Endpoint, EndpointAddr, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, presets},
    protocol::{AcceptError, ProtocolHandler, Router},
};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{broadcast, mpsc},
    task::JoinHandle,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{
    event::{
        ANONYMOUS_VERSION, AVATAR_MIMES, Body, Event, FORMAT_VERSION, MAX_AVATAR_BYTES,
        MAX_MENTIONS, MAX_NAME_CHARS, MAX_REPLIES, MAX_TEXT_CHARS, Payload, SignedEvent, key_hex,
        parse_key,
    },
    files::{
        self, ALPN_FILES, COPY_LIMIT, Fetched, FileRef, FileSettings, FileStore, Local,
        MAX_FILES_PER_MESSAGE, MAX_IN_MEMORY, Place, Request, Storage,
    },
    screen::{self, VideoFrame, Viewers, Watch, Watched, Watching},
    sealed::Sealed,
    state::{ChannelInfo, GroupInfo, GroupState, token_hash},
    store::{ErasedSlot, Outgoing, Store, StoredEvent},
};

/// Identifies the WIRED sync protocol during the connection handshake.
pub const ALPN: &[u8] = b"wired/sync/1";
const PROTOCOL_VERSION: u32 = 1;
const MAX_FRAME: usize = 4 * 1024 * 1024;
const BATCH: usize = 256;
const PEER_QUEUE: usize = 1024;
/// A message that reaches you more than this long after it was written is
/// marked as delivered late.
const LATE_AFTER_MS: i64 = 60_000;
const TICKET_PREFIX: &str = "wired1";
/// The channel every new group starts with.
const FIRST_CHANNEL: &str = "chat";
const FIRST_VOICE_CHANNEL: &str = "voice";
/// Bigger than any Opus packet we send; anything larger is ignored.
const MAX_AUDIO_PACKET: usize = 1200;
/// Kept after a group is deleted, so members who were offline learn about it.
const TOMBSTONE: &str = "tombstone:";
/// Where our own numbering stopped in a group we were removed from. Coming back
/// continues from there, because the others still have what we wrote.
const LEFT_AT: &str = "left_at:";
/// The biggest text file that can be copied whole.
const MAX_COPIED_TEXT: u64 = 1024 * 1024;
/// How many messages a search returns.
const MAX_FOUND: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Real use: finds peers anywhere and gets through home routers, with n0's
    /// public relays as a fallback.
    Internet,
    /// Tests: localhost only, no relays, no lookups.
    LocalOnly,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub network: Network,
    /// How often to retry members we're not connected to.
    pub redial_every: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            network: Network::Internet,
            redial_every: Duration::from_secs(10),
        }
    }
}

// --- views handed to the UI -------------------------------------------------------

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Author {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MessageView {
    pub id: String,
    pub channel: String,
    pub author: Author,
    pub text: String,
    /// When it was written (sender's clock), unix ms.
    pub ts: i64,
    /// When this device got it, unix ms.
    pub received_at: i64,
    /// Arrived well after it was written, for example while you were offline.
    pub late: bool,
    pub mine: bool,
    pub files: Vec<FileView>,
    /// The messages this one replies to, oldest first.
    pub replies: Vec<ReplyView>,
    /// Keys of the members mentioned with @name.
    pub mentions: Vec<String>,
    /// You're one of them.
    pub mentions_me: bool,
    /// When the author last changed it, if they did (their clock, unix ms).
    pub edited: Option<i64>,
    pub pinned: bool,
    /// The anonymity mode session it was sent in. It's erased with it.
    pub session: Option<String>,
}

/// A message being replied to, as a short quote.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ReplyView {
    pub id: String,
    /// None when the message isn't here: deleted, or not arrived yet.
    pub author: Option<Author>,
    /// The start of its text, on one line.
    pub text: String,
    /// How many files it had.
    pub files: usize,
}

/// A file attached to a message, and whether this computer has it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FileView {
    pub hash: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub state: FileState,
    /// Bytes downloaded so far.
    pub have: u64,
    /// Runs something if opened (a program or script): offer Save only.
    pub risky: bool,
    /// Sent in anonymity mode: kept in memory, and on disk only if saved.
    pub in_memory: bool,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// On this computer, ready to open.
    Ready,
    Downloading,
    /// Wanted, but nobody who has it is online.
    Waiting,
    /// Not downloaded. Click Download to get it.
    Remote,
}

/// What a search came up with, newest first.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Found {
    pub messages: Vec<MessageView>,
    /// There were more than fit.
    pub more: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct MessagePage {
    pub messages: Vec<MessageView>,
    pub has_more: bool,
    /// The first message you haven't seen in this channel, if any.
    pub first_unread: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub me: bool,
    /// Created the group: can manage everything, and delete it.
    pub creator: bool,
    /// Made an admin by the owner: can manage channels.
    pub admin: bool,
    /// When they joined the group (ms).
    pub joined: Option<i64>,
    /// Hash of their profile picture, once it's on this computer.
    pub avatar: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Status {
    pub id: String,
    pub name: Option<String>,
    pub group: Option<GroupInfo>,
    /// Waiting to reach the person who invited us.
    pub joining: bool,
    /// The name of a group that was just deleted by its owner.
    pub deleted_group: Option<String>,
    /// The name of a group we were just removed from.
    pub removed_from: Option<String>,
}

/// Pushed to the UI as things change.
#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeEvent {
    Message {
        message: MessageView,
    },
    /// A message was edited, pinned or unpinned.
    Changed {
        message: MessageView,
    },
    /// Its author deleted a message.
    Removed {
        channel: String,
        id: String,
    },
    /// Anonymity mode was turned off, and what was sent in it is erased.
    SessionErased {
        session: String,
    },
    /// A download started, moved along, finished or failed.
    File {
        hash: String,
        state: FileState,
        have: u64,
        size: u64,
        error: Option<String>,
    },
    Group,
    Channels,
    Members,
    /// Someone joined or left a voice channel, or muted.
    Voice,
    /// Someone is writing in a channel. Repeated while they type; the UI
    /// forgets it after a few seconds without one.
    Typing {
        channel: String,
        member: String,
    },
}

// --- wire format --------------------------------------------------------------------

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Frame {
    Hello {
        v: u32,
        group: String,
        token: Option<String>,
        have: BTreeMap<String, u64>,
        addrs: Vec<EndpointAddr>,
        /// What this app can do beyond the basics. Older apps send none.
        #[serde(default)]
        caps: Vec<String>,
    },
    Events {
        events: Vec<SignedEvent>,
        /// Slots erased on purpose (deleted messages and channels). Older apps
        /// ignore this.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        erased: Vec<ErasedSlot>,
    },
    /// Which voice channel someone is in, and whether they're muted. Only sent
    /// to apps that said they understand voice.
    Voice(VoicePresence),
    /// "I'm typing in this channel." Only sent directly, never stored.
    Typing { channel: String },
    /// "I'm watching your screen, and got everything up to this frame." Repeated
    /// while watching. `None`: not anymore.
    Watch { seen: Option<u64> },
    /// Anything a newer app sends that this one doesn't know. Ignored.
    #[serde(other)]
    Unknown,
}

/// The capability that means "understands voice frames and audio datagrams".
const CAP_VOICE: &str = "voice1";
/// Understands an app's sound shared in a call.
const CAP_SHARED: &str = "shared1";
/// Marks a packet with an app's sound instead of someone's voice, right after
/// its number. In a voice packet that byte is Opus's own header, which is never
/// 0xFF there: voice is mono, and that bit says stereo.
const SHARED_MARK: u8 = 0xFF;
/// The same for the sound of a shared screen (also a stereo header).
const SCREEN_MARK: u8 = 0xFE;
/// Understands a screen shared in a call.
const CAP_SCREEN: &str = "screen1";
const MAX_APP_NAME: usize = 40;
/// How often to repeat our voice presence while in a voice channel.
const VOICE_REFRESH: Duration = Duration::from_secs(3);
/// After leaving, keep repeating that for this long.
const VOICE_LEFT_REPEAT: Duration = Duration::from_secs(30);
/// While someone types, say so at most this often.
const TYPING_EVERY: Duration = Duration::from_secs(3);

/// Where someone is in voice. `channel: None` means not in a voice channel.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct VoicePresence {
    pub channel: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    /// The app whose sound they share. Older apps ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<String>,
    /// Their screen is shared, so it can be watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenInfo>,
}

/// A shared screen, as everyone in the call sees it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenInfo {
    /// It has sound.
    pub sound: bool,
}

/// What a sound packet carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sound {
    Voice,
    /// The app they share, in stereo.
    App,
    /// The screen they share, in stereo.
    Screen,
}

/// Audio from someone in your voice channel: one encoded packet.
#[derive(Debug, Clone)]
pub struct VoicePacket {
    pub from: String,
    pub data: bytes::Bytes,
    pub sound: Sound,
}

/// Someone in a voice channel, for the UI.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VoiceMember {
    pub id: String,
    pub name: String,
    pub channel: String,
    pub muted: bool,
    pub deafened: bool,
    pub me: bool,
    /// The app whose sound they share.
    pub sharing: Option<String>,
    /// Their shared screen.
    pub screen: Option<ScreenInfo>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct VoiceState {
    /// Your voice channel, if you're in one.
    pub channel: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    /// Everyone in any voice channel (you included), as far as you can see.
    pub members: Vec<VoiceMember>,
}

async fn write_frame(send: &mut SendStream, frame: &Frame) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(frame)?;
    if bytes.len() > MAX_FRAME {
        bail!("frame too large");
    }
    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    send.write_all(&bytes).await?;
    Ok(())
}

async fn read_frame(recv: &mut RecvStream) -> anyhow::Result<Frame> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        bail!("frame too large");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct Ticket {
    group: String,
    group_name: String,
    token: String,
    inviter: EndpointAddr,
}

/// See [`LEFT_AT`].
#[derive(Serialize, Deserialize, Default)]
struct LeftAt {
    seq: u64,
    ts: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct PendingJoin {
    token: String,
    inviter: String,
}

// --- helpers ----------------------------------------------------------------------

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::fill(&mut buf[..]);
    hex::encode(buf)
}

const IDENTITY_FILE: &str = "identity.key";

fn load_or_create_identity(dir: &Path) -> anyhow::Result<SecretKey> {
    let path = dir.join(IDENTITY_FILE);
    if let Ok(text) = fs::read_to_string(&path) {
        return parse_identity(&text).context("identity file is damaged");
    }
    let key = SecretKey::generate();
    fs::write(&path, hex::encode(key.to_bytes()))?;
    restrict_permissions(&path);
    Ok(key)
}

fn parse_identity(text: &str) -> Option<SecretKey> {
    let text = text
        .trim()
        .strip_prefix("wired-key1:")
        .unwrap_or(text.trim());
    let bytes: [u8; 32] = hex::decode(text).ok()?.try_into().ok()?;
    Some(SecretKey::from_bytes(&bytes))
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) {}

/// Replaces this device's identity with a backed-up key. Only valid while the
/// node for `dir` isn't running.
pub fn restore_identity(dir: &Path, backup: &str) -> anyhow::Result<String> {
    let key = parse_identity(backup).ok_or_else(|| anyhow!("That isn't a WIRED identity key."))?;
    fs::create_dir_all(dir)?;
    let path = dir.join(IDENTITY_FILE);
    fs::write(&path, hex::encode(key.to_bytes()))?;
    restrict_permissions(&path);
    Ok(key_hex(&key.public()))
}

fn clean_name(name: &str, what: &str) -> anyhow::Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("{what} can't be empty.");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        bail!("{what} can be at most {MAX_NAME_CHARS} characters.");
    }
    Ok(name.to_string())
}

// --- the node -----------------------------------------------------------------------

struct Peer {
    conn_id: u64,
    i_dialed: bool,
    conn: Connection,
    tx: mpsc::Sender<Frame>,
    /// What we believe this peer has, per author.
    have: BTreeMap<String, u64>,
    /// Understands voice.
    voice_capable: bool,
    /// Understands an app's sound shared in a call.
    hears_shared: bool,
    /// Can show and share screens.
    sees_screens: bool,
    /// Their voice channel, as they last told us.
    voice: VoicePresence,
}

pub struct Inner {
    secret: SecretKey,
    me: String,
    store: Store,
    endpoint: Endpoint,
    options: Options,
    router: Mutex<Option<Router>>,
    state: Mutex<GroupState>,
    peers: Mutex<HashMap<String, Peer>>,
    dialing: Mutex<HashSet<String>>,
    next_conn: AtomicU64,
    events: broadcast::Sender<NodeEvent>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    files: FileStore,
    /// Downloads running now: hash → bytes so far.
    downloading: Mutex<HashMap<String, u64>>,
    /// Files we want but couldn't get yet; retried when someone connects.
    wanted: Mutex<HashSet<String>>,
    /// Files from anonymity mode, which nothing on disk mentions.
    secret_files: Mutex<HashMap<String, KnownFile>>,
    /// Ourselves, for starting background work from `&self` methods.
    this: Weak<Inner>,
    /// Our own voice channel and mute state. Not saved: you leave on restart.
    voice: Mutex<VoicePresence>,
    /// When we were last seen in a voice channel (for repeating that we left).
    voice_until: Mutex<Option<std::time::Instant>>,
    /// Where incoming audio goes (the app's audio engine).
    voice_in: Mutex<Option<mpsc::Sender<VoicePacket>>>,
    /// Who's watching our screen.
    viewers: Mutex<Viewers>,
    /// The screen we're watching.
    watched: Watched,
    /// When we last said we're typing, per channel.
    typing_sent: Mutex<HashMap<String, std::time::Instant>>,
    /// Kept in a file of its own, so it outlives a deleted group.
    file_settings: Mutex<FileSettings>,
    file_settings_path: std::path::PathBuf,
}

/// What we know about a file from the message that brought it.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct KnownFile {
    file: FileRef,
    author: String,
}

#[derive(Clone)]
pub struct Node(Arc<Inner>);

#[derive(Debug)]
struct Handler(Weak<Inner>);

#[derive(Debug)]
struct FileHandler(Weak<Inner>);

impl ProtocolHandler for FileHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        if let Some(inner) = self.0.upgrade()
            && let Err(e) = inner.serve_files(conn).await
        {
            tracing::debug!("file connection ended: {e:#}");
        }
        Ok(())
    }
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node").field("me", &self.me).finish()
    }
}

impl ProtocolHandler for Handler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        if let Some(inner) = self.0.upgrade()
            && let Err(e) = inner.clone().run_connection(conn, false, None).await
        {
            tracing::debug!("incoming connection ended: {e:#}");
        }
        Ok(())
    }
}

impl Node {
    /// Opens (or creates) the node stored in `dir`.
    pub async fn open(dir: &Path, options: Options) -> anyhow::Result<Node> {
        fs::create_dir_all(dir)?;
        let secret = load_or_create_identity(dir)?;
        let store = Store::open(&dir.join("wired.db"))?;

        let builder = match options.network {
            Network::Internet => Endpoint::builder(presets::N0),
            Network::LocalOnly => Endpoint::builder(presets::Minimal)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .map_err(|e| anyhow!("{e}"))?,
        };
        let endpoint = builder
            .secret_key(secret.clone())
            .alpns(vec![ALPN.to_vec(), ALPN_FILES.to_vec()])
            .bind()
            .await?;

        let (events, _) = broadcast::channel(1024);
        let files = FileStore::new(dir.join("files"))?;
        let file_settings_path = dir.join("files.json");
        let file_settings = fs::read_to_string(&file_settings_path)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        let inner = Arc::new_cyclic(|this| Inner {
            this: this.clone(),
            me: key_hex(&secret.public()),
            secret,
            store,
            endpoint: endpoint.clone(),
            options,
            router: Mutex::new(None),
            state: Mutex::new(GroupState::default()),
            peers: Mutex::new(HashMap::new()),
            dialing: Mutex::new(HashSet::new()),
            next_conn: AtomicU64::new(1),
            events,
            tasks: Mutex::new(Vec::new()),
            files,
            voice: Mutex::new(VoicePresence::default()),
            typing_sent: Mutex::new(HashMap::new()),
            file_settings: Mutex::new(file_settings),
            file_settings_path,
            voice_until: Mutex::new(None),
            voice_in: Mutex::new(None),
            viewers: Default::default(),
            watched: Default::default(),
            downloading: Mutex::new(HashMap::new()),
            wanted: Mutex::new(HashSet::new()),
            secret_files: Mutex::default(),
        });
        inner.reload_state();
        // An older version may have received our removal without understanding it.
        inner.finish_if_removed(false);
        inner.sweep_files();
        inner.keep_what_was_there();
        inner.make_room();

        let router = Router::builder(endpoint)
            .accept(ALPN, Handler(Arc::downgrade(&inner)))
            .accept(ALPN_FILES, FileHandler(Arc::downgrade(&inner)))
            .spawn();
        *inner.router.lock().unwrap() = Some(router);

        let weak = Arc::downgrade(&inner);
        let every = inner.options.redial_every;
        let dialer = tokio::spawn(async move {
            loop {
                match weak.upgrade() {
                    Some(inner) => {
                        inner.clone().dial_missing();
                        inner.retry_wanted();
                    }
                    None => break,
                }
                tokio::time::sleep(every).await;
            }
        });
        inner.tasks.lock().unwrap().push(dialer);

        let weak = Arc::downgrade(&inner);
        let voice = tokio::spawn(async move {
            loop {
                tokio::time::sleep(VOICE_REFRESH).await;
                match weak.upgrade() {
                    Some(inner) => inner.refresh_voice(),
                    None => break,
                }
            }
        });
        inner.tasks.lock().unwrap().push(voice);
        Ok(Node(inner))
    }

    pub async fn shutdown(&self) {
        for task in self.0.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
        let router = self.0.router.lock().unwrap().take();
        if let Some(router) = router {
            let _ = router.shutdown().await;
        }
        self.0.endpoint.close().await;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<NodeEvent> {
        self.0.events.subscribe()
    }

    pub fn id(&self) -> &str {
        &self.0.me
    }

    pub fn status(&self) -> Status {
        let inner = &self.0;
        let state = inner.state.lock().unwrap();
        let name = state
            .members
            .get(&inner.me)
            .cloned()
            .or_else(|| inner.store.get("my_name").ok().flatten());
        Status {
            id: inner.me.clone(),
            name,
            group: state.group.clone(),
            joining: state.group.is_none() && inner.pending_join().is_some(),
            deleted_group: inner.store.get("deleted_group").ok().flatten(),
            removed_from: inner.store.get("removed_from").ok().flatten(),
        }
    }

    /// The identity key, for backups. Anyone holding it can act as you.
    pub fn export_identity(&self) -> String {
        format!("wired-key1:{}", hex::encode(self.0.secret.to_bytes()))
    }

    pub fn create_group(&self, group_name: &str, my_name: &str) -> anyhow::Result<GroupInfo> {
        let inner = &self.0;
        if inner.group_id().is_some() {
            bail!("You're already in a group.");
        }
        let group_name = clean_name(group_name, "The group name")?;
        let my_name = clean_name(my_name, "Your name")?;
        inner.store.delete("deleted_group")?;
        inner.store.delete("removed_from")?;
        inner.store.set("group", &random_hex(16))?;
        inner.store.set("my_name", &my_name)?;
        inner.write(Body::Genesis {
            group_name,
            name: my_name,
        })?;
        inner.write(Body::Channel {
            channel: random_hex(8),
            name: FIRST_CHANNEL.into(),
            voice: false,
        })?;
        inner.write(Body::Channel {
            channel: random_hex(8),
            name: FIRST_VOICE_CHANNEL.into(),
            voice: true,
        })?;
        inner
            .state
            .lock()
            .unwrap()
            .group
            .clone()
            .ok_or_else(|| anyhow!("group was not created"))
    }

    /// Makes a single-use invite. Hand the returned text to one person.
    pub async fn create_invite(&self, hours: i64) -> anyhow::Result<String> {
        let inner = &self.0;
        let group = inner
            .state
            .lock()
            .unwrap()
            .group
            .clone()
            .ok_or_else(|| anyhow!("Join or create a group first."))?;
        if !(1..=24 * 30).contains(&hours) {
            bail!("Invites last between 1 hour and 30 days.");
        }
        let token = URL_SAFE_NO_PAD.encode({
            let mut b = [0u8; 16];
            rand::fill(&mut b);
            b
        });
        inner.write(Body::Invite {
            token_hash: token_hash(&token),
            expires: now_ms() + hours * 3_600_000,
        })?;
        if inner.options.network == Network::Internet {
            let _ = tokio::time::timeout(Duration::from_secs(5), inner.endpoint.online()).await;
        }
        let ticket = Ticket {
            group: group.id,
            group_name: group.name,
            token,
            inviter: inner.my_addr(),
        };
        Ok(format!(
            "{TICKET_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&ticket)?)
        ))
    }

    /// Starts joining a group. Finishes on its own once the inviter is reachable;
    /// watch for [`NodeEvent::Group`].
    pub fn join(&self, invite: &str, my_name: &str) -> anyhow::Result<String> {
        let inner = &self.0;
        if inner.group_id().is_some() {
            bail!("You're already in a group.");
        }
        let my_name = clean_name(my_name, "Your name")?;
        let ticket = invite
            .trim()
            .strip_prefix(TICKET_PREFIX)
            .and_then(|b| URL_SAFE_NO_PAD.decode(b).ok())
            .and_then(|b| serde_json::from_slice::<Ticket>(&b).ok())
            .ok_or_else(|| anyhow!("That invite isn't valid. Check you copied all of it."))?;
        let inviter = key_hex(&ticket.inviter.id);
        if inviter == inner.me {
            bail!("That's your own invite. Send it to someone else.");
        }
        if inner
            .store
            .get(&format!("{TOMBSTONE}{}", ticket.group))?
            .is_some()
        {
            bail!("That group was deleted.");
        }
        inner.store.delete("deleted_group")?;
        inner.store.delete("removed_from")?;
        inner.store.set("group", &ticket.group)?;
        inner.store.set("my_name", &my_name)?;
        inner.save_addr(&ticket.inviter);
        inner.store.set(
            "pending_join",
            &serde_json::to_string(&PendingJoin {
                token: ticket.token.clone(),
                inviter,
            })?,
        )?;
        inner.write(Body::Join {
            token: ticket.token,
            name: my_name,
        })?;
        inner.emit(NodeEvent::Group);
        inner.clone().dial_missing();
        Ok(ticket.group_name)
    }

    pub fn set_name(&self, name: &str) -> anyhow::Result<()> {
        let name = clean_name(name, "Your name")?;
        self.0.store.set("my_name", &name)?;
        self.0.write(Body::Profile { name })?;
        Ok(())
    }

    /// Sets your profile picture: a small PNG, JPEG, WebP or GIF (the app makes
    /// it small before sending). Everyone downloads it by themselves.
    pub fn set_avatar(&self, bytes: &[u8]) -> anyhow::Result<()> {
        if bytes.len() as u64 > MAX_AVATAR_BYTES {
            bail!("That picture is too big for a profile picture.");
        }
        let Some(mime) = avatar_mime(bytes) else {
            bail!("A profile picture has to be a PNG, JPEG, WebP or GIF.");
        };
        let hash = self.0.files.put_bytes(bytes)?;
        let ext = mime.trim_start_matches("image/").replace("jpeg", "jpg");
        let file = FileRef {
            hash,
            name: format!("avatar.{ext}"),
            size: bytes.len() as u64,
            mime: mime.to_string(),
        };
        self.0.remember_file(&file, &self.0.me);
        self.0.write(Body::Avatar { file: Some(file) })?;
        self.0.emit(NodeEvent::Members);
        Ok(())
    }

    /// Takes your profile picture away, for everyone.
    pub fn remove_avatar(&self) -> anyhow::Result<()> {
        self.0.write(Body::Avatar { file: None })?;
        self.0.emit(NodeEvent::Members);
        Ok(())
    }

    /// Tells the others you're typing in `channel`. Call it as you type: it
    /// only sends now and then.
    pub fn typing(&self, channel: &str) {
        if !self.channels().iter().any(|c| c.id == channel && !c.voice) {
            return;
        }
        let now = std::time::Instant::now();
        {
            let mut sent = self.0.typing_sent.lock().unwrap();
            if sent
                .get(channel)
                .is_some_and(|t| now.duration_since(*t) < TYPING_EVERY)
            {
                return;
            }
            sent.insert(channel.to_string(), now);
        }
        for peer in self.0.peers.lock().unwrap().values() {
            let _ = peer.tx.try_send(Frame::Typing {
                channel: channel.to_string(),
            });
        }
    }

    pub fn channels(&self) -> Vec<ChannelInfo> {
        self.0.state.lock().unwrap().channels.clone()
    }

    pub fn create_channel(&self, name: &str) -> anyhow::Result<ChannelInfo> {
        self.create_channel_of_kind(name, false)
    }

    /// A text channel, or with `voice`, a voice channel.
    pub fn create_channel_of_kind(&self, name: &str, voice: bool) -> anyhow::Result<ChannelInfo> {
        self.0.require_manager()?;
        let name = self.channel_name(name, None)?;
        let channel = random_hex(8);
        self.0.write(Body::Channel {
            channel: channel.clone(),
            name: name.clone(),
            voice,
        })?;
        Ok(ChannelInfo {
            id: channel,
            name,
            voice,
        })
    }

    pub fn rename_channel(&self, channel: &str, name: &str) -> anyhow::Result<()> {
        self.0.require_manager()?;
        self.require_channel(channel)?;
        let name = self.channel_name(name, Some(channel))?;
        self.0.write(Body::RenameChannel {
            channel: channel.into(),
            name,
        })?;
        Ok(())
    }

    /// Erases the channel and its messages for everyone.
    pub fn delete_channel(&self, channel: &str) -> anyhow::Result<()> {
        self.0.require_manager()?;
        self.require_channel(channel)?;
        let channels = self.channels();
        let text = |c: &&ChannelInfo| !c.voice;
        let deleting_text = channels.iter().any(|c| c.id == channel && !c.voice);
        if deleting_text && channels.iter().filter(text).count() <= 1 {
            bail!("A group needs at least one text channel.");
        }
        self.0.write(Body::DeleteChannel {
            channel: channel.into(),
        })?;
        Ok(())
    }

    /// Sets the channel list's order. `channels` must list every channel once.
    pub fn order_channels(&self, channels: &[String]) -> anyhow::Result<()> {
        self.0.require_manager()?;
        let mut current: Vec<String> = self.channels().into_iter().map(|c| c.id).collect();
        let mut wanted = channels.to_vec();
        current.sort();
        wanted.sort();
        if current != wanted {
            bail!("The channel list changed. Try again.");
        }
        self.0.write(Body::OrderChannels {
            channels: channels.to_vec(),
        })?;
        Ok(())
    }

    /// Makes a member an admin, or takes it back. Only the owner can.
    pub fn set_admin(&self, member: &str, admin: bool) -> anyhow::Result<()> {
        {
            let state = self.0.state.lock().unwrap();
            if !state.is_owner(&self.0.me) {
                bail!("Only the owner can change admins.");
            }
            if !state.is_member(member) {
                bail!("They're not in this group.");
            }
            if state.is_owner(member) {
                bail!("The owner is always in charge.");
            }
        }
        self.0.write(Body::Role {
            member: member.into(),
            admin,
        })?;
        Ok(())
    }

    /// Turns anonymity mode on or off. Everything sent while it's on is erased
    /// for everyone when it's turned off. Only the owner can.
    pub fn set_anonymous(&self, on: bool) -> anyhow::Result<()> {
        {
            let state = self.0.state.lock().unwrap();
            if !state.is_owner(&self.0.me) {
                bail!("Only the owner can change anonymity mode.");
            }
            if state.group.as_ref().is_some_and(|g| g.anonymous.is_some()) == on {
                return Ok(());
            }
        }
        self.0.write(Body::Anonymous { on })?;
        Ok(())
    }

    /// Takes someone out of the group. The owner can remove anyone else, admins
    /// only regular members. The group is erased on their computer; what they
    /// wrote stays for the others.
    pub fn remove_member(&self, member: &str) -> anyhow::Result<()> {
        let joined = {
            let state = self.0.state.lock().unwrap();
            if !state.is_member(member) {
                bail!("They're not in this group.");
            }
            if !state.can_remove(&self.0.me, member) {
                bail!(if state.can_manage(&self.0.me) {
                    "Only the owner can remove an admin."
                } else {
                    "Only the owner and admins can remove people."
                });
            }
            state.joined.get(member).copied().unwrap_or(0)
        };
        // Their clock may be ahead of ours: this has to come after they joined.
        self.0.write_after(
            Body::Remove {
                member: member.into(),
            },
            joined,
        )?;
        Ok(())
    }

    /// Erases the whole group for everyone. Only the owner can.
    pub fn delete_group(&self) -> anyhow::Result<()> {
        if !self.0.state.lock().unwrap().is_owner(&self.0.me) {
            bail!("Only the owner can delete the group.");
        }
        self.0.write(Body::DeleteGroup)?;
        Ok(())
    }

    fn require_channel(&self, channel: &str) -> anyhow::Result<()> {
        if self.channels().iter().any(|c| c.id == channel) {
            Ok(())
        } else {
            bail!("That channel doesn't exist anymore.")
        }
    }

    /// Checks and tidies a channel name. `except` is the channel being renamed.
    fn channel_name(&self, name: &str, except: Option<&str>) -> anyhow::Result<String> {
        let name = name.trim().to_lowercase().replace(' ', "-");
        let ok = !name.is_empty()
            && name.len() <= MAX_NAME_CHARS
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok {
            bail!("Use a-z, 0-9 and dashes, up to {MAX_NAME_CHARS} characters.");
        }
        if self
            .channels()
            .iter()
            .any(|c| c.name == name && Some(c.id.as_str()) != except)
        {
            bail!("There's already a #{name}.");
        }
        Ok(name)
    }

    pub fn send(&self, channel: &str, text: &str) -> anyhow::Result<MessageView> {
        self.send_with(channel, text, Vec::new(), &[])
    }

    /// Sends a message replying to up to [`MAX_REPLIES`] others in the same channel.
    pub fn send_reply(
        &self,
        channel: &str,
        text: &str,
        replies: &[String],
    ) -> anyhow::Result<MessageView> {
        self.send_with(channel, text, Vec::new(), replies)
    }

    /// Sends a message with files from this computer. Big files aren't copied:
    /// they're shared from where they are, so keep them there until friends
    /// have downloaded them.
    pub async fn send_files(
        &self,
        channel: &str,
        text: &str,
        paths: Vec<std::path::PathBuf>,
        replies: &[String],
    ) -> anyhow::Result<MessageView> {
        if paths.is_empty() || paths.len() > MAX_FILES_PER_MESSAGE {
            bail!("Send between 1 and {MAX_FILES_PER_MESSAGE} files at a time.");
        }
        // In anonymity mode nothing is copied to disk.
        let secret = self.0.anonymous();
        let mut refs = Vec::new();
        for path in paths {
            let store = self.0.files.clone();
            let (file, source) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let meta = fs::metadata(&path)
                    .with_context(|| format!("Couldn't open {}.", path.display()))?;
                if !meta.is_file() {
                    bail!("{} isn't a file.", path.display());
                }
                let hash = if secret {
                    let name = files::clean_file_name(&path.to_string_lossy());
                    room_in_memory(&store, &name, meta.len())?;
                    store.put_in_memory(Sealed::new(&fs::read(&path)?))
                } else {
                    files::hash_file(&path)?
                };
                let name = files::clean_file_name(&path.to_string_lossy());
                let file = FileRef {
                    mime: files::mime_for(&name),
                    hash: hash.clone(),
                    name,
                    size: meta.len(),
                };
                if secret {
                    Ok((file, None))
                } else if meta.len() <= COPY_LIMIT {
                    store.copy_in(&path, &hash)?;
                    Ok((file, None))
                } else {
                    Ok((file, Some(path)))
                }
            })
            .await??;
            if secret {
                self.0.remember_secret(&file, &self.0.me);
            } else if let Some(source) = source {
                self.0
                    .store
                    .set(&format!("src:{}", file.hash), &source.to_string_lossy())?;
            }
            refs.push(file);
        }
        if self.0.anonymous() != secret {
            self.0
                .forget_files(refs.into_iter().map(|f| f.hash).collect());
            bail!("Anonymity mode just changed. Send it again.");
        }
        self.send_with(channel, text, refs, replies)
    }

    /// Sends a message with a file the app has in memory (pasted or dropped).
    pub fn send_bytes(
        &self,
        channel: &str,
        text: &str,
        name: &str,
        bytes: &[u8],
        replies: &[String],
    ) -> anyhow::Result<MessageView> {
        let name = files::clean_file_name(name);
        let hash = if self.0.anonymous() {
            room_in_memory(&self.0.files, &name, bytes.len() as u64)?;
            self.0.files.put_in_memory(Sealed::new(bytes))
        } else {
            self.0.files.put_bytes(bytes)?
        };
        let file = FileRef {
            mime: files::mime_for(&name),
            hash,
            name,
            size: bytes.len() as u64,
        };
        self.send_with(channel, text, vec![file], replies)
    }

    fn send_with(
        &self,
        channel: &str,
        text: &str,
        attached: Vec<FileRef>,
        replies: &[String],
    ) -> anyhow::Result<MessageView> {
        let text = text.trim();
        if text.is_empty() && attached.is_empty() {
            bail!("Message is empty.");
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            bail!("Messages can be at most {MAX_TEXT_CHARS} characters.");
        }
        if !self.channels().iter().any(|c| c.id == channel) {
            bail!("Unknown channel.");
        }
        let mut unique: Vec<String> = Vec::new();
        for id in replies {
            if !unique.contains(id) {
                unique.push(id.clone());
            }
        }
        if unique.len() > MAX_REPLIES {
            bail!("You can reply to at most {MAX_REPLIES} messages at once.");
        }
        for id in &unique {
            let found = self.0.store.message(id)?;
            let same_channel =
                found.is_some_and(|row| row.event.payload.body.channel() == Some(channel));
            if !same_channel {
                bail!("One of the messages you're replying to isn't in this channel anymore.");
            }
        }
        let mentions = {
            let state = self.0.state.lock().unwrap();
            mentioned(text, &state.members, &self.0.me)
        };
        let secret = self.0.anonymous();
        for file in &attached {
            if secret {
                self.0.remember_secret(file, &self.0.me);
            } else {
                self.0.remember_file(file, &self.0.me);
            }
        }
        let event = self.0.write(Body::Message {
            channel: channel.into(),
            text: text.into(),
            files: attached,
            replies: unique,
            mentions,
        })?;
        let now = now_ms();
        self.0
            .view(&StoredEvent {
                rid: 0,
                event,
                received_at: now,
            })
            .ok_or_else(|| anyhow!("You're not a member of this group yet."))
    }

    /// The channel of one of your own messages and how many files it has, to
    /// edit or delete it.
    fn own_message(&self, id: &str) -> anyhow::Result<(String, usize)> {
        let row = self
            .0
            .store
            .message(id)?
            .ok_or_else(|| anyhow!("That message isn't here anymore."))?;
        let p = row.event.payload;
        if p.author != self.0.me {
            bail!("You can only change your own messages.");
        }
        match p.body {
            Body::Message { channel, files, .. } => Ok((channel, files.len())),
            _ => bail!("That isn't a message."),
        }
    }

    /// Changes the text of one of your messages, for everyone.
    pub fn edit_message(&self, id: &str, text: &str) -> anyhow::Result<()> {
        let (channel, files) = self.own_message(id)?;
        let text = text.trim();
        if text.is_empty() && files == 0 {
            bail!("Message is empty.");
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            bail!("Messages can be at most {MAX_TEXT_CHARS} characters.");
        }
        let mentions = {
            let state = self.0.state.lock().unwrap();
            mentioned(text, &state.members, &self.0.me)
        };
        self.0.write(Body::Edit {
            channel,
            message: id.into(),
            text: text.into(),
            mentions,
        })?;
        Ok(())
    }

    /// Erases one of your messages on everyone's computer, with its files.
    /// Copies people saved elsewhere stay.
    pub fn delete_message(&self, id: &str) -> anyhow::Result<()> {
        let (channel, _) = self.own_message(id)?;
        self.0.write(Body::Delete {
            channel,
            message: id.into(),
        })?;
        Ok(())
    }

    /// Pins a message in its channel, or takes the pin off. Any member can.
    pub fn pin_message(&self, id: &str, pinned: bool) -> anyhow::Result<()> {
        let row = self
            .0
            .store
            .message(id)?
            .ok_or_else(|| anyhow!("That message isn't here anymore."))?;
        let channel = row.event.payload.body.channel().unwrap_or_default();
        self.require_channel(channel)?;
        if self.0.view(&row).is_some_and(|m| m.pinned == pinned) {
            return Ok(());
        }
        self.0.write(Body::Pin {
            channel: channel.into(),
            message: id.into(),
            pinned,
        })?;
        Ok(())
    }

    /// A channel's pinned messages, the latest pin first.
    pub fn pinned(&self, channel: &str) -> anyhow::Result<Vec<MessageView>> {
        let inner = &self.0;
        let mut ids: Vec<String> = Vec::new();
        for row in inner.store.pins_in(channel)? {
            if let Some(id) = row.event.payload.body.target() {
                ids.retain(|other| other != id);
                ids.push(id.to_string());
            }
        }
        let mut out = Vec::new();
        for id in ids.iter().rev() {
            if let Some(row) = inner.store.message(id)?
                && row.event.payload.body.channel() == Some(channel)
                && let Some(message) = inner.view(&row)
                && message.pinned
            {
                out.push(message);
            }
        }
        Ok(out)
    }

    // --- voice ----------------------------------------------------------------------

    /// Joins a voice channel (leaving any other one).
    pub fn voice_join(&self, channel: &str) -> anyhow::Result<()> {
        if !self.channels().iter().any(|c| c.id == channel && c.voice) {
            bail!("That isn't a voice channel.");
        }
        self.0.voice.lock().unwrap().channel = Some(channel.to_string());
        self.0.announce_voice();
        Ok(())
    }

    pub fn voice_leave(&self) {
        self.watch_stop();
        self.0.viewers.lock().unwrap().clear();
        *self.0.voice.lock().unwrap() = VoicePresence::default();
        self.0.announce_voice();
    }

    /// Muted: you send nothing. Deafened: you hear nothing (and are muted too).
    pub fn voice_set(&self, muted: bool, deafened: bool) {
        {
            let mut me = self.0.voice.lock().unwrap();
            me.muted = muted || deafened;
            me.deafened = deafened;
        }
        self.0.announce_voice();
    }

    /// Says which app's sound you share in the call, or that you stopped.
    pub fn voice_share(&self, app: Option<&str>) -> anyhow::Result<()> {
        {
            let mut me = self.0.voice.lock().unwrap();
            if app.is_some() && me.channel.is_none() {
                bail!("Join a voice channel first.");
            }
            me.sharing = app.map(app_name);
        }
        self.0.announce_voice();
        Ok(())
    }

    pub fn voice_state(&self) -> VoiceState {
        let inner = &self.0;
        let mine = inner.voice.lock().unwrap().clone();
        let (names, voice_channels): (_, std::collections::HashSet<String>) = {
            let state = inner.state.lock().unwrap();
            let voice = state
                .channels
                .iter()
                .filter(|c| c.voice)
                .map(|c| c.id.clone());
            (state.members.clone(), voice.collect())
        };
        let name = |id: &str| {
            names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.chars().take(8).collect())
        };
        let mut members = Vec::new();
        if let Some(channel) = &mine.channel {
            members.push(VoiceMember {
                id: inner.me.clone(),
                name: name(&inner.me),
                channel: channel.clone(),
                muted: mine.muted,
                deafened: mine.deafened,
                me: true,
                sharing: mine.sharing.clone(),
                screen: mine.screen,
            });
        }
        for (id, peer) in inner.peers.lock().unwrap().iter() {
            if let Some(channel) = &peer.voice.channel
                && voice_channels.contains(channel)
            {
                members.push(VoiceMember {
                    id: id.clone(),
                    name: name(id),
                    channel: channel.clone(),
                    muted: peer.voice.muted,
                    deafened: peer.voice.deafened,
                    me: false,
                    sharing: peer.voice.sharing.clone(),
                    // Without it they couldn't send us anything.
                    screen: peer.voice.screen.filter(|_| peer.sees_screens),
                });
            }
        }
        members.sort_by(|a, b| a.name.cmp(&b.name));
        VoiceState {
            channel: mine.channel,
            muted: mine.muted,
            deafened: mine.deafened,
            members,
        }
    }

    /// Where incoming audio goes from now on. Each call replaces the last.
    pub fn voice_packets(&self) -> mpsc::Receiver<VoicePacket> {
        let (tx, rx) = mpsc::channel(256);
        *self.0.voice_in.lock().unwrap() = Some(tx);
        rx
    }

    /// Sends one encoded audio packet to everyone in your voice channel.
    pub fn send_voice(&self, data: bytes::Bytes) {
        let inner = &self.0;
        let mine = inner.voice.lock().unwrap().clone();
        if mine.channel.is_none() || mine.muted || data.len() > MAX_AUDIO_PACKET {
            return;
        }
        for peer in inner.peers.lock().unwrap().values() {
            if peer.voice_capable && peer.voice.channel == mine.channel {
                let _ = peer.conn.send_datagram(data.clone());
            }
        }
    }

    /// Sends one packet of the shared app's sound: its number, then the audio.
    /// Being muted doesn't stop it: that's about your microphone.
    pub fn send_shared(&self, seq: u16, opus: &[u8]) {
        self.send_sound(Sound::App, seq, opus);
    }

    /// The same for the sound of the shared screen, which only goes to the
    /// people watching it.
    pub fn send_screen_sound(&self, seq: u16, opus: &[u8]) {
        self.send_sound(Sound::Screen, seq, opus);
    }

    fn send_sound(&self, sound: Sound, seq: u16, opus: &[u8]) {
        let inner = &self.0;
        let mine = inner.voice.lock().unwrap().clone();
        let screen = sound == Sound::Screen;
        let sharing = if screen {
            mine.screen.is_some()
        } else {
            mine.sharing.is_some()
        };
        if mine.channel.is_none() || !sharing || opus.len() + 3 > MAX_AUDIO_PACKET {
            return;
        }
        let mut data = Vec::with_capacity(3 + opus.len());
        data.extend_from_slice(&seq.to_be_bytes());
        data.push(if screen { SCREEN_MARK } else { SHARED_MARK });
        data.extend_from_slice(opus);
        let data = bytes::Bytes::from(data);
        let peers = inner.peers.lock().unwrap();
        let viewers = inner.viewers.lock().unwrap();
        for (id, peer) in peers.iter() {
            let wants = if screen {
                viewers.has(id)
            } else {
                peer.hears_shared
            };
            if wants && peer.voice.channel == mine.channel {
                let _ = peer.conn.send_datagram(data.clone());
            }
        }
    }

    // --- shared screens ---------------------------------------------------------------

    /// Tells the call that your screen can be watched, or that it's over.
    pub fn screen_share(&self, screen: Option<ScreenInfo>) -> anyhow::Result<()> {
        {
            let mut me = self.0.voice.lock().unwrap();
            if screen.is_some() && me.channel.is_none() {
                bail!("Join a voice channel first.");
            }
            me.screen = screen;
        }
        if screen.is_none() {
            self.0.viewers.lock().unwrap().clear();
        }
        self.0.announce_voice();
        Ok(())
    }

    /// Who's watching your screen and how well it reaches them.
    pub fn screen_watching(&self) -> Watching {
        self.0.viewers.lock().unwrap().state()
    }

    /// Sends one compressed picture of your screen to everyone watching.
    pub fn send_screen(&self, key: bool, at: u64, data: bytes::Bytes) {
        self.0.viewers.lock().unwrap().send(key, at, data);
    }

    /// Starts watching someone's screen, instead of any other. The frames stop
    /// coming when they stop sharing or you leave the call.
    pub fn watch(&self, member: &str) -> anyhow::Result<mpsc::Receiver<VideoFrame>> {
        let members = self.voice_state().members;
        let mine = self.voice_state().channel;
        if !members.iter().any(|m| {
            m.id == member && !m.me && m.screen.is_some() && Some(&m.channel) == mine.as_ref()
        }) {
            bail!("That screen isn't shared anymore.");
        }
        self.watch_stop();
        let (frames, rx) = mpsc::channel(8);
        *self.0.watched.lock().unwrap() = Some(Watch {
            who: member.to_string(),
            frames,
            seen: Default::default(),
        });
        let Some(inner) = self.0.this.upgrade() else {
            bail!("WIRED is closing.");
        };
        tokio::spawn(async move { inner.keep_watching().await });
        Ok(rx)
    }

    /// Stops watching.
    pub fn watch_stop(&self) {
        let old = self.0.watched.lock().unwrap().take();
        if let Some(old) = old {
            self.0.say_watching(&old.who, None);
        }
    }

    /// Whose screen you're watching.
    pub fn watching(&self) -> Option<String> {
        let watched = self.0.watched.lock().unwrap();
        watched.as_ref().map(|w| w.who.clone())
    }

    /// Starts downloading a file someone sent. Watch for [`NodeEvent::File`].
    pub fn download(&self, hash: &str) -> anyhow::Result<()> {
        let inner = &self.0;
        if inner.known_file(hash).is_none() {
            bail!("That file isn't in this group.");
        }
        if inner.local(hash).is_some() {
            return Ok(());
        }
        inner.wanted.lock().unwrap().insert(hash.to_string());
        inner.clone().fetch(hash.to_string());
        Ok(())
    }

    /// A file, if it's on this computer: on disk or in memory.
    pub fn file(&self, hash: &str) -> Option<Local> {
        self.0.local(hash)
    }

    /// Whether a file was sent in anonymity mode, so it stays off the disk.
    pub fn is_secret(&self, hash: &str) -> bool {
        self.0.is_secret(hash)
    }

    /// Where a file is on disk, if it's there.
    pub fn file_path(&self, hash: &str) -> Option<std::path::PathBuf> {
        match self.0.local(hash)? {
            Local::Disk(path) => Some(path),
            Local::Memory(_) => None,
        }
    }

    /// The folder where WIRED keeps files.
    pub fn files_dir(&self) -> std::path::PathBuf {
        self.0.files.dir().to_path_buf()
    }

    pub fn file_settings(&self) -> FileSettings {
        self.0.file_settings.lock().unwrap().clone()
    }

    /// Changes how this computer keeps files. A lower limit applies right away.
    pub fn set_file_settings(&self, settings: FileSettings) -> anyhow::Result<()> {
        let json = serde_json::to_string(&settings)?;
        fs::write(&self.0.file_settings_path, json)?;
        *self.0.file_settings.lock().unwrap() = settings;
        self.0.make_room();
        Ok(())
    }

    /// How much space WIRED's folder takes up.
    pub fn storage(&self) -> Storage {
        let (downloads, sent) = self.0.stored();
        let sum = |list: &[Stored]| list.iter().map(|f| f.size).sum();
        Storage {
            downloads: sum(&downloads),
            sent: sum(&sent),
        }
    }

    /// Removes everything downloaded. It can be downloaded again while someone
    /// still has it.
    pub fn clear_downloads(&self) {
        let (downloads, _) = self.0.stored();
        for file in downloads {
            self.0.drop_download(&file.hash);
        }
    }

    /// The start of a text file (for code previews).
    pub fn file_head(&self, hash: &str, max: usize) -> anyhow::Result<Option<String>> {
        let file = self
            .file(hash)
            .ok_or_else(|| anyhow!("That file isn't downloaded yet."))?;
        file.head_text(max.min(64 * 1024))
    }

    /// All of a text file, for copying. `None` if it isn't text.
    pub fn file_text(&self, hash: &str) -> anyhow::Result<Option<String>> {
        let file = self
            .file(hash)
            .ok_or_else(|| anyhow!("That file isn't downloaded yet."))?;
        if file.size()? > MAX_COPIED_TEXT {
            bail!("That file is too big to copy. Save it instead.");
        }
        file.head_text(MAX_COPIED_TEXT as usize)
    }

    pub fn members(&self) -> Vec<Member> {
        let inner = &self.0;
        let state = inner.state.lock().unwrap();
        let peers = inner.peers.lock().unwrap();
        let creator = state.group.as_ref().map(|g| g.created_by.clone());
        state
            .members
            .iter()
            .map(|(id, name)| Member {
                id: id.clone(),
                name: name.clone(),
                online: *id == inner.me || peers.contains_key(id),
                me: *id == inner.me,
                creator: creator.as_deref() == Some(id.as_str()),
                admin: state.admins.contains(id),
                joined: state.joined.get(id).copied(),
                avatar: state
                    .avatars
                    .get(id)
                    .filter(|f| inner.local(&f.hash).is_some())
                    .map(|f| f.hash.clone()),
            })
            .collect()
    }

    /// Messages in a channel, oldest first, `limit` at a time going back.
    pub fn messages(
        &self,
        channel: &str,
        before: Option<(i64, String)>,
        limit: usize,
    ) -> anyhow::Result<MessagePage> {
        let inner = &self.0;
        let limit = limit.clamp(1, 200);
        let mut rows = inner.store.messages(
            channel,
            before.as_ref().map(|(ts, id)| (*ts, id.as_str())),
            limit + 1,
        )?;
        let has_more = rows.len() > limit;
        if has_more {
            rows.remove(0);
        }
        let read = inner.read_marker(channel);
        let unread = inner.store.unread(channel, read, &inner.me)?;
        let first_unread = {
            let state = inner.state.lock().unwrap();
            unread
                .into_iter()
                .find(|(_, author, ts)| state.author_name(author, *ts).is_some())
                .map(|(id, ..)| id)
        };
        let messages = rows.iter().filter_map(|row| inner.view(row)).collect();
        Ok(MessagePage {
            messages,
            has_more,
            first_unread,
        })
    }

    /// The newest messages with every word of `query` in their text or file
    /// names, in one channel or in all of them. Upper case and accents don't
    /// matter.
    pub fn search(&self, query: &str, channel: Option<&str>) -> anyhow::Result<Found> {
        let words: Vec<String> = plain(query).split_whitespace().map(String::from).collect();
        let mut found = Found::default();
        if words.is_empty() {
            return Ok(found);
        }
        let ids = self.0.store.search(channel, |text, files| {
            let mut all = plain(text);
            for file in files {
                all.push('\n');
                all.push_str(&plain(&file.name));
            }
            words.iter().all(|w| all.contains(w.as_str()))
        })?;
        for id in ids {
            let Some(row) = self.0.store.message(&id)? else {
                continue;
            };
            let Some(message) = self.0.view(&row) else {
                continue;
            };
            if found.messages.len() == MAX_FOUND {
                found.more = true;
                break;
            }
            found.messages.push(message);
        }
        Ok(found)
    }

    /// Marks everything currently in `channel` as seen.
    pub fn mark_read(&self, channel: &str) -> anyhow::Result<()> {
        let last = self.0.store.last_rid(channel)?;
        self.0
            .store
            .set(&format!("read:{channel}"), &last.to_string())?;
        Ok(())
    }

    /// Unseen messages per channel id.
    pub fn unread_counts(&self) -> anyhow::Result<BTreeMap<String, usize>> {
        let inner = &self.0;
        let mut counts = BTreeMap::new();
        for channel in self.channels() {
            let read = inner.read_marker(&channel.id);
            let unread = inner.store.unread(&channel.id, read, &inner.me)?;
            let state = inner.state.lock().unwrap();
            let n = unread
                .iter()
                .filter(|(_, author, ts)| state.author_name(author, *ts).is_some())
                .count();
            if n > 0 {
                counts.insert(channel.id, n);
            }
        }
        Ok(counts)
    }

    /// Who we're connected to right now (for tests and diagnostics).
    pub fn connected(&self) -> Vec<String> {
        self.0.peers.lock().unwrap().keys().cloned().collect()
    }

    /// This device's network address (for tests and diagnostics).
    pub fn addr(&self) -> EndpointAddr {
        self.0.my_addr()
    }
}

impl Inner {
    // --- voice ----------------------------------------------------------------------

    /// A peer is typing. Only members, and only in text channels we know.
    fn peer_typing(&self, peer: &str, channel: String) {
        let known = {
            let state = self.state.lock().unwrap();
            state.is_member(peer) && state.channels.iter().any(|c| c.id == channel && !c.voice)
        };
        if known {
            self.emit(NodeEvent::Typing {
                channel,
                member: peer.to_string(),
            });
        }
    }

    fn is_watching(&self, who: &str) -> bool {
        let watched = self.watched.lock().unwrap();
        watched.as_ref().is_some_and(|w| w.who == who)
    }

    fn say_watching(&self, who: &str, seen: Option<u64>) {
        if let Some(peer) = self.peers.lock().unwrap().get(who) {
            let _ = peer.tx.try_send(Frame::Watch { seen });
        }
    }

    /// While we watch a screen: keep saying so and how far we got. Ends when we
    /// stop, or they do.
    async fn keep_watching(self: Arc<Self>) {
        let Some((who, seen)) = ({
            let watched = self.watched.lock().unwrap();
            watched.as_ref().map(|w| (w.who.clone(), w.seen.clone()))
        }) else {
            return;
        };
        loop {
            let ours = {
                let watched = self.watched.lock().unwrap();
                watched
                    .as_ref()
                    .is_some_and(|w| Arc::ptr_eq(&w.seen, &seen))
            };
            if !ours {
                return;
            }
            let shared = {
                let peers = self.peers.lock().unwrap();
                peers.get(&who).is_some_and(|p| p.voice.screen.is_some())
            };
            if !shared {
                // Dropping where the frames go tells the app.
                let mut watched = self.watched.lock().unwrap();
                if watched
                    .as_ref()
                    .is_some_and(|w| Arc::ptr_eq(&w.seen, &seen))
                {
                    *watched = None;
                }
                return;
            }
            self.say_watching(&who, Some(seen.load(Ordering::Relaxed)));
            tokio::time::sleep(screen::WATCH_EVERY).await;
        }
    }

    /// Someone watches our screen. Only people in the same call may.
    fn peer_watches(&self, peer: &str, conn: &Connection, seen: Option<u64>) {
        let allowed = {
            let mine = self.voice.lock().unwrap();
            mine.screen.is_some()
                && mine.channel.is_some()
                && self
                    .peers
                    .lock()
                    .unwrap()
                    .get(peer)
                    .is_some_and(|p| p.voice.channel == mine.channel)
        };
        let mut viewers = self.viewers.lock().unwrap();
        let changed = match seen {
            Some(seen) if allowed => viewers.heard(peer, conn, seen),
            _ => viewers.remove(peer),
        };
        drop(viewers);
        if changed {
            self.emit(NodeEvent::Voice);
        }
    }

    /// Video from one peer, passed on while we watch their screen.
    async fn read_screen(self: Arc<Self>, conn: Connection, remote: String) {
        screen::receive(conn, || {
            let watched = self.watched.lock().unwrap();
            let watch = watched.as_ref().filter(|w| w.who == remote)?;
            Some((watch.frames.clone(), watch.seen.clone()))
        })
        .await;
    }

    /// A peer told us where they are in voice.
    fn peer_voice(&self, peer: &str, conn_id: u64, mut presence: VoicePresence) {
        presence.sharing = presence.sharing.as_deref().map(app_name);
        // Kept even if we don't know the channel yet: someone who just joined
        // hears where everyone is before the channel list has synced.
        // voice_state only shows real voice channels.
        // Presence is repeated every few seconds during a call: only tell the
        // UI when something changed.
        let changed = match self.peers.lock().unwrap().get_mut(peer) {
            Some(p) if p.conn_id == conn_id && p.voice != presence => {
                if p.voice.channel != presence.channel {
                    self.viewers.lock().unwrap().remove(peer);
                }
                p.voice = presence;
                true
            }
            _ => false,
        };
        if changed {
            self.emit(NodeEvent::Voice);
        }
    }

    /// While we're in a voice channel, repeat where we are, and for a while
    /// after leaving, that we left. A presence message can be lost (say, while
    /// a duplicate connection is being replaced), and we'd stay invisible, or
    /// stuck in the call, for that friend until someone rejoined.
    fn refresh_voice(&self) {
        let mine = self.voice.lock().unwrap().clone();
        let now = std::time::Instant::now();
        {
            let mut until = self.voice_until.lock().unwrap();
            if mine.channel.is_some() {
                *until = Some(now + VOICE_LEFT_REPEAT);
            } else if until.is_none_or(|t| now > t) {
                *until = None;
                return;
            }
        }
        for peer in self.peers.lock().unwrap().values() {
            if peer.voice_capable {
                let _ = peer.tx.try_send(Frame::Voice(mine.clone()));
            }
        }
    }

    /// Tells every voice-capable peer where we are now.
    fn announce_voice(&self) {
        let mine = self.voice.lock().unwrap().clone();
        for peer in self.peers.lock().unwrap().values() {
            if peer.voice_capable {
                let _ = peer.tx.try_send(Frame::Voice(mine.clone()));
            }
        }
        self.emit(NodeEvent::Voice);
    }

    /// Audio datagrams from one peer, passed to the audio engine while we're
    /// in the same voice channel (and not deafened).
    async fn read_audio(self: Arc<Self>, conn: Connection, remote: String) {
        while let Ok(data) = conn.read_datagram().await {
            if data.len() > MAX_AUDIO_PACKET {
                continue;
            }
            let wanted = {
                let mine = self.voice.lock().unwrap();
                mine.channel.is_some()
                    && !mine.deafened
                    && self
                        .peers
                        .lock()
                        .unwrap()
                        .get(&remote)
                        .is_some_and(|p| p.voice.channel == mine.channel)
            };
            if !wanted {
                continue;
            }
            let sound = match data.get(2) {
                Some(&SHARED_MARK) => Sound::App,
                Some(&SCREEN_MARK) => Sound::Screen,
                _ => Sound::Voice,
            };
            if sound == Sound::Screen && !self.is_watching(&remote) {
                continue;
            }
            let data = if sound == Sound::Voice {
                data
            } else {
                [&data[..2], &data[3..]].concat().into()
            };
            let sender = self.voice_in.lock().unwrap().clone();
            if let Some(tx) = sender {
                // If the engine falls behind, drop audio rather than queue it.
                let _ = tx.try_send(VoicePacket {
                    from: remote.clone(),
                    data,
                    sound,
                });
            }
        }
    }

    // --- files ----------------------------------------------------------------------

    fn anonymous(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.group.as_ref().is_some_and(|g| g.anonymous.is_some())
    }

    /// Notes a file from anonymity mode, in memory only.
    fn remember_secret(&self, file: &FileRef, author: &str) {
        let mut files = self.secret_files.lock().unwrap();
        files.entry(file.hash.clone()).or_insert_with(|| KnownFile {
            file: file.clone(),
            author: author.to_string(),
        });
    }

    /// Only sent in anonymity mode, not also in an ordinary message.
    fn is_secret(&self, hash: &str) -> bool {
        self.secret_files.lock().unwrap().contains_key(hash)
            && !matches!(self.store.get(&format!("fileref:{hash}")), Ok(Some(_)))
    }

    /// Where a download of this file goes.
    fn place_for(&self, hash: &str) -> Place {
        if self.is_secret(hash) {
            Place::Memory
        } else {
            self.files.folder(hash)
        }
    }

    fn remember_file(&self, file: &FileRef, author: &str) {
        // It was only in memory so far, and now an ordinary message has it too.
        if let Some(bytes) = self.files.in_memory(&file.hash)
            && self.files.put_bytes(&bytes.read(0..bytes.len())).is_ok()
        {
            self.files.forget_from_memory(&file.hash);
        }
        let key = format!("fileref:{}", file.hash);
        if self.store.get(&key).ok().flatten().is_none()
            && let Ok(json) = serde_json::to_string(&KnownFile {
                file: file.clone(),
                author: author.to_string(),
            })
        {
            let _ = self.store.set(&key, &json);
        }
    }

    /// Erases these files from this computer, and what we noted about them,
    /// unless another message or a profile picture still uses them.
    fn forget_files(&self, hashes: HashSet<String>) {
        if hashes.is_empty() {
            return;
        }
        // By ordinary messages and profile pictures, and in anonymity mode.
        let mut used: HashMap<String, KnownFile> = HashMap::new();
        let mut used_secretly: HashMap<String, KnownFile> = HashMap::new();
        for row in self
            .store
            .messages_with_files(None, None)
            .unwrap_or_default()
        {
            let p = row.event.payload;
            if let Body::Message { files, .. } = p.body {
                let used = if p.session.is_some() {
                    &mut used_secretly
                } else {
                    &mut used
                };
                for file in files {
                    let author = p.author.clone();
                    used.entry(file.hash.clone())
                        .or_insert(KnownFile { file, author });
                }
            }
        }
        for (author, file) in &self.state.lock().unwrap().avatars {
            used.entry(file.hash.clone()).or_insert(KnownFile {
                file: file.clone(),
                author: author.clone(),
            });
        }
        for hash in hashes {
            let _ = self.store.delete(&format!("fileref:{hash}"));
            if !used_secretly.contains_key(&hash) {
                self.secret_files.lock().unwrap().remove(&hash);
            }
            if let Some(known) = used.get(&hash) {
                // The note may have named the deleted message's sender.
                self.remember_file(&known.file, &known.author);
                continue;
            }
            // Only a note of where a big file of ours is. The file stays.
            let _ = self.store.delete(&format!("src:{hash}"));
            if let Some(known) = used_secretly.get(&hash) {
                // Only anonymity mode still has it, so it comes off the disk.
                self.remember_secret(&known.file, &known.author);
                if self.files.has_complete(&hash) {
                    if self.files.memory_fits(known.file.size)
                        && let Ok(bytes) = fs::read(self.files.complete(&hash))
                    {
                        self.files.put_in_memory(Sealed::new(&bytes));
                    }
                    self.files.remove_from_disk(&hash);
                }
                continue;
            }
            self.wanted.lock().unwrap().remove(&hash);
            self.files.remove(&hash);
        }
        let _ = self.store.flush();
    }

    /// What's in the folder: downloads (oldest first) and files we sent.
    /// Profile pictures are left out; they're tiny and always kept.
    fn stored(&self) -> (Vec<Stored>, Vec<Stored>) {
        let mut mine = HashSet::new();
        for row in self
            .store
            .messages_with_files(None, Some(&self.me))
            .unwrap_or_default()
        {
            if let Body::Message { files, .. } = row.event.payload.body {
                mine.extend(files.into_iter().map(|f| f.hash));
            }
        }
        let pictures: HashSet<String> = {
            let state = self.state.lock().unwrap();
            state.avatars.values().map(|f| f.hash.clone()).collect()
        };
        let (mut downloads, mut sent) = (Vec::new(), Vec::new());
        for (hash, size, finished) in self.files.list() {
            let file = Stored {
                finished,
                hash,
                size,
            };
            if mine.contains(&file.hash) {
                sent.push(file);
            } else if !pictures.contains(&file.hash) && self.known_file(&file.hash).is_some() {
                downloads.push(file);
            }
        }
        downloads.sort();
        (downloads, sent)
    }

    /// Before 0.11 there was no limit. If more than the default is already
    /// here, updating shouldn't remove any of it: start without a limit.
    fn keep_what_was_there(&self) {
        if self.file_settings_path.exists() {
            return;
        }
        let limit = FileSettings::default().limit.unwrap_or(u64::MAX);
        if self.files.list().iter().map(|f| f.1).sum::<u64>() <= limit {
            return;
        }
        let mut settings = self.file_settings.lock().unwrap();
        settings.limit = None;
        if let Ok(json) = serde_json::to_string(&*settings) {
            let _ = fs::write(&self.file_settings_path, json);
        }
    }

    /// Removes the oldest downloads until they fit the limit. A single file
    /// bigger than the limit was asked for on purpose: it stays, and doesn't
    /// push the others out.
    fn make_room(&self) {
        let Some(limit) = self.file_settings.lock().unwrap().limit else {
            return;
        };
        // Usually everything fits, and there's no need to look further.
        if self.files.list().iter().map(|f| f.1).sum::<u64>() <= limit {
            return;
        }
        let (mut downloads, _) = self.stored();
        downloads.retain(|f| f.size <= limit);
        let mut total: u64 = downloads.iter().map(|f| f.size).sum();
        for file in downloads {
            if total <= limit {
                break;
            }
            total -= file.size;
            self.drop_download(&file.hash);
        }
    }

    /// Removes a downloaded file; its message offers to download it again.
    fn drop_download(&self, hash: &str) {
        self.files.remove(hash);
        if let Some(known) = self.known_file(hash) {
            self.emit_file(&known.file, None);
        }
    }

    /// On startup: erases files nothing uses anymore, like those an older
    /// version left behind when their channel was deleted.
    fn sweep_files(&self) {
        let deleted_a_group = !self
            .store
            .keys_with_prefix(TOMBSTONE)
            .unwrap_or_default()
            .is_empty();
        let mut hashes: HashSet<String> = self
            .store
            .keys_with_prefix("fileref:")
            .unwrap_or_default()
            .into_iter()
            .map(|(key, _)| key.trim_start_matches("fileref:").to_string())
            .collect();
        // Files we have no note about come from a group that was deleted here.
        // Without one, something else is going on, so leave them alone.
        if deleted_a_group {
            hashes.extend(self.files.hashes());
        }
        self.forget_files(hashes);
    }

    fn known_file(&self, hash: &str) -> Option<KnownFile> {
        let noted = self.store.get(&format!("fileref:{hash}")).ok().flatten();
        noted
            .and_then(|json| serde_json::from_str(&json).ok())
            .or_else(|| {
                let files = self.secret_files.lock().unwrap();
                files.get(hash).cloned()
            })
    }

    /// The file on this computer: downloaded or copied in, or (for big files we
    /// sent) where it was when we sent it.
    fn local(&self, hash: &str) -> Option<Local> {
        if let Some(bytes) = self.files.in_memory(hash) {
            return Some(Local::Memory(bytes));
        }
        if self.files.has_complete(hash) {
            return Some(Local::Disk(self.files.complete(hash)));
        }
        let source = self.store.get(&format!("src:{hash}")).ok().flatten()?;
        let path = std::path::PathBuf::from(source);
        path.is_file().then_some(Local::Disk(path))
    }

    fn file_view(&self, file: &FileRef) -> FileView {
        let in_memory = self.is_secret(&file.hash);
        let partial = || {
            let place = self.place_for(&file.hash);
            self.files.partial_len(&file.hash, &place)
        };
        let (state, have) = if self.local(&file.hash).is_some() {
            (FileState::Ready, file.size)
        } else if let Some(have) = self.downloading.lock().unwrap().get(&file.hash) {
            (FileState::Downloading, *have)
        } else if self.wanted.lock().unwrap().contains(&file.hash) {
            (FileState::Waiting, partial())
        } else {
            (FileState::Remote, partial())
        };
        FileView {
            hash: file.hash.clone(),
            name: file.name.clone(),
            size: file.size,
            mime: file.mime.clone(),
            state,
            have,
            risky: files::is_risky(&file.name),
            in_memory,
        }
    }

    fn emit_file(&self, file: &FileRef, error: Option<String>) {
        let view = self.file_view(file);
        let avatar = self
            .state
            .lock()
            .unwrap()
            .avatars
            .values()
            .any(|f| f.hash == file.hash);
        if avatar && matches!(view.state, FileState::Ready) {
            self.emit(NodeEvent::Members);
        }
        self.emit(NodeEvent::File {
            hash: view.hash,
            state: view.state,
            have: view.have,
            size: view.size,
            error,
        });
    }

    /// Tries again for files we want, now that someone new may be online.
    fn retry_wanted(&self) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let wanted: Vec<String> = self.wanted.lock().unwrap().iter().cloned().collect();
        for hash in wanted {
            this.clone().fetch(hash);
        }
    }

    /// Downloads a file from whoever has it: the sender first, then anyone else
    /// who's connected.
    fn fetch(self: Arc<Self>, hash: String) {
        let Some(known) = self.known_file(&hash) else {
            return;
        };
        if self.local(&hash).is_some() {
            self.wanted.lock().unwrap().remove(&hash);
            return;
        }
        let place = self.place_for(&hash);
        let have = self.files.partial_len(&hash, &place);
        if matches!(place, Place::Memory) && have == 0 && !self.files.memory_fits(known.file.size) {
            self.wanted.lock().unwrap().remove(&hash);
            let full = room_in_memory(&self.files, &known.file.name, known.file.size);
            self.emit_file(&known.file, full.err().map(|e| e.to_string()));
            return;
        }
        {
            let mut downloading = self.downloading.lock().unwrap();
            if downloading.contains_key(&hash) {
                return;
            }
            downloading.insert(hash.clone(), have);
        }
        // People we're connected to are online for sure, so ask them first,
        // the sender before anyone else. Then try the sender anyway.
        let connected: Vec<String> = self.peers.lock().unwrap().keys().cloned().collect();
        let mut sources: Vec<String> = connected
            .iter()
            .filter(|k| **k == known.author)
            .cloned()
            .collect();
        sources.extend(connected.iter().filter(|k| **k != known.author).cloned());
        if !connected.contains(&known.author) {
            sources.push(known.author.clone());
        }
        sources.retain(|id| *id != self.me);

        tokio::spawn(async move {
            let file = known.file;
            self.emit_file(&file, None);
            let mut error = None;
            let mut done = false;
            for source in sources {
                if self.known_file(&file.hash).is_none() {
                    break; // deleted in the meantime
                }
                match self.fetch_from(&source, &file, &place).await {
                    Ok(Fetched::Done) => {
                        done = true;
                        break;
                    }
                    Ok(Fetched::NotHere) => {}
                    Err(e) => {
                        tracing::debug!("download of {} from {source} failed: {e:#}", file.name);
                        error.get_or_insert(format!("{e}"));
                    }
                }
            }
            self.downloading.lock().unwrap().remove(&file.hash);
            if self.known_file(&file.hash).is_none() {
                self.wanted.lock().unwrap().remove(&file.hash);
                self.files.remove(&file.hash);
                return;
            }
            if done {
                self.wanted.lock().unwrap().remove(&file.hash);
                self.emit_file(&file, None);
                self.make_room();
            } else {
                // Stays wanted; tried again when someone connects.
                self.emit_file(&file, error);
            }
        });
    }

    async fn fetch_from(
        &self,
        source: &str,
        file: &FileRef,
        place: &Place,
    ) -> anyhow::Result<Fetched> {
        let group = self.group_id().ok_or_else(|| anyhow!("not in a group"))?;
        // Someone we can't reach simply doesn't have it for now.
        let Some(addr) = self.addr_for(source) else {
            return Ok(Fetched::NotHere);
        };
        let Ok(Ok(conn)) = tokio::time::timeout(
            Duration::from_secs(15),
            self.endpoint.connect(addr, ALPN_FILES),
        )
        .await
        else {
            return Ok(Fetched::NotHere);
        };
        let (mut send, mut recv) = conn.open_bi().await?;
        files::write_request(
            &mut send,
            &Request {
                group,
                hash: file.hash.clone(),
                offset: self.files.partial_len(&file.hash, place),
            },
        )
        .await?;
        send.finish()?;

        let mut last = std::time::Instant::now();
        let receiving = files::receive(&mut recv, &self.files, file, place, |have| {
            self.downloading
                .lock()
                .unwrap()
                .insert(file.hash.clone(), have);
            if last.elapsed() > Duration::from_millis(250) {
                last = std::time::Instant::now();
                self.emit(NodeEvent::File {
                    hash: file.hash.clone(),
                    state: FileState::Downloading,
                    have,
                    size: file.size,
                    error: None,
                });
            }
        });
        let deleted = async {
            while self.known_file(&file.hash).is_some() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        let result = tokio::select! {
            result = receiving => result,
            () = deleted => Ok(Fetched::NotHere),
        };
        conn.close(0u32.into(), b"done");
        result
    }

    /// Answers file requests, but only from members, and only for files that
    /// were sent in this group.
    async fn serve_files(self: Arc<Self>, conn: Connection) -> anyhow::Result<()> {
        let remote = key_hex(&conn.remote_id());
        if !self.state.lock().unwrap().is_member(&remote) {
            conn.close(2u32.into(), b"not a member");
            bail!("refused files to {remote}");
        }
        let (mut send, mut recv) = conn.accept_bi().await?;
        let request = files::read_request(&mut recv).await?;
        let file = (Some(&request.group) == self.group_id().as_ref()
            && self.known_file(&request.hash).is_some())
        .then(|| self.local(&request.hash))
        .flatten();
        files::serve(&mut send, file, request.offset).await?;
        tokio::time::timeout(Duration::from_secs(30), conn.closed())
            .await
            .ok();
        Ok(())
    }

    fn require_manager(&self) -> anyhow::Result<()> {
        if self.state.lock().unwrap().can_manage(&self.me) {
            Ok(())
        } else {
            bail!("Only the owner and admins can do that.")
        }
    }

    fn emit(&self, event: NodeEvent) {
        let _ = self.events.send(event);
    }

    fn group_id(&self) -> Option<String> {
        self.store.get("group").ok().flatten()
    }

    fn pending_join(&self) -> Option<PendingJoin> {
        self.store
            .get("pending_join")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    fn read_marker(&self, channel: &str) -> i64 {
        self.store
            .get(&format!("read:{channel}"))
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    fn my_addr(&self) -> EndpointAddr {
        let mut addr = self.endpoint.addr();
        if addr.ip_addrs().next().is_none() {
            for socket in self.endpoint.bound_sockets() {
                if !socket.ip().is_unspecified() {
                    addr = addr.with_ip_addr(socket);
                }
            }
        }
        addr
    }

    fn save_addr(&self, addr: &EndpointAddr) {
        let id = key_hex(&addr.id);
        if id != self.me
            && let Ok(json) = serde_json::to_string(addr)
        {
            let _ = self.store.set(&format!("addr:{id}"), &json);
        }
    }

    fn addr_for(&self, id: &str) -> Option<EndpointAddr> {
        let saved = self
            .store
            .get(&format!("addr:{id}"))
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<EndpointAddr>(&s).ok());
        match (saved, self.options.network) {
            (Some(addr), _) => Some(addr),
            // On the internet, the key alone is enough: iroh looks up the rest.
            (None, Network::Internet) => parse_key(id).map(EndpointAddr::new),
            (None, Network::LocalOnly) => None,
        }
    }

    fn known_addrs(&self) -> Vec<EndpointAddr> {
        let members = self.state.lock().unwrap().member_ids();
        let mut addrs = vec![self.my_addr()];
        for (key, json) in self.store.keys_with_prefix("addr:").unwrap_or_default() {
            let id = key.trim_start_matches("addr:");
            if members.contains(id)
                && let Ok(addr) = serde_json::from_str(&json)
            {
                addrs.push(addr);
            }
        }
        addrs
    }

    fn reload_state(&self) {
        let Some(group) = self.group_id() else { return };
        let events = self.store.control_events().unwrap_or_default();
        let state = GroupState::build(&group, &events);
        // Done joining once the invite we're joining with is known. Being a
        // member isn't enough: coming back, we first see that we once were.
        if state.is_member(&self.me)
            && self
                .pending_join()
                .is_some_and(|p| state.has_arrived(&self.me, &p.token))
        {
            let _ = self.store.delete("pending_join");
        }
        // Leave a voice channel that was deleted.
        {
            let mut voice = self.voice.lock().unwrap();
            if voice
                .channel
                .as_ref()
                .is_some_and(|c| !state.channels.iter().any(|ch| ch.id == *c))
            {
                *voice = VoicePresence::default();
            }
        }
        // Files to let go of: from deleted channels, and replaced pictures.
        let mut unused: HashSet<String> = HashSet::new();
        for channel in &state.deleted_channels {
            for row in self
                .store
                .messages_with_files(Some(channel), None)
                .unwrap_or_default()
            {
                if let Body::Message { files, .. } = row.event.payload.body {
                    unused.extend(files.into_iter().map(|f| f.hash));
                }
            }
            if matches!(self.store.erase_channel(channel), Ok(n) if n > 0) {
                let _ = self.store.delete(&format!("read:{channel}"));
            }
        }
        let mut ended = Vec::new();
        for session in &state.ended_sessions {
            for row in self.store.session_messages(session).unwrap_or_default() {
                if let Body::Message { files, .. } = row.event.payload.body {
                    unused.extend(files.into_iter().map(|f| f.hash));
                }
            }
            if matches!(self.store.erase_session(session), Ok(true)) {
                ended.push(session.clone());
            }
        }
        // Profile pictures download by themselves, also ones missed before a restart.
        for (author, file) in &state.avatars {
            if self.local(&file.hash).is_none() {
                self.remember_file(file, author);
                self.wanted.lock().unwrap().insert(file.hash.clone());
            }
        }
        let old = std::mem::replace(&mut *self.state.lock().unwrap(), state);
        unused.extend(old.avatars.into_values().map(|f| f.hash));
        {
            let state = self.state.lock().unwrap();
            for file in state.avatars.values() {
                unused.remove(&file.hash);
            }
        }
        self.forget_files(unused);
        for session in ended {
            self.emit(NodeEvent::SessionErased { session });
        }
    }

    /// Writes, signs and stores a new event of ours, then sends it to everyone connected.
    fn write(&self, body: Body) -> anyhow::Result<Event> {
        self.write_after(body, 0)
    }

    /// Like [`Inner::write`], dated later than `ts` even if our clock is behind.
    fn write_after(&self, body: Body, ts: i64) -> anyhow::Result<Event> {
        let group = self
            .group_id()
            .ok_or_else(|| anyhow!("Join or create a group first."))?;
        let is_message = matches!(body, Body::Message { .. });
        let about_message = body.target().is_some();
        let left = self.left_at(&group);
        // Edits, deletions and pins go with their message.
        let session = if is_message {
            let state = self.state.lock().unwrap();
            state.group.as_ref().and_then(|g| g.anonymous.clone())
        } else {
            body.target()
                .and_then(|id| self.store.message(id).ok().flatten())
                .and_then(|row| row.event.payload.session)
        };
        let payload = Payload {
            v: if session.is_some() {
                ANONYMOUS_VERSION
            } else {
                FORMAT_VERSION
            },
            author: self.me.clone(),
            seq: self.store.next_seq(&self.me)?.max(left.seq + 1),
            ts: match body {
                Body::Anonymous { .. } => 0,
                _ => now_ms().max(ts + 1).max(left.ts + 1),
            },
            group,
            body,
            session,
        };
        let event = SignedEvent::create(&self.secret, &payload).verify()?;
        self.store.insert(&event, now_ms())?;
        if about_message {
            self.apply_change(&event);
        } else if !is_message {
            self.reload_state();
            self.emit(NodeEvent::Group);
            self.emit(NodeEvent::Channels);
            self.emit(NodeEvent::Members);
        }
        let peers: Vec<String> = self.peers.lock().unwrap().keys().cloned().collect();
        for peer in peers {
            self.push_author(&peer, &self.me);
        }
        self.hang_up_on_removed();
        self.finish_if_deleted();
        Ok(event)
    }

    /// An edit, deletion or pin just got stored: act on it and tell the UI.
    fn apply_change(&self, event: &Event) {
        let Some(id) = event.payload.body.target() else {
            return;
        };
        if let Body::Delete { channel, .. } = &event.payload.body {
            let author = &event.payload.author;
            let mut files = HashSet::new();
            if let Ok(Some(row)) = self.store.message(id)
                && row.event.payload.author == *author
                && let Body::Message { files: sent, .. } = row.event.payload.body
            {
                files.extend(sent.into_iter().map(|f| f.hash));
            }
            if matches!(self.store.erase_message(author, id), Ok(true)) {
                self.forget_files(files);
                self.emit(NodeEvent::Removed {
                    channel: channel.clone(),
                    id: id.to_string(),
                });
            }
        } else if let Ok(Some(row)) = self.store.message(id)
            && let Some(message) = self.view(&row)
        {
            self.emit(NodeEvent::Changed { message });
        }
    }

    /// A message's text and mentions as they are now, and when they last changed.
    fn current(&self, row: &StoredEvent) -> Option<(String, Vec<String>, Option<i64>)> {
        let p = &row.event.payload;
        let Body::Message { text, mentions, .. } = &p.body else {
            return None;
        };
        if let Ok(Some(edit)) = self.store.latest_edit(&p.author, &row.event.id)
            && let Body::Edit { text, mentions, .. } = edit.event.payload.body
        {
            return Some((text, mentions, Some(edit.event.payload.ts)));
        }
        Some((text.clone(), mentions.clone(), None))
    }

    fn view(&self, row: &StoredEvent) -> Option<MessageView> {
        let p = &row.event.payload;
        let Body::Message {
            channel,
            files: attached,
            replies,
            ..
        } = &p.body
        else {
            return None;
        };
        // Looked up before taking the state lock.
        let (text, mentions, edited) = self.current(row)?;
        let quoted: Vec<(String, Option<(StoredEvent, String)>)> = replies
            .iter()
            .take(MAX_REPLIES)
            .map(|id| {
                let found = self.store.message(id).ok().flatten().and_then(|row| {
                    let (text, ..) = self.current(&row)?;
                    Some((row, text))
                });
                (id.clone(), found)
            })
            .collect();
        let pins = self.store.pins_of(&row.event.id).unwrap_or_default();
        let state = self.state.lock().unwrap();
        let name = state.author_name(&p.author, p.ts)?.clone();
        // The last member to pin or unpin it decides.
        let pinned = pins
            .iter()
            .rfind(|pin| state.is_member(&pin.event.payload.author))
            .is_some_and(|pin| matches!(pin.event.payload.body, Body::Pin { pinned: true, .. }));
        let replies = quoted
            .into_iter()
            .map(|(id, row)| {
                let found = row.and_then(|(row, text)| {
                    let q = &row.event.payload;
                    match &q.body {
                        Body::Message {
                            channel: c, files, ..
                        } if c == channel => {
                            let author = Author {
                                id: q.author.clone(),
                                name: state.author_name(&q.author, q.ts)?.clone(),
                            };
                            Some((author, quote(&text), files.len()))
                        }
                        _ => None,
                    }
                });
                match found {
                    Some((author, text, files)) => ReplyView {
                        id,
                        author: Some(author),
                        text,
                        files,
                    },
                    None => ReplyView {
                        id,
                        author: None,
                        text: String::new(),
                        files: 0,
                    },
                }
            })
            .collect();
        let mentions: Vec<String> = mentions
            .iter()
            .filter(|m| state.members.contains_key(*m))
            .cloned()
            .collect();
        Some(MessageView {
            id: row.event.id.clone(),
            channel: channel.clone(),
            author: Author {
                id: p.author.clone(),
                name,
            },
            text,
            ts: p.ts,
            received_at: row.received_at,
            late: p.author != self.me && row.received_at - p.ts > LATE_AFTER_MS,
            mine: p.author == self.me,
            files: attached.iter().map(|f| self.file_view(f)).collect(),
            replies,
            mentions_me: mentions.contains(&self.me),
            mentions,
            edited,
            pinned,
            session: p.session.clone(),
        })
    }

    /// Sends `peer` everything `author` wrote that it doesn't have yet.
    fn push_author(&self, peer: &str, author: &str) {
        let (mut after, tx) = {
            let peers = self.peers.lock().unwrap();
            let Some(p) = peers.get(peer) else { return };
            (p.have.get(author).copied().unwrap_or(0), p.tx.clone())
        };
        loop {
            let rows = self
                .store
                .by_author_after(author, after, BATCH)
                .unwrap_or_default();
            let Some(&(last_seq, _)) = rows.last() else {
                break;
            };
            let full = rows.len() == BATCH;
            let (mut events, mut erased) = (Vec::new(), Vec::new());
            for (_, row) in rows {
                match row {
                    Outgoing::Event(e) => events.push(e),
                    Outgoing::Erased(slot) => {
                        // A deleted message goes with its author's signed
                        // deletion, which is what makes the peer believe it.
                        // (Getting that twice does no harm.)
                        let id = slot.message.as_ref().unwrap_or(&slot.id);
                        if let Ok(Some(proof)) = self.store.deletion(&slot.author, id) {
                            events.push(proof.event.signed);
                        }
                        erased.push(slot);
                    }
                }
            }
            if tx.try_send(Frame::Events { events, erased }).is_err() {
                // The peer is far behind or gone. Drop the connection;
                // reconnecting starts a clean catch-up.
                if let Some(p) = self.peers.lock().unwrap().get(peer) {
                    p.conn.close(1u32.into(), b"too slow");
                }
                return;
            }
            after = last_seq;
            if let Some(p) = self.peers.lock().unwrap().get_mut(peer) {
                let have = p.have.entry(author.to_string()).or_insert(0);
                *have = (*have).max(after);
            }
            if !full {
                break;
            }
        }
    }

    fn ingest(&self, signed: SignedEvent, from: &str) {
        let Ok(event) = signed.verify() else { return };
        if Some(&event.payload.group) != self.group_id().as_ref() {
            return;
        }
        let author = event.payload.author.clone();
        let seq = event.payload.seq;
        let erasable = matches!(
            event.payload.body,
            Body::Message { .. }
                | Body::Channel { .. }
                | Body::RenameChannel { .. }
                | Body::Edit { .. }
                | Body::Delete { .. }
                | Body::Pin { .. }
        );
        let channel_gone = erasable
            && event
                .payload
                .body
                .channel()
                .is_some_and(|c| self.state.lock().unwrap().deleted_channels.contains(c));
        // The message (or the one this edits) was deleted by its author, and
        // this copy of it arrived later.
        let message_gone = match &event.payload.body {
            Body::Message { .. } => self.is_deleted(&author, &event.id),
            Body::Edit { message, .. } => self.is_deleted(&author, message),
            _ => false,
        };
        let session = event.payload.session.clone();
        let session_ended = session.filter(|s| self.has_ended(s));
        let deleted = channel_gone || message_gone || session_ended.is_some();
        // Something that's gone: keep only that the slot exists.
        let fresh = if deleted {
            let slot = if let Some(session) = &session_ended {
                ErasedSlot::anonymous(&author, seq, session)
            } else {
                ErasedSlot {
                    author: author.clone(),
                    seq,
                    id: event.id.clone(),
                    channel: event.payload.body.channel().unwrap_or_default().to_string(),
                    message: match &event.payload.body {
                        Body::Edit { message, .. } => Some(message.clone()),
                        _ => None,
                    },
                    session: event.payload.session.clone(),
                }
            };
            matches!(self.store.insert_erased(&slot, now_ms()), Ok(true))
        } else {
            matches!(self.store.insert(&event, now_ms()), Ok(true))
        };
        self.peer_has(from, &author, seq);
        if !fresh {
            return;
        }

        if deleted {
            // nothing to show
        } else if let Body::Message {
            files: attached, ..
        } = &event.payload.body
        {
            let auto = self.file_settings.lock().unwrap().auto;
            for file in attached {
                if event.payload.session.is_some() {
                    self.remember_secret(file, &author);
                } else {
                    self.remember_file(file, &author);
                }
                if auto.wants(file) && self.local(&file.hash).is_none() {
                    self.wanted.lock().unwrap().insert(file.hash.clone());
                }
            }
            let row = StoredEvent {
                rid: 0,
                event,
                received_at: now_ms(),
            };
            if let Some(message) = self.view(&row) {
                self.emit(NodeEvent::Message { message });
            }
        } else if event.payload.body.target().is_some() {
            self.apply_change(&event);
        } else {
            if let Body::Avatar { file: Some(file) } = &event.payload.body {
                self.remember_file(file, &author);
                if self.local(&file.hash).is_none() {
                    self.wanted.lock().unwrap().insert(file.hash.clone());
                    self.retry_wanted();
                }
            }
            self.reload_state();
            self.emit(NodeEvent::Group);
            self.emit(NodeEvent::Channels);
            self.emit(NodeEvent::Members);
        }

        self.pass_on(from, &author);
        self.hang_up_on_removed();
        self.finish_if_deleted();
        self.finish_if_removed(false);
        self.retry_wanted();
    }

    /// Whether an anonymity mode session is over.
    fn has_ended(&self, session: &str) -> bool {
        let state = self.state.lock().unwrap();
        state.ended_sessions.contains(session)
    }

    /// Whether `author` deleted their message `id`.
    fn is_deleted(&self, author: &str, id: &str) -> bool {
        matches!(self.store.deletion(author, id), Ok(Some(_)))
    }

    /// A peer tells us a slot was erased. Only believed for deleted channels,
    /// anonymity mode sessions that are over, and messages whose author signed a deletion, and a real event for
    /// the same slot always wins over it.
    fn ingest_erased(&self, slot: ErasedSlot, from: &str) {
        let ended = slot.session.as_ref().filter(|s| self.has_ended(s));
        let session_ended = ended.is_some();
        let slot = match ended {
            Some(session) => ErasedSlot::anonymous(&slot.author, slot.seq, session),
            None => slot,
        };
        let channel_gone = self
            .state
            .lock()
            .unwrap()
            .deleted_channels
            .contains(&slot.channel);
        let id = slot.message.as_ref().unwrap_or(&slot.id);
        if !session_ended && !channel_gone && !self.is_deleted(&slot.author, id) {
            return;
        }
        let fresh = matches!(self.store.insert_erased(&slot, now_ms()), Ok(true));
        self.peer_has(from, &slot.author, slot.seq);
        if fresh {
            self.pass_on(from, &slot.author);
        }
    }

    fn peer_has(&self, peer: &str, author: &str, seq: u64) {
        if let Some(p) = self.peers.lock().unwrap().get_mut(peer) {
            let have = p.have.entry(author.to_string()).or_insert(0);
            if seq == *have + 1 {
                *have = seq;
            }
        }
    }

    /// Sends what `author` wrote to everyone connected except `from`.
    fn pass_on(&self, from: &str, author: &str) {
        let others: Vec<String> = self
            .peers
            .lock()
            .unwrap()
            .keys()
            .filter(|k| *k != from)
            .cloned()
            .collect();
        for peer in others {
            self.push_author(&peer, author);
        }
    }

    /// After the owner deletes the group: erase everything, keeping only the
    /// signed deletion so members who were offline learn about it later.
    fn finish_if_deleted(&self) {
        let (deleted, name, owner) = {
            let state = self.state.lock().unwrap();
            (
                state.deleted,
                state.group.as_ref().map(|g| g.name.clone()),
                state.group.as_ref().map(|g| g.created_by.clone()),
            )
        };
        let (true, Some(group), Some(owner)) = (deleted, self.group_id(), owner) else {
            return;
        };
        let Some(proof) = self
            .store
            .control_events()
            .unwrap_or_default()
            .into_iter()
            .find(|e| e.event.payload.author == owner && e.event.payload.body == Body::DeleteGroup)
        else {
            return;
        };
        self.erase_group();
        if let Ok(json) = serde_json::to_string(&proof.event.signed) {
            let _ = self.store.set(&format!("{TOMBSTONE}{group}"), &json);
        }
        let _ = self.store.set("deleted_group", &name.unwrap_or_default());
        self.leave_everyone(b"group deleted");
    }

    /// Erases the group and its files from this computer.
    fn erase_group(&self) {
        let _ = self.store.wipe(&[TOMBSTONE, LEFT_AT]);
        self.wanted.lock().unwrap().clear();
        self.secret_files.lock().unwrap().clear();
        self.files.clear_memory();
        for hash in self.files.hashes() {
            self.files.remove(&hash);
        }
        *self.state.lock().unwrap() = GroupState::default();
        *self.voice.lock().unwrap() = VoicePresence::default();
    }

    /// Hangs up on everyone, after the group is gone from this computer.
    fn leave_everyone(&self, why: &'static [u8]) {
        let peers = self
            .peers
            .lock()
            .unwrap()
            .values()
            .map(|p| p.conn.clone())
            .collect();
        hang_up_soon(peers, 4, why);
        self.emit(NodeEvent::Group);
        self.emit(NodeEvent::Channels);
        self.emit(NodeEvent::Members);
    }

    fn left_at(&self, group: &str) -> LeftAt {
        self.store
            .get(&format!("{LEFT_AT}{group}"))
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    /// If we were removed, the group is erased here. A removal from before we
    /// joined again doesn't count, unless the person who invited us says the
    /// invite is no good (`refused`).
    fn finish_if_removed(&self, refused: bool) {
        let Some(group) = self.group_id() else { return };
        let (gone, name) = {
            let state = self.state.lock().unwrap();
            let Some(gone) = state.removed.get(&self.me).cloned() else {
                return;
            };
            (gone, state.group.as_ref().map(|g| g.name.clone()))
        };
        let came_back = self
            .store
            .control_events()
            .unwrap_or_default()
            .iter()
            .any(|e| {
                let p = &e.event.payload;
                p.author == self.me && p.ts > gone.ts && matches!(p.body, Body::Join { .. })
            });
        if came_back && !refused {
            return;
        }
        let left = LeftAt {
            seq: self.store.next_seq(&self.me).unwrap_or(1) - 1,
            ts: gone.ts,
        };
        self.erase_group();
        if let Ok(json) = serde_json::to_string(&left) {
            let _ = self.store.set(&format!("{LEFT_AT}{group}"), &json);
        }
        let _ = self.store.set("removed_from", &name.unwrap_or_default());
        self.leave_everyone(b"removed");
    }

    /// What shows `who` that they were removed: the events that decide who's
    /// in the group and who's an admin, up to the removal. Nothing newer.
    fn removal_proof(&self, who: &str) -> Option<Frame> {
        let last = self.state.lock().unwrap().removed.get(who)?.event.clone();
        let all = self.store.control_events().ok()?;
        let until = all.iter().position(|e| e.event.id == last)?;
        let used: HashSet<String> = all[..until]
            .iter()
            .filter_map(|e| match &e.event.payload.body {
                Body::Join { token, .. } => Some(token_hash(token)),
                _ => None,
            })
            .collect();
        let events = all
            .into_iter()
            .take(until + 1)
            .filter(|e| match &e.event.payload.body {
                Body::Invite { token_hash, .. } => used.contains(token_hash),
                body => decides_membership(body),
            })
            .map(|e| e.event.signed)
            .collect();
        Some(Frame::Events {
            events,
            erased: Vec::new(),
        })
    }

    /// Tells connected people who were just removed, and stops talking to them.
    fn hang_up_on_removed(&self) {
        let removed: Vec<String> = {
            let state = self.state.lock().unwrap();
            let peers = self.peers.lock().unwrap();
            peers
                .keys()
                .filter(|id| state.removed.contains_key(*id))
                .cloned()
                .collect()
        };
        let mut conns = Vec::new();
        for id in removed {
            let proof = self.removal_proof(&id);
            // Off the list at once, so nothing written from now on reaches them.
            if let Some(peer) = self.peers.lock().unwrap().remove(&id) {
                if let Some(proof) = proof {
                    let _ = peer.tx.try_send(proof);
                }
                conns.push(peer.conn);
            }
        }
        if !conns.is_empty() {
            hang_up_soon(conns, 5, b"removed");
            self.emit(NodeEvent::Members);
            self.emit(NodeEvent::Voice);
        }
    }

    /// Connects to members we're not connected to (and, while joining, the inviter).
    fn dial_missing(self: Arc<Self>) {
        let Some(group) = self.group_id() else { return };
        let _ = group;
        let mut targets: Vec<(String, Option<String>)> = Vec::new();
        {
            let state = self.state.lock().unwrap();
            let peers = self.peers.lock().unwrap();
            if !state.is_member(&self.me) {
                if let Some(pending) = self.pending_join()
                    && !peers.contains_key(&pending.inviter)
                {
                    targets.push((pending.inviter, Some(pending.token)));
                }
            } else {
                // Still holding an invite: we were a member before, and the
                // person who invited us needs to see it to let us back in.
                let pending = self.pending_join();
                for id in state.members.keys() {
                    if *id != self.me && !peers.contains_key(id) {
                        let token = pending
                            .as_ref()
                            .filter(|p| p.inviter == *id)
                            .map(|p| p.token.clone());
                        targets.push((id.clone(), token));
                    }
                }
            }
        }
        for (id, token) in targets {
            if !self.dialing.lock().unwrap().insert(id.clone()) {
                continue;
            }
            let Some(addr) = self.addr_for(&id) else {
                self.dialing.lock().unwrap().remove(&id);
                continue;
            };
            let inner = self.clone();
            tokio::spawn(async move {
                let attempt = tokio::time::timeout(
                    Duration::from_secs(15),
                    inner.endpoint.connect(addr, ALPN),
                )
                .await;
                match attempt {
                    Ok(Ok(conn)) => {
                        inner.dialing.lock().unwrap().remove(&id);
                        if let Err(e) = inner.clone().run_connection(conn, true, token).await {
                            tracing::debug!("connection to {id} ended: {e:#}");
                        }
                    }
                    _ => {
                        inner.dialing.lock().unwrap().remove(&id);
                    }
                }
            });
        }
    }

    async fn run_connection(
        self: Arc<Self>,
        conn: Connection,
        i_dialed: bool,
        token: Option<String>,
    ) -> anyhow::Result<()> {
        let remote = key_hex(&conn.remote_id());
        let (mut send, mut recv) = if i_dialed {
            conn.open_bi().await?
        } else {
            conn.accept_bi().await?
        };

        // Someone still in a group we deleted: tell them, then hang up.
        let first = if i_dialed {
            None
        } else {
            let frame = read_frame(&mut recv).await?;
            if let Frame::Hello { group, .. } = &frame
                && let Some(proof) = self
                    .store
                    .get(&format!("{TOMBSTONE}{group}"))?
                    .and_then(|json| serde_json::from_str::<SignedEvent>(&json).ok())
            {
                write_frame(
                    &mut send,
                    &Frame::Events {
                        events: vec![proof],
                        erased: Vec::new(),
                    },
                )
                .await?;
                send.finish()?;
                tokio::time::timeout(Duration::from_secs(5), conn.closed())
                    .await
                    .ok();
                return Ok(());
            }
            Some(frame)
        };

        let group = self.group_id().ok_or_else(|| anyhow!("not in a group"))?;
        let mine = Frame::Hello {
            v: PROTOCOL_VERSION,
            group: group.clone(),
            token,
            have: self.store.version_vector()?,
            addrs: self.known_addrs(),
            caps: [CAP_VOICE, CAP_SHARED, CAP_SCREEN]
                .map(String::from)
                .to_vec(),
        };
        let theirs = match first {
            Some(frame) => frame,
            None => {
                write_frame(&mut send, &mine).await?;
                read_frame(&mut recv).await?
            }
        };
        if let Frame::Events { events, .. } = theirs {
            // They deleted the group, or we were removed from it. Only what
            // proves that is accepted here.
            let refused = self.pending_join().is_some_and(|p| p.inviter == remote);
            for signed in events {
                if signed.verify().is_ok_and(|e| {
                    e.payload.body == Body::DeleteGroup || decides_membership(&e.payload.body)
                }) {
                    self.ingest(signed, &remote);
                }
            }
            self.finish_if_removed(refused);
            conn.close(0u32.into(), b"bye");
            return Ok(());
        }
        let Frame::Hello {
            v,
            group: their_group,
            token: their_token,
            have,
            addrs,
            caps,
        } = theirs
        else {
            bail!("expected hello");
        };
        let voice_capable = caps.iter().any(|c| c == CAP_VOICE);
        let hears_shared = caps.iter().any(|c| c == CAP_SHARED);
        let sees_screens = caps.iter().any(|c| c == CAP_SCREEN);

        // Who may connect: members, someone holding a valid invite, or (while
        // we're joining) the person who invited us.
        let allowed = {
            let state = self.state.lock().unwrap();
            let pending = self.pending_join();
            v == PROTOCOL_VERSION
                && their_group == group
                && (state.is_member(&remote)
                    || (!i_dialed
                        && their_token
                            .as_deref()
                            .is_some_and(|t| state.invite_usable(t, &remote, now_ms())))
                    || (i_dialed && pending.is_some_and(|p| p.inviter == remote)))
        };
        if !allowed {
            if !i_dialed
                && their_group == group
                && let Some(proof) = self.removal_proof(&remote)
            {
                write_frame(&mut send, &proof).await?;
                send.finish()?;
                tokio::time::timeout(Duration::from_secs(5), conn.closed())
                    .await
                    .ok();
                return Ok(());
            }
            conn.close(2u32.into(), b"not a member");
            bail!("refused {remote}");
        }
        if !i_dialed {
            write_frame(&mut send, &mine).await?;
        }
        for addr in &addrs {
            self.save_addr(addr);
        }

        // Register, keeping one connection per peer. If two exist (both sides
        // dialed at once), both ends keep the one dialed by the lower key.
        let conn_id = self.next_conn.fetch_add(1, Ordering::Relaxed);
        let (tx, mut rx) = mpsc::channel::<Frame>(PEER_QUEUE);
        {
            let mut peers = self.peers.lock().unwrap();
            if let Some(existing) = peers.get(&remote) {
                let dialer = |me_dialed: bool| {
                    if me_dialed {
                        self.me.clone()
                    } else {
                        remote.clone()
                    }
                };
                let keep_existing = dialer(existing.i_dialed) < dialer(i_dialed);
                if keep_existing {
                    drop(peers);
                    conn.close(3u32.into(), b"duplicate");
                    return Ok(());
                }
                existing.conn.close(3u32.into(), b"duplicate");
            }
            peers.insert(
                remote.clone(),
                Peer {
                    conn_id,
                    i_dialed,
                    conn: conn.clone(),
                    tx: tx.clone(),
                    have,
                    voice_capable,
                    hears_shared,
                    sees_screens,
                    voice: VoicePresence::default(),
                },
            );
        }
        self.emit(NodeEvent::Members);
        if voice_capable {
            // Tell them where we are in voice, and listen for their audio.
            let mine = self.voice.lock().unwrap().clone();
            if mine.channel.is_some() {
                let _ = tx.try_send(Frame::Voice(mine));
            }
            if let Some(this) = self.this.upgrade() {
                let (conn, remote) = (conn.clone(), remote.clone());
                if sees_screens {
                    let (this, conn, remote) = (this.clone(), conn.clone(), remote.clone());
                    tokio::spawn(async move { this.read_screen(conn, remote).await });
                }
                tokio::spawn(async move { this.read_audio(conn, remote).await });
            }
        }

        let writer = tokio::spawn(async move {
            while let Some(frame) = rx.recv().await {
                if write_frame(&mut send, &frame).await.is_err() {
                    break;
                }
            }
        });

        // Catch the peer up on everything it's missing.
        for author in self.store.version_vector()?.keys() {
            self.push_author(&remote, author);
        }

        let result = loop {
            match read_frame(&mut recv).await {
                Ok(Frame::Events { events, erased }) => {
                    for event in events {
                        self.ingest(event, &remote);
                    }
                    for slot in erased {
                        self.ingest_erased(slot, &remote);
                    }
                }
                Ok(Frame::Voice(presence)) => self.peer_voice(&remote, conn_id, presence),
                Ok(Frame::Typing { channel }) => self.peer_typing(&remote, channel),
                Ok(Frame::Watch { seen }) => self.peer_watches(&remote, &conn, seen),
                Ok(Frame::Hello { .. } | Frame::Unknown) => {}
                Err(e) => break Err(e),
            }
        };

        writer.abort();
        let removed = {
            let mut peers = self.peers.lock().unwrap();
            if peers.get(&remote).is_some_and(|p| p.conn_id == conn_id) {
                peers.remove(&remote);
                true
            } else {
                false
            }
        };
        if removed {
            self.viewers.lock().unwrap().remove(&remote);
            self.emit(NodeEvent::Members);
            self.emit(NodeEvent::Voice);
        }
        conn.close(0u32.into(), b"bye");
        result
    }
}

/// A complete file in WIRED's folder. Sorts by when it was finished.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Stored {
    finished: std::time::SystemTime,
    hash: String,
    size: u64,
}

/// The events that say who's in the group, and who may remove whom.
fn decides_membership(body: &Body) -> bool {
    matches!(
        body,
        Body::Genesis { .. }
            | Body::Invite { .. }
            | Body::Join { .. }
            | Body::Role { .. }
            | Body::Remove { .. }
    )
}

/// Gives queued frames a moment to go out, then hangs up.
fn hang_up_soon(conns: Vec<Connection>, code: u32, why: &'static [u8]) {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            for conn in conns {
                conn.close(code.into(), why);
            }
        });
    }
}

/// An app's name as shown to everyone: one short line.
fn app_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    clean.trim().chars().take(MAX_APP_NAME).collect()
}

/// Whether a file of this size may be kept in memory, for anonymity mode.
fn room_in_memory(files: &FileStore, name: &str, size: u64) -> anyhow::Result<()> {
    if size > MAX_IN_MEMORY {
        bail!("{name} is over 100 MB, too big for anonymity mode.");
    }
    if !files.memory_fits(size) {
        bail!("There's no room left for {name}. Anonymity mode keeps up to 500 MB of files.");
    }
    Ok(())
}

/// Lower case and without accents, for searching.
fn plain(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The start of a message's text on one line, for reply quotes.
fn quote(text: &str) -> String {
    const QUOTE_CHARS: usize = 120;
    let one_line = hide_spoilers(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one_line.chars().count() > QUOTE_CHARS {
        let cut: String = one_line.chars().take(QUOTE_CHARS).collect();
        format!("{}…", cut.trim_end())
    } else {
        one_line
    }
}

/// What kind of picture `bytes` really is, going by its first bytes, if it's
/// one a profile picture can be.
fn avatar_mime(bytes: &[u8]) -> Option<&'static str> {
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    AVATAR_MIMES.contains(&mime).then_some(mime)
}

/// `||secret||` becomes `[spoiler]`, so a quote never shows what's hidden,
/// even when it's cut short in the middle of one.
fn hide_spoilers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("||") {
        let after = &rest[open + 2..];
        match after.find("||") {
            Some(close) if close > 0 => {
                out.push_str(&rest[..open]);
                out.push_str("[spoiler]");
                rest = &after[close + 2..];
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// Members named with @name in `text` (not `me`). A name counts when it's
/// followed by a space, punctuation or the end, so "@ana" doesn't match
/// "@anabel". Case doesn't matter.
fn mentioned(text: &str, members: &BTreeMap<String, String>, me: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for (key, name) in members {
        if key == me || name.is_empty() {
            continue;
        }
        let needle = format!("@{}", name.to_lowercase());
        let hit = lower.match_indices(&needle).any(|(at, _)| {
            let before_ok = lower[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let after_ok = lower[at + needle.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            before_ok && after_ok
        });
        if hit && found.len() < MAX_MENTIONS {
            found.push(key.clone());
        }
    }
    found
}

#[cfg(test)]
mod quote_tests {
    use super::*;

    #[test]
    fn quotes_hide_spoilers() {
        assert_eq!(quote("the end: ||they win|| ok"), "the end: [spoiler] ok");
        assert_eq!(quote("a || b"), "a || b");
        let long = format!("{} ||{}||", "x".repeat(110), "secret ".repeat(5));
        assert!(!quote(&long).contains("secret"));
    }
}
