//! Files sent in messages.
//!
//! A message only carries a [`FileRef`]: name, size, type and the file's BLAKE3
//! hash. The bytes travel separately, on their own connection, when someone
//! asks for them. Small files are fetched as soon as the message arrives, so
//! previews show right away; bigger ones only when someone clicks Download.
//! There's no size limit: a 50 GB file is streamed straight from the sender's
//! disk, and an interrupted download picks up where it stopped.
//!
//! Anyone who has the whole file can pass it on, not only the person who sent
//! it. Whoever receives it checks the hash, so nobody along the way can swap
//! the contents.
//!
//! When a message, channel or group is deleted, WIRED's own copies of its files
//! go too, unless another message still has the same file. Originals the sender
//! shared from their own folders, and copies people saved elsewhere, are never
//! touched.
//!
//! Files sent in anonymity mode are kept in memory, encrypted (see
//! [`crate::sealed`]), and never written to disk unless someone saves them. Ones
//! too big for that can't be sent in it.

use std::{
    collections::HashMap,
    fs,
    io::{Read, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, anyhow, bail};
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::sealed::Sealed;

/// Identifies the file transfer protocol during the connection handshake.
pub const ALPN_FILES: &[u8] = b"wired/files/1";
/// Files up to this size download by themselves, for previews.
pub const AUTO_DOWNLOAD: u64 = 10 * 1024 * 1024;
/// Files up to this size are copied into WIRED's folder when sent. Bigger ones
/// are shared from where they are, so a 50 GB file isn't duplicated.
pub const COPY_LIMIT: u64 = 100 * 1024 * 1024;
/// The biggest file kept in memory in anonymity mode, and the most in total.
pub const MAX_IN_MEMORY: u64 = 100 * 1024 * 1024;
pub const MEMORY_LIMIT: u64 = 500 * 1024 * 1024;
pub const MAX_FILES_PER_MESSAGE: usize = 10;
pub const MAX_FILE_NAME: usize = 255;

/// A file attached to a message.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    /// BLAKE3 of the contents, hex.
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// Like `image/png`. Only a hint for how to show it.
    pub mime: String,
}

impl FileRef {
    pub fn within_limits(&self) -> bool {
        self.hash.len() == 64
            && self.hash.bytes().all(|b| b.is_ascii_hexdigit())
            && !self.name.is_empty()
            && self.name.chars().count() <= MAX_FILE_NAME
            && self.mime.len() <= 100
    }
}

/// Which files download by themselves when a message arrives.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutoDownload {
    /// Everything up to [`AUTO_DOWNLOAD`].
    #[default]
    Small,
    /// Pictures up to [`AUTO_DOWNLOAD`].
    Pictures,
    Nothing,
}

impl AutoDownload {
    pub fn wants(self, file: &FileRef) -> bool {
        file.size <= AUTO_DOWNLOAD
            && match self {
                AutoDownload::Small => true,
                AutoDownload::Pictures => file.mime.starts_with("image/"),
                AutoDownload::Nothing => false,
            }
    }
}

/// How this computer keeps files. Each person chooses their own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct FileSettings {
    pub auto: AutoDownload,
    /// The most that downloads may take up, in bytes. None: no limit.
    pub limit: Option<u64>,
}

impl Default for FileSettings {
    fn default() -> Self {
        Self {
            auto: AutoDownload::default(),
            limit: Some(2 * 1024 * 1024 * 1024),
        }
    }
}

/// What's in WIRED's folder, in bytes.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Storage {
    pub downloads: u64,
    /// WIRED's copies of files you sent. Never removed to make room.
    pub sent: u64,
}

/// Request on a file connection: "send me `hash`, starting at byte `offset`".
#[derive(Serialize, Deserialize, Debug)]
pub(crate) struct Request {
    pub group: String,
    pub hash: String,
    pub offset: u64,
}

/// Hashes a file on disk. Uses every core, so big files go quickly.
pub fn hash_file(path: &Path) -> anyhow::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher
        .update_mmap_rayon(path)
        .with_context(|| format!("couldn't read {}", path.display()))?;
    Ok(hasher.finalize().to_hex().to_string())
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn mime_for(name: &str) -> String {
    mime_guess::from_path(name)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .to_string()
}

