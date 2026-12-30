//! Keeps what's sent in anonymity mode encrypted while it sits in memory.
//!
//! The system may move memory to disk (swap) whenever it likes. Locking memory
//! prevents that, but an ordinary program may only lock a few megabytes. So
//! only the key is locked, and everything else is encrypted with it: what ends
//! up in swap can't be read. The key is made fresh each run and never saved.

use std::{
    fmt,
    ops::Range,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use chacha20::{
    ChaCha20,
    cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
};

const CHUNK: usize = 1024 * 1024;

/// Bytes that are only readable while in use.
#[derive(Default)]
pub struct Sealed {
    /// Different for everything sealed with this run's key.
    nonce: u64,
    data: Vec<u8>,
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Sealed({} bytes)", self.data.len())
    }
}

impl Sealed {
    pub fn with_capacity(capacity: usize) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            nonce: NEXT.fetch_add(1, Ordering::Relaxed),
            data: Vec::with_capacity(capacity),
        }
    }

    pub fn new(bytes: &[u8]) -> Self {
        let mut sealed = Self::with_capacity(bytes.len());
        sealed.append(bytes);
        sealed
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn apply(nonce: u64, at: usize, bytes: &mut [u8]) {
        let mut iv = [0u8; 12];
        iv[..8].copy_from_slice(&nonce.to_le_bytes());
        let mut cipher = ChaCha20::new(key().into(), &iv.into());
        cipher.seek(at as u64);
        cipher.apply_keystream(bytes);
    }

    pub fn append(&mut self, bytes: &[u8]) {
        let at = self.data.len();
        self.data.extend_from_slice(bytes);
        Self::apply(self.nonce, at, &mut self.data[at..]);
    }

    /// Part of it, readable. Clamped to what's there.
    pub fn read(&self, range: Range<usize>) -> Vec<u8> {
        let end = range.end.min(self.len());
        let start = range.start.min(end);
        let mut out = self.data[start..end].to_vec();
        Self::apply(self.nonce, start, &mut out);
        out
    }

    /// All of it from `start` on, a piece at a time.
    pub fn chunks(&self, start: usize) -> impl Iterator<Item = Vec<u8>> + '_ {
        (start..self.len())
            .step_by(CHUNK)
            .map(|at| self.read(at..at + CHUNK))
    }

    /// For the in-memory database, which stores plain blobs.
    pub fn to_blob(&self) -> Vec<u8> {
        let mut blob = self.nonce.to_le_bytes().to_vec();
        blob.extend_from_slice(&self.data);
        blob
    }

    /// Reads what [`Sealed::to_blob`] made, in the same run.
    pub fn open_blob(blob: &[u8]) -> Option<Vec<u8>> {
        let (nonce, data) = blob.split_first_chunk::<8>()?;
        let mut out = data.to_vec();
        Self::apply(u64::from_le_bytes(*nonce), 0, &mut out);
        Some(out)
    }
}

/// This run's key, on a memory page of its own that stays out of swap.
fn key() -> &'static [u8; 32] {
    static KEY: OnceLock<&'static [u8; 32]> = OnceLock::new();
    KEY.get_or_init(|| {
        let page = locked_page();
        rand::fill(page);
        page
    })
}

/// A page is a few kilobytes, well within what any program may lock.
const PAGE: usize = 4096;

#[cfg(unix)]
fn locked_page() -> &'static mut [u8; 32] {
    // SAFETY: a fresh, zeroed, private mapping that is never unmapped, checked
    // before use, and only handed out once (by `key`).
    unsafe {
        let page = libc::mmap(
            std::ptr::null_mut(),
            PAGE,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        assert!(page != libc::MAP_FAILED, "out of memory");
        if libc::mlock(page, PAGE) != 0 {
            tracing::warn!("couldn't lock the key in memory");
        }
        #[cfg(target_os = "linux")]
        libc::madvise(page, PAGE, libc::MADV_DONTDUMP);
        &mut *page.cast()
    }
}

#[cfg(windows)]
fn locked_page() -> &'static mut [u8; 32] {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualLock,
    };
    // SAFETY: as above.
    unsafe {
        let page = VirtualAlloc(
            std::ptr::null(),
            PAGE,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        assert!(!page.is_null(), "out of memory");
        if VirtualLock(page, PAGE) == 0 {
            tracing::warn!("couldn't lock the key in memory");
        }
        &mut *page.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_went_in_and_hides_it_meanwhile() {
        let text: Vec<u8> = (0..3 * CHUNK + 77).map(|i| (i % 251) as u8).collect();
        let mut sealed = Sealed::with_capacity(0);
        for part in text.chunks(100_003) {
            sealed.append(part);
        }
        assert_eq!(sealed.read(0..usize::MAX), text);
        assert_eq!(
            sealed.read(1_000_001..1_000_050),
            text[1_000_001..1_000_050]
        );
        assert_eq!(sealed.chunks(5).flatten().collect::<Vec<_>>(), text[5..]);
        assert!(sealed.read(text.len() + 5..text.len() + 9).is_empty());
        assert!(!sealed.data.windows(8).any(|w| w == &text[..8]));

        // The same thing twice doesn't look the same.
        let (a, b) = (Sealed::new(b"whisper"), Sealed::new(b"whisper"));
        assert_ne!(a.data, b.data);
        assert_eq!(Sealed::open_blob(&a.to_blob()).unwrap(), b"whisper");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_key_is_locked() {
        let at = key().as_ptr() as usize;
        let maps = std::fs::read_to_string("/proc/self/smaps").unwrap();
        let mut inside = false;
        let mut locked = None;
        for line in maps.lines() {
            let first = line.split_whitespace().next().unwrap_or_default();
            if let Some((a, b)) = first.split_once('-')
                && let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16))
            {
                inside = (a..b).contains(&at);
            } else if inside && line.starts_with("Locked:") {
                locked = Some(!line.contains(" 0 kB"));
            }
        }
        assert_eq!(locked, Some(true));
    }
}
