//! Link previews: the title, description and picture a page shares about
//! itself. Off unless the person turns them on, because fetching a page tells
//! that site your IP address.

use std::{net::IpAddr, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Url;
use serde::Serialize;

const MAX_PAGE: usize = 1024 * 1024;
const MAX_IMAGE: usize = 2 * 1024 * 1024;

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct LinkPreview {
    pub url: String,
    pub site: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The page's picture, as a `data:` URL so the window loads nothing itself.
    pub image: Option<String>,
    /// A video page: the picture gets a play mark.
    pub video: bool,
}

/// Only public web addresses: never this computer or the home network.
fn allowed(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(d)) => {
            let d = d.to_ascii_lowercase();
            !(d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".lan"))
        }
        Some(url::Host::Ipv4(ip)) => is_public(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => is_public(IpAddr::V6(ip)),
        None => false,
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Reads at most `max` bytes. With `whole`, anything longer is refused (for
/// pictures); otherwise the start is kept (pages: the tags are near the top).
async fn read_limited(response: reqwest::Response, max: usize, whole: bool) -> Option<Vec<u8>> {
    let mut response = response;
    let mut out = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        out.extend_from_slice(&chunk);
        if out.len() > max {
            if whole {
                return None;
            }
            out.truncate(max);
            break;
        }
    }
    Some(out)
}

/// YouTube pages are huge and change often, but YouTube has a small official
/// endpoint (oEmbed) for exactly this: title, channel and thumbnail.
fn youtube_oembed(url: &Url) -> Option<Url> {
    let host = url
        .host_str()?
        .trim_start_matches("www.")
        .trim_start_matches("m.");
    let is_video = match host {
        "youtube.com" | "music.youtube.com" => {
            url.path() == "/watch"
                || url.path().starts_with("/shorts/")
                || url.path().starts_with("/live/")
        }
        "youtu.be" => url.path().len() > 1,
        _ => false,
    };
    if !is_video {
        return None;
    }
    let mut oembed = Url::parse("https://www.youtube.com/oembed").ok()?;
    oembed
        .query_pairs_mut()
        .append_pair("url", url.as_str())
        .append_pair("format", "json");
    Some(oembed)
}

#[derive(serde::Deserialize)]
struct OEmbed {
    title: Option<String>,
    author_name: Option<String>,
    thumbnail_url: Option<String>,
}

pub async fn fetch(raw: &str) -> Option<LinkPreview> {
    let url = Url::parse(raw).ok()?;
    if !allowed(&url) {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 4 || !allowed(attempt.url()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .user_agent("Mozilla/5.0 (compatible; WIRED link preview)")
        .build()
        .ok()?;
    if let Some(oembed) = youtube_oembed(&url) {
        let info: OEmbed = client
            .get(oembed)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        let image = match info.thumbnail_url.and_then(|t| Url::parse(&t).ok()) {
            Some(t) if allowed(&t) => fetch_image(&client, t).await,
            _ => None,
        };
        return Some(LinkPreview {
            url: raw.to_string(),
            site: "YouTube".into(),
            title: info.title.map(|t| shorten(&clean(&t), 160)),
            description: info.author_name,
            image,
            video: true,
        });
    }
    let response = client
        .get(url.clone())
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let is_html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.contains("html"));
    if !is_html {
        return None;
    }
    let page_url = response.url().clone();
    let html = read_limited(response, MAX_PAGE, false).await?;
    let html = String::from_utf8_lossy(&html);
    let meta = parse(&html);

    let image = match meta.image.and_then(|i| page_url.join(&i).ok()) {
        Some(img) if allowed(&img) => fetch_image(&client, img).await,
        _ => None,
    };
    Some(LinkPreview {
        site: meta
            .site
            .unwrap_or_else(|| page_url.host_str().unwrap_or_default().to_string()),
        url: raw.to_string(),
        title: meta.title,
        description: meta.description,
        image,
        video: meta.video,
    })
}

async fn fetch_image(client: &reqwest::Client, url: Url) -> Option<String> {
    let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_string();
    // SVG can carry scripts; leave it out.
    if !matches!(
        kind.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/avif"
    ) {
        return None;
    }
    let bytes = read_limited(response, MAX_IMAGE, true).await?;
    Some(format!("data:{kind};base64,{}", STANDARD.encode(bytes)))
}

#[derive(Default, Debug, PartialEq)]
struct Meta {
    title: Option<String>,
    description: Option<String>,
    image: Option<String>,
    site: Option<String>,
    video: bool,
}

/// Pulls Open Graph tags (and `<title>`) out of a page, without a full HTML parser.
fn parse(html: &str) -> Meta {
    // Lowercasing ASCII keeps byte positions, so both strings line up.
    let lower_all = html.to_ascii_lowercase();
    let end = lower_all.find("</head").unwrap_or(html.len());
    let (head, lower) = (&html[..end], &lower_all[..end]);
    let mut meta = Meta::default();
    let mut pos = 0;
    while let Some(found) = lower[pos..].find("<meta") {
        let start = pos + found;
        let tag_end = head[start..].find('>').map_or(head.len(), |e| start + e);
        let tag = &head[start..tag_end];
        pos = tag_end;
        let key = attr(tag, "property")
            .or_else(|| attr(tag, "name"))
            .map(|k| k.to_ascii_lowercase());
        let (Some(key), Some(content)) = (key, attr(tag, "content")) else {
            continue;
        };
        let content = clean(&decode_entities(&content));
        if key == "og:type" && content.starts_with("video") {
            meta.video = true;
        }
        let slot = match key.as_str() {
            "og:title" | "twitter:title" => &mut meta.title,
            "og:description" | "twitter:description" | "description" => &mut meta.description,
            "og:image" | "twitter:image" => &mut meta.image,
            "og:site_name" => &mut meta.site,
            _ => continue,
        };
        if slot.is_none() && !content.is_empty() {
            *slot = Some(content);
        }
    }
    if meta.title.is_none()
        && let Some(s) = lower.find("<title")
        && let Some(open_end) = head[s..].find('>')
        && let Some(close) = lower[s + open_end..].find("</title")
    {
        let text = clean(&decode_entities(
            &head[s + open_end + 1..s + open_end + close],
        ));
        if !text.is_empty() {
            meta.title = Some(text);
        }
    }
    meta.title = meta.title.map(|t| shorten(&t, 160));
    meta.description = meta.description.map(|t| shorten(&t, 300));
    meta
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = lower[at + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let value_start = tag.len() - after.len() + 1;
            let value = tag[value_start..].trim_start();
            let quote = value.chars().next()?;
            return if quote == '"' || quote == '\'' {
                value[1..]
                    .find(quote)
                    .map(|end| value[1..1 + end].to_string())
            } else {
                Some(
                    value
                        .split(|c: char| c.is_whitespace() || c == '/')
                        .next()?
                        .to_string(),
                )
            };
        }
        from = at + name.len();
    }
    None
}

fn decode_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(max - 1).collect::<String>().trim_end()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_open_graph_tags() {
        let html = r#"<html><head><title>Fallback</title>
            <meta property="og:title" content="Late nights &amp; wires">
            <meta name='description' content='A   playlist'>
            <META PROPERTY="og:image" CONTENT="/cover.jpg" />
            </head><body><meta property="og:title" content="not this"></body>"#;
        let meta = parse(html);
        assert_eq!(meta.title.as_deref(), Some("Late nights & wires"));
        assert_eq!(meta.description.as_deref(), Some("A playlist"));
        assert_eq!(meta.image.as_deref(), Some("/cover.jpg"));
    }

    #[test]
    fn youtube_links_use_oembed() {
        for link in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://m.youtube.com/shorts/abc",
        ] {
            let o = youtube_oembed(&Url::parse(link).unwrap()).unwrap();
            assert!(
                o.as_str()
                    .starts_with("https://www.youtube.com/oembed?url="),
                "{o}"
            );
        }
        assert!(youtube_oembed(&Url::parse("https://www.youtube.com/").unwrap()).is_none());
        assert!(youtube_oembed(&Url::parse("https://example.com/watch").unwrap()).is_none());
    }

    #[test]
    fn falls_back_to_the_title_tag() {
        assert_eq!(
            parse("<head><title> Hi\nthere </title></head>")
                .title
                .as_deref(),
            Some("Hi there")
        );
    }

    #[test]
    fn never_fetches_local_addresses() {
        for bad in [
            "http://localhost:8080",
            "http://127.0.0.1",
            "http://192.168.0.1/admin",
            "http://10.0.0.2",
            "http://[::1]/",
            "http://printer.local",
            "file:///etc/passwd",
            "ftp://example.com",
        ] {
            assert!(!allowed(&Url::parse(bad).unwrap()), "{bad}");
        }
        assert!(allowed(&Url::parse("https://example.com/a").unwrap()));
    }
}