/// Kinds of file that run something when opened. WIRED only offers to save
/// these, never to open them.
const RISKY: &[&str] = &[
    "exe", "msi", "msix", "bat", "cmd", "com", "scr", "pif", "cpl", "msc", "ps1", "psm1", "vbs",
    "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "jar", "sh", "bash", "zsh",
    "fish", "csh", "run", "bin", "appimage", "desktop", "deb", "rpm", "apk", "app", "dmg", "pkg",
    "command", "py", "pyw", "pl", "rb", "dll", "so", "sys", "iso", "img",
];

pub fn is_risky(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    // No extension at all could be a program too.
    ext.is_none_or(|e| RISKY.contains(&e.as_str()))
}

/// A file name that's safe to show and to save as: no folders, no control
/// characters.
pub fn clean_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_FILE_NAME)
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned
    }
}

fn is_hash(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where a file is put under its real name so another app can open it.
/// `hash` must be a full hash.
pub fn open_dir(hash: &str) -> PathBuf {
    std::env::temp_dir().join("wired-open").join(&hash[..16])
}

/// Where WIRED keeps files: complete ones are named by their hash, and
/// downloads in progress end in `.part`.
#[derive(Clone, Debug)]
pub struct FileStore {
    dir: PathBuf,
    /// Files from anonymity mode.
    memory: Arc<Mutex<Memory>>,
}

#[derive(Debug, Default)]
struct Memory {
    complete: HashMap<String, Arc<Sealed>>,
    /// Downloads in progress, with the size they'll have.
    partial: HashMap<String, (u64, Sealed)>,
}

/// A file on this computer.
#[derive(Clone, Debug)]
pub enum Local {
    Disk(PathBuf),
    Memory(Arc<Sealed>),
}

impl Local {
    pub fn size(&self) -> std::io::Result<u64> {
        Ok(match self {
            Local::Disk(path) => fs::metadata(path)?.len(),
            Local::Memory(bytes) => bytes.len() as u64,
        })
    }

    /// The first `max` bytes, as text if it is text.
    pub fn head_text(&self, max: usize) -> anyhow::Result<Option<String>> {
        match self {
            Local::Disk(path) => head_text(path, max),
            Local::Memory(bytes) => Ok(as_text(&bytes.read(0..max))),
        }
    }

    /// Writes a copy somewhere the person chose.
    pub fn save(&self, to: &Path) -> anyhow::Result<()> {
        let tmp = beside(to, "wired-saving");
        match self {
            Local::Disk(path) => {
                fs::copy(path, &tmp)?;
            }
            Local::Memory(bytes) => {
                let mut out = fs::File::create(&tmp)?;
                for chunk in bytes.chunks(0) {
                    out.write_all(&chunk)?;
                }
            }
        }
        // Opened for writing: Windows can't sync it otherwise.
        fs::OpenOptions::new().append(true).open(&tmp)?.sync_all()?;
        fs::rename(&tmp, to)?;
        Ok(())
    }
}

/// `path` with something added to its name, for a file that isn't done yet.
fn beside(path: &Path, extra: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(extra);
    path.with_file_name(name)
}

/// Where a download goes.
#[derive(Clone, Debug)]
pub(crate) enum Place {
    /// Written to the first path, then moved to the second.
    Disk(PathBuf, PathBuf),
    Memory,
}

impl FileStore {
    pub fn new(dir: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&dir)?;
        let memory = Arc::default();
        Ok(Self { dir, memory })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn complete(&self, hash: &str) -> PathBuf {
        self.dir.join(hash)
    }

    pub fn partial(&self, hash: &str) -> PathBuf {
        self.dir.join(format!("{hash}.part"))
    }

    pub fn has_complete(&self, hash: &str) -> bool {
        self.complete(hash).is_file()
    }

    /// WIRED's folder, as a place to download to.
    pub(crate) fn folder(&self, hash: &str) -> Place {
        Place::Disk(self.partial(hash), self.complete(hash))
    }

    /// Bytes already downloaded of an unfinished file.
    pub(crate) fn partial_len(&self, hash: &str, place: &Place) -> u64 {
        match place {
            Place::Disk(part, _) => fs::metadata(part).map(|m| m.len()).unwrap_or(0),
            Place::Memory => {
                let memory = self.memory.lock().unwrap();
                memory.partial.get(hash).map_or(0, |p| p.1.len() as u64)
            }
        }
    }

    pub fn in_memory(&self, hash: &str) -> Option<Arc<Sealed>> {
        self.memory.lock().unwrap().complete.get(hash).cloned()
    }

    /// Whether another file of this size may go in memory.
    pub fn memory_fits(&self, size: u64) -> bool {
        let memory = self.memory.lock().unwrap();
        let used = memory
            .complete
            .values()
            .map(|b| b.len() as u64)
            .sum::<u64>()
            + memory.partial.values().map(|p| p.0).sum::<u64>();
        size <= MAX_IN_MEMORY && used + size <= MEMORY_LIMIT
    }

    /// Keeps bytes under their hash, in memory only.
    pub fn put_in_memory(&self, bytes: Sealed) -> String {
        let mut hasher = blake3::Hasher::new();
        for chunk in bytes.chunks(0) {
            hasher.update(&chunk);
        }
        let hash = hasher.finalize().to_hex().to_string();
        let mut memory = self.memory.lock().unwrap();
        memory.partial.remove(&hash);
        memory.complete.insert(hash.clone(), Arc::new(bytes));
        hash
    }

    pub fn forget_from_memory(&self, hash: &str) {
        let mut memory = self.memory.lock().unwrap();
        memory.complete.remove(hash);
        memory.partial.remove(hash);
    }

    pub fn clear_memory(&self) {
        *self.memory.lock().unwrap() = Memory::default();
    }

    /// Erases WIRED's copy of a file: complete, half downloaded, or put in the
    /// temporary folder to be opened.
    pub fn remove(&self, hash: &str) {
        self.forget_from_memory(hash);
        self.remove_from_disk(hash);
    }

    pub fn remove_from_disk(&self, hash: &str) {
        let _ = fs::remove_file(self.complete(hash));
        let _ = fs::remove_file(self.partial(hash));
        if is_hash(hash) {
            let _ = fs::remove_dir_all(open_dir(hash));
        }
    }

    /// Complete files with their size and when they were finished.
    pub fn list(&self) -> Vec<(String, u64, std::time::SystemTime)> {
        fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let e = e.ok()?;
                let name = e.file_name().into_string().ok()?;
                let meta = e.metadata().ok()?;
                (is_hash(&name) && meta.is_file()).then_some(())?;
                Some((name, meta.len(), meta.modified().ok()?))
            })
            .collect()
    }

    /// Hashes of everything in the folder. Anything WIRED didn't name is left out.
    pub fn hashes(&self) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .map(|name| name.trim_end_matches(".part").to_string())
            .filter(|name| is_hash(name))
            .collect();
        found.sort();
        found.dedup();
        found
    }

    /// Saves bytes under their hash (pasted or dropped files).
    pub fn put_bytes(&self, bytes: &[u8]) -> anyhow::Result<String> {
        let hash = hash_bytes(bytes);
        let path = self.complete(&hash);
        if !path.exists() {
            let tmp = self.dir.join(format!("{hash}.tmp"));
            fs::write(&tmp, bytes)?;
            fs::rename(&tmp, &path)?;
        }
        Ok(hash)
    }

    /// Copies a file in under its hash.
    pub fn copy_in(&self, source: &Path, hash: &str) -> anyhow::Result<()> {
        let path = self.complete(hash);
        if !path.exists() {
            let tmp = self.dir.join(format!("{hash}.tmp"));
            fs::copy(source, &tmp)?;
            fs::rename(&tmp, &path)?;
        }
        Ok(())
    }
}

