//! Commands for files: picking, sending, downloading, opening and saving, plus
//! the background picture.
//!
//! The UI shows downloaded pictures and videos through Tauri's asset protocol,
//! which only allows WIRED's own files folder and the background picture.

use std::path::{Path, PathBuf};

use tauri::{
    AppHandle, Manager, State,
    ipc::{Request, Response},
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use wired_core::MessageView;

use crate::{AppState, Res, node};

/// Opens the system's file picker.
async fn pick(app: &AppHandle, title: &str, multiple: bool, images_only: bool) -> Vec<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title(title);
    if images_only {
        dialog = dialog.add_filter(
            "Pictures",
            &["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif"],
        );
    }
    if multiple {
        dialog.pick_files(move |files| {
            let _ = tx.send(files.unwrap_or_default());
        });
    } else {
        dialog.pick_file(move |file| {
            let _ = tx.send(file.into_iter().collect());
        });
    }
    rx.await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .collect()
}

#[tauri::command]
pub async fn pick_files(app: AppHandle) -> Res<Vec<String>> {
    Ok(pick(&app, "Send files", true, false)
        .await
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

#[tauri::command]
pub async fn send_files(
    state: State<'_, AppState>,
    channel: String,
    text: String,
    paths: Vec<String>,
    replies: Option<Vec<String>>,
) -> Res<MessageView> {
    node(&state)
        .await
        .send_files(
            &channel,
            &text,
            paths.into_iter().map(PathBuf::from).collect(),
            &replies.unwrap_or_default(),
        )
        .await
        .map_err(|e| e.to_string())
}

/// A pasted or dropped file. The bytes come as the raw request body, and the
/// rest in headers, so nothing big goes through JSON.
#[tauri::command]
pub async fn send_bytes(state: State<'_, AppState>, request: Request<'_>) -> Res<MessageView> {
    let header = |name: &str| -> String {
        let raw = request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        percent_decode(raw)
    };
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected the file's bytes.".into());
    };
    let (channel, text, name) = (header("x-channel"), header("x-text"), header("x-name"));
    // Ids of the messages replied to, comma-separated.
    let replies: Vec<String> = header("x-replies")
        .split(',')
        .filter(|id| !id.is_empty())
        .map(String::from)
        .collect();
    node(&state)
        .await
        .send_bytes(&channel, &text, &name, bytes, &replies)
        .map_err(|e| e.to_string())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Files copied in a file manager, which the page itself can't see.
#[tauri::command]
pub async fn clipboard_files() -> Res<Vec<String>> {
    tokio::task::spawn_blocking(|| {
        let files = arboard::Clipboard::new().and_then(|mut c| c.get().file_list());
        files
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// A copied picture (a screenshot, or one from a browser) as a PNG. Empty if
/// there's none.
#[tauri::command]
pub async fn clipboard_picture() -> Res<Response> {
    tokio::task::spawn_blocking(|| {
        let image = arboard::Clipboard::new().and_then(|mut c| c.get_image());
        let png = image
            .ok()
            .and_then(|i| encode_png(i.width as u32, i.height as u32, &i.bytes));
        Response::new(png.unwrap_or_default())
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
pub struct AboutFile {
    name: String,
    size: u64,
}

/// A file's name and size, to show before it's sent.
#[tauri::command]
pub async fn describe_file(path: PathBuf) -> Res<AboutFile> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    match tokio::fs::metadata(&path).await {
        Ok(about) if about.is_file() => Ok(AboutFile {
            name,
            size: about.len(),
        }),
        Ok(_) => Err(format!("{name} is a folder. Only files can be sent.")),
        Err(e) => Err(format!("Can't read {name}: {e}")),
    }
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

#[tauri::command]
pub async fn download(state: State<'_, AppState>, hash: String) -> Res<()> {
    node(&state)
        .await
        .download(&hash)
        .map_err(|e| e.to_string())
}

/// Where a downloaded file is on disk, for showing pictures.
#[tauri::command]
pub async fn file_path(state: State<'_, AppState>, hash: String) -> Res<Option<String>> {
    Ok(node(&state)
        .await
        .file_path(&hash)
        .map(|p| p.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn file_head(state: State<'_, AppState>, hash: String) -> Res<Option<String>> {
    node(&state)
        .await
        .file_head(&hash, 16 * 1024)
        .map_err(|e| e.to_string())
}

/// All of a text file, for copying it.
#[tauri::command]
pub async fn file_text(state: State<'_, AppState>, hash: String) -> Res<Option<String>> {
    node(&state)
        .await
        .file_text(&hash)
        .map_err(|e| e.to_string())
}

/// Opens a file with the computer's usual app. Programs and scripts are refused.
#[tauri::command]
pub async fn open_file(
    app: AppHandle,
    state: State<'_, AppState>,
    hash: String,
    name: String,
) -> Res<()> {
    if wired_core::files::is_risky(&name) {
        return Err("This kind of file can run programs, so WIRED only saves it.".into());
    }
    let node = node(&state).await;
    if node.is_secret(&hash) {
        return Err("Files from anonymity mode only open inside WIRED. Save it first.".into());
    }
    let source = node
        .file_path(&hash)
        .ok_or("That file isn't downloaded yet.")?;
    // Open a copy with its real name, so the right app picks it up.
    let dir = wired_core::files::open_dir(&hash);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let named = dir.join(wired_core::files::clean_file_name(&name));
    if !named.exists() {
        link_or_copy(&source, &named).map_err(|e| e.to_string())?;
    }
    app.opener()
        .open_path(named.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}

/// Asks where to save a file, then copies it there.
#[tauri::command]
pub async fn save_file(
    app: AppHandle,
    state: State<'_, AppState>,
    hash: String,
    name: String,
) -> Res<bool> {
    let node = node(&state).await;
    let source = node.file(&hash).ok_or("That file isn't downloaded yet.")?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file();
    if let Ok(downloads) = app.path().download_dir() {
        dialog = dialog.set_directory(downloads);
    }
    dialog
        .set_title("Save file")
        .set_file_name(wired_core::files::clean_file_name(&name))
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(target) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(false);
    };
    tokio::task::spawn_blocking(move || source.save(&target))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Couldn't save it: {e}"))?;
    Ok(true)
}

#[tauri::command]
pub async fn file_settings(state: State<'_, AppState>) -> Res<wired_core::FileSettings> {
    Ok(node(&state).await.file_settings())
}

#[tauri::command]
pub async fn set_file_settings(
    state: State<'_, AppState>,
    settings: wired_core::FileSettings,
) -> Res<()> {
    node(&state)
        .await
        .set_file_settings(settings)
        .map_err(|e| format!("Couldn't save that: {e}"))
}

#[tauri::command]
pub async fn storage(state: State<'_, AppState>) -> Res<wired_core::Storage> {
    Ok(node(&state).await.storage())
}

#[tauri::command]
pub async fn clear_downloads(state: State<'_, AppState>) -> Res<()> {
    node(&state).await.clear_downloads();
    Ok(())
}

#[tauri::command]
pub async fn open_files_folder(app: AppHandle, state: State<'_, AppState>) -> Res<()> {
    let dir = node(&state).await.files_dir();
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

// --- background picture ----------------------------------------------------------------

const BACKGROUND: &str = "background";
const MAX_BACKGROUND: u64 = 25 * 1024 * 1024;

fn background_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.file_stem().is_some_and(|s| s == BACKGROUND) && p.extension().is_some())
}

#[tauri::command]
pub async fn background_path(state: State<'_, AppState>) -> Res<Option<String>> {
    Ok(background_in(&state.dir).map(|p| p.to_string_lossy().into_owned()))
}

/// Lets the person pick a picture, and keeps a copy of it in WIRED's folder.
#[tauri::command]
pub async fn pick_background(app: AppHandle, state: State<'_, AppState>) -> Res<Option<String>> {
    let Some(source) = pick(&app, "Choose a background picture", false, true)
        .await
        .pop()
    else {
        return Ok(None);
    };
    let size = std::fs::metadata(&source).map_err(|e| e.to_string())?.len();
    if size > MAX_BACKGROUND {
        return Err("That picture is over 25 MB. Pick a smaller one.".into());
    }
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "png".into());
    if let Some(old) = background_in(&state.dir) {
        let _ = std::fs::remove_file(old);
    }
    let target = state.dir.join(format!("{BACKGROUND}.{ext}"));
    std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
    allow_background(&app, &target);
    Ok(Some(target.to_string_lossy().into_owned()))
}

pub fn allow_background(app: &AppHandle, path: &Path) {
    let _ = app.asset_protocol_scope().allow_file(path);
}

/// Lets the window show files from these places, and nowhere else.
pub fn allow_assets(app: &AppHandle, dir: &Path, files_dir: &Path) {
    let _ = app.asset_protocol_scope().allow_directory(files_dir, false);
    if let Some(bg) = background_in(dir) {
        allow_background(app, &bg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_encode_as_png() {
        let png = encode_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn headers_decode() {
        assert_eq!(percent_decode("caf%C3%A9%20photo.png"), "café photo.png");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("plain"), "plain");
    }
}
