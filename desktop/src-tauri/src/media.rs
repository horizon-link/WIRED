//! Plays videos and audio in the window.
//!
//! On Linux, WebKit's video player can't read Tauri's `asset://` files unless
//! a GStreamer plugin from the .deb/.rpm installers is present, and WIRED ships
//! as a tar.gz. So media is served over plain HTTP instead, the way the player
//! expects, from a tiny server that:
//! - listens only on 127.0.0.1, so nothing outside this computer can reach it,
//! - answers only under a random secret path, made fresh each run, so other
//!   programs on this computer can't guess their way to your files,
//! - serves only files WIRED has (by hash), with byte ranges for seeking.
//!
//! Files from anonymity mode are only in memory, so their pictures come from
//! here too.

use std::{io::SeekFrom, sync::Arc};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use wired_core::files::Local;

/// Finds a file on this computer by its hash.
pub type Lookup = Arc<
    dyn Fn(&str) -> std::pin::Pin<Box<dyn Future<Output = Option<Local>> + Send>> + Send + Sync,
>;

#[derive(Clone)]
pub struct MediaServer {
    port: u16,
    token: String,
}

impl MediaServer {
    pub async fn start(lookup: Lookup) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let mut secret = [0u8; 24];
        getrandom::fill(&mut secret).map_err(|e| std::io::Error::other(e.to_string()))?;
        let token: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        let server = Self { port, token };
        let prefix = format!("/{}/", server.token);
        tauri::async_runtime::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (lookup, prefix) = (lookup.clone(), prefix.clone());
                tauri::async_runtime::spawn(async move {
                    let _ = handle(stream, &prefix, lookup).await;
                });
            }
        });
        Ok(server)
    }

    pub fn url(&self, hash: &str, mime: &str) -> String {
        format!(
            "http://127.0.0.1:{}/{}/{hash}?m={}",
            self.port,
            self.token,
            mime.replace(['&', '#', ' '], "")
        )
    }
}

fn valid_mime(m: &str) -> bool {
    let mut parts = m.splitn(2, '/');
    let ok = |s: Option<&str>| {
        s.is_some_and(|s| {
            !s.is_empty()
                && s.len() < 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        })
    };
    ok(parts.next()) && ok(parts.next())
}

/// `bytes=START-END`, `bytes=START-` or `bytes=-SUFFIX`, clamped to the file.
fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header
        .trim()
        .strip_prefix("bytes=")?
        .split(',')
        .next()?
        .trim();
    let (a, b) = spec.split_once('-')?;
    if size == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() {
            size - 1
        } else {
            b.parse::<u64>().ok()?.min(size - 1)
        };
        (start, end)
    };
    (start <= end && start < size).then_some((start, end))
}

async fn handle(stream: TcpStream, prefix: &str, lookup: Lookup) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).await?;
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_string());
        }
    }
    let mut stream = reader.into_inner();
    let mut parts = request_line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let head_only = method == "HEAD";

    let found = async {
        if method != "GET" && !head_only {
            return None;
        }
        let rest = target.strip_prefix(prefix)?;
        let (hash, query) = rest.split_once('?').unwrap_or((rest, ""));
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mime = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("m="))
            .filter(|m| valid_mime(m))
            .unwrap_or("application/octet-stream")
            .to_string();
        Some((lookup(hash).await?, mime))
    }
    .await;

    let Some((local, mime)) = found else {
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        return Ok(());
    };
    let size = local.size()?;
    let (status, start, end) = match range.as_deref().map(|r| parse_range(r, size)) {
        Some(Some((s, e))) => ("206 Partial Content", s, e),
        Some(None) => {
            let msg = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(msg.as_bytes()).await?;
            return Ok(());
        }
        None => ("200 OK", 0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n"
    );
    if status.starts_with("206") {
        header.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes()).await?;
    if !head_only && len > 0 {
        match local {
            Local::Disk(path) => {
                let mut file = tokio::fs::File::open(&path).await?;
                file.seek(SeekFrom::Start(start)).await?;
                tokio::io::copy(&mut file.take(len), &mut stream).await?;
            }
            Local::Memory(bytes) => {
                let mut left = len as usize;
                for chunk in bytes.chunks(start as usize) {
                    let part = &chunk[..chunk.len().min(left)];
                    stream.write_all(part).await?;
                    left -= part.len();
                    if left == 0 {
                        break;
                    }
                }
            }
        }
    }
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }

    #[test]
    fn mime_types() {
        assert!(valid_mime("video/mp4"));
        assert!(valid_mime("video/x-matroska"));
        assert!(!valid_mime("video/mp4\r\nX-Evil: 1"));
        assert!(!valid_mime("text"));
    }

    #[tokio::test]
    async fn serves_only_under_the_secret_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"0123456789").unwrap();
        let hash = "a".repeat(64);
        let secret = "c".repeat(64);
        let sealed = Arc::new(wired_core::sealed::Sealed::new(b"abcdefghij"));
        let known = [
            (hash.clone(), Local::Disk(file)),
            (secret.clone(), Local::Memory(sealed)),
        ];
        let lookup: Lookup = Arc::new(move |h| {
            let found = known.iter().find(|k| k.0 == h).map(|k| k.1.clone());
            Box::pin(async move { found })
        });
        let server = MediaServer::start(lookup).await.unwrap();

        let get = |url: String, range: Option<&'static str>| async move {
            let rest = url.strip_prefix("http://").unwrap();
            let (host, path) = rest.split_once('/').unwrap();
            let mut s = TcpStream::connect(host).await.unwrap();
            let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
            s.write_all(format!("GET /{path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").as_bytes())
                .await
                .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        };
        let full = get(server.url(&hash, "video/mp4"), None).await;
        assert!(full.starts_with("HTTP/1.1 200"), "{full}");
        assert!(full.contains("Content-Type: video/mp4"));
        assert!(full.ends_with("0123456789"));

        let part = get(server.url(&hash, "video/mp4"), Some("bytes=2-4")).await;
        assert!(part.starts_with("HTTP/1.1 206"));
        assert!(part.contains("Content-Range: bytes 2-4/10"));
        assert!(part.ends_with("234"));

        // The same from memory.
        let full = get(server.url(&secret, "image/png"), None).await;
        assert!(full.contains("Cache-Control: no-store") && full.ends_with("\r\n\r\nabcdefghij"));
        let part = get(server.url(&secret, "video/mp4"), Some("bytes=2-4")).await;
        assert!(part.ends_with("\r\n\r\ncde"));

        let guessed = server
            .url(&hash, "video/mp4")
            .replace(&server.token, &"0".repeat(48));
        assert!(get(guessed, None).await.starts_with("HTTP/1.1 404"));
        let other = server.url(&"b".repeat(64), "video/mp4");
        assert!(get(other, None).await.starts_with("HTTP/1.1 404"));
    }
}