// --- the wire -----------------------------------------------------------------------

const OK: u8 = 0;
const NOT_HERE: u8 = 1;

pub(crate) async fn write_request(send: &mut SendStream, request: &Request) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(request)?;
    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    send.write_all(&bytes).await?;
    Ok(())
}

pub(crate) async fn read_request(recv: &mut RecvStream) -> anyhow::Result<Request> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > 4096 {
        bail!("request too large");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Answers a request: "not here", or the file's bytes from `offset` on.
pub(crate) async fn serve(
    send: &mut SendStream,
    file: Option<Local>,
    offset: u64,
) -> anyhow::Result<()> {
    match file {
        Some(Local::Memory(bytes)) => {
            let offset = (offset as usize).min(bytes.len());
            send.write_all(&[OK]).await?;
            send.write_all(&((bytes.len() - offset) as u64).to_be_bytes())
                .await?;
            for chunk in bytes.chunks(offset) {
                send.write_all(&chunk).await?;
            }
        }
        Some(Local::Disk(path)) if let Ok(mut file) = tokio::fs::File::open(&path).await => {
            let size = file.metadata().await?.len();
            let offset = offset.min(size);
            send.write_all(&[OK]).await?;
            send.write_all(&(size - offset).to_be_bytes()).await?;
            file.seek(SeekFrom::Start(offset)).await?;
            tokio::io::copy(&mut file, send).await?;
        }
        _ => send.write_all(&[NOT_HERE]).await?,
    }
    send.finish()?;
    Ok(())
}

/// What happened when asking one peer for a file.
pub(crate) enum Fetched {
    Done,
    NotHere,
}

/// Reads the answer to a request into its place, reporting progress. Checks the
/// hash at the end.
pub(crate) async fn receive(
    recv: &mut RecvStream,
    store: &FileStore,
    file: &FileRef,
    place: &Place,
    mut progress: impl FnMut(u64),
) -> anyhow::Result<Fetched> {
    let mut status = [0u8; 1];
    recv.read_exact(&mut status).await?;
    if status[0] != OK {
        return Ok(Fetched::NotHere);
    }
    let mut remaining = [0u8; 8];
    recv.read_exact(&mut remaining).await?;
    let remaining = u64::from_be_bytes(remaining);

    let have = store.partial_len(&file.hash, place);
    if have + remaining != file.size {
        bail!("the other side has a different file");
    }
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = have;

    let Place::Disk(part, done) = place else {
        while got < file.size {
            let n = recv
                .read(&mut buf)
                .await?
                .ok_or_else(|| anyhow!("the connection closed early"))?;
            let mut memory = store.memory.lock().unwrap();
            let (_, bytes) = memory
                .partial
                .entry(file.hash.clone())
                .or_insert_with(|| (file.size, Sealed::with_capacity(file.size as usize)));
            bytes.append(&buf[..n]);
            got = bytes.len() as u64;
            drop(memory);
            progress(got);
        }
        let partial = store.memory.lock().unwrap().partial.remove(&file.hash);
        let hash = store.put_in_memory(partial.unwrap_or_default().1);
        if hash != file.hash {
            store.forget_from_memory(&hash);
            bail!("the download didn't match, so it was thrown away");
        }
        return Ok(Fetched::Done);
    };
    let mut out = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(part)
        .await?;
    while got < file.size {
        let n = recv
            .read(&mut buf)
            .await?
            .ok_or_else(|| anyhow!("the connection closed early"))?;
        out.write_all(&buf[..n]).await?;
        got += n as u64;
        progress(got);
    }
    out.flush().await?;
    out.sync_all().await?;
    drop(out);

    let (hash, part2) = (file.hash.clone(), part.clone());
    let actual = tokio::task::spawn_blocking(move || hash_file(&part2)).await??;
    if actual != hash {
        let _ = fs::remove_file(part);
        bail!("the download didn't match, so it was thrown away");
    }
    fs::rename(part, done)?;
    Ok(Fetched::Done)
}

/// The first `max` bytes of a file, as text if it is text.
pub fn head_text(path: &Path, max: usize) -> anyhow::Result<Option<String>> {
    let mut buf = Vec::new();
    fs::File::open(path)?
        .take(max as u64)
        .read_to_end(&mut buf)?;
    Ok(as_text(&buf))
}

fn as_text(buf: &[u8]) -> Option<String> {
    // Some Windows programs save text as UTF-16, or mark UTF-8 at the start.
    if let Some(bytes) = buf.strip_prefix(&[0xff, 0xfe]) {
        return utf16(bytes, u16::from_le_bytes);
    }
    if let Some(bytes) = buf.strip_prefix(&[0xfe, 0xff]) {
        return utf16(bytes, u16::from_be_bytes);
    }
    let buf = buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(buf);
    // Cut a multi-byte character split at the end, then check it's text.
    let text = match std::str::from_utf8(buf) {
        Ok(t) => t.to_string(),
        Err(e) if e.error_len().is_none() => {
            String::from_utf8_lossy(&buf[..e.valid_up_to()]).into()
        }
        Err(_) => return None,
    };
    if text.contains('\0') {
        return None;
    }
    Some(text)
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let mut units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| unit(*pair))
        .collect();
    // The first half of a character cut in two at the end.
    if units.last().is_some_and(|u| (0xd800..0xdc00).contains(u)) {
        units.pop();
    }
    String::from_utf16(&units)
        .ok()
        .filter(|text| !text.contains('\0'))
}

/// Copies a finished file on disk somewhere the person chose.
pub fn export(from: &Path, to: &Path) -> anyhow::Result<()> {
    Local::Disk(from.into()).save(to)
}

/// Writes `len` bytes of `seed`-derived data, for tests that need big files.
#[doc(hidden)]
pub fn write_test_file(path: &Path, len: u64, seed: u8) -> anyhow::Result<()> {
    let mut f = fs::File::create(path)?;
    let block: Vec<u8> = (0..65536u32)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect();
    let mut left = len;
    while left > 0 {
        let n = left.min(block.len() as u64) as usize;
        f.write_all(&block[..n])?;
        left -= n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_risky() {
        assert!(is_risky("setup.EXE"));
        assert!(is_risky("run.sh"));
        assert!(is_risky("README"));
        assert!(!is_risky("photo.jpg"));
        assert!(!is_risky("notes.pdf"));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_file_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_file_name("C:\\Users\\x\\photo.png"), "photo.png");
        assert_eq!(clean_file_name("a\u{0}b.txt"), "ab.txt");
        assert_eq!(clean_file_name(".."), "file");
    }

    #[test]
    fn hashing_a_file_matches_hashing_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.bin");
        write_test_file(&path, 300_000, 7).unwrap();
        assert_eq!(
            hash_file(&path).unwrap(),
            hash_bytes(&fs::read(&path).unwrap())
        );
    }

    #[test]
    fn text_heads_stop_at_binary() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("a.rs");
        fs::write(&text, "fn main() {}\n// ü").unwrap();
        assert_eq!(
            head_text(&text, 100).unwrap().unwrap(),
            "fn main() {}\n// ü"
        );
        // cut inside the two-byte ü
        assert_eq!(head_text(&text, 17).unwrap().unwrap(), "fn main() {}\n// ");
        // Notepad's UTF-16, and UTF-8 with a mark at the start
        let wide = dir.path().join("wide.txt");
        let units = "\u{feff}olá\r\n".encode_utf16();
        fs::write(&wide, units.flat_map(u16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        assert_eq!(head_text(&wide, 100).unwrap().unwrap(), "olá\r\n");
        fs::write(&wide, "\u{feff}olá").unwrap();
        assert_eq!(head_text(&wide, 100).unwrap().unwrap(), "olá");
        let bin = dir.path().join("b.bin");
        fs::write(&bin, [0u8, 159, 146, 150]).unwrap();
        assert!(head_text(&bin, 100).unwrap().is_none());
    }

    #[test]
    fn refs_are_checked() {
        let good = FileRef {
            hash: "a".repeat(64),
            name: "x.png".into(),
            size: 1,
            mime: "image/png".into(),
        };
        assert!(good.within_limits());
        assert!(
            !FileRef {
                hash: "zz".into(),
                ..good.clone()
            }
            .within_limits()
        );
        assert!(
            !FileRef {
                name: String::new(),
                ..good
            }
            .within_limits()
        );
    }
}
