//! WIRED desktop: runs the peer-to-peer node and shows the chat UI.
//!
//! The UI is bundled with the app and talks to the node through the commands
//! below. Nothing is loaded from the internet. Links in messages open in your
//! normal browser.

mod files;
mod media;
mod notify;
mod preview;
mod privacy;
mod screen;
mod update;
mod voice;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindowBuilder,
    async_runtime::JoinHandle, webview::NewWindowResponse, window::Color,
};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{RwLock, broadcast::error::RecvError};
use wired_core::{
    ChannelInfo, Found, GroupInfo, Member, MessagePage, MessageView, Network, Node, NodeEvent,
    Options, Status,
};

const MAIN: &str = "main";
/// Lets you run a second copy with its own identity and history, for trying
/// WIRED with yourself: `WIRED_DATA_DIR=/tmp/wired-b cargo run`.
const DATA_DIR_VAR: &str = "WIRED_DATA_DIR";

struct AppState {
    dir: PathBuf,
    node: RwLock<Node>,
    forwarder: Mutex<Option<JoinHandle<()>>>,
    /// The latest update check, so a window opened later still sees it.
    last_check: LastCheck,
    media: media::MediaServer,
    voice: voice::Voice,
    screen: screen::Screens,
}

type LastCheck = Arc<Mutex<Option<update::UpdateInfo>>>;

type Res<T> = Result<T, String>;

fn options() -> Options {
    Options {
        network: Network::Internet,
        redial_every: Duration::from_secs(10),
    }
}

async fn node(state: &AppState) -> Node {
    state.node.read().await.clone()
}

/// Forwards the node's events to the UI as `wired` events.
fn forward_events(app: &AppHandle, node: &Node) -> JoinHandle<()> {
    let app = app.clone();
    let mut rx = node.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let _ = app.emit("wired", event);
                }
                // We fell behind; tell the UI to refetch everything.
                Err(RecvError::Lagged(_)) => {
                    for event in [NodeEvent::Group, NodeEvent::Channels, NodeEvent::Members] {
                        let _ = app.emit("wired", event);
                    }
                }
                Err(RecvError::Closed) => break,
            }
        }
    })
}

// --- commands ---------------------------------------------------------------------

#[tauri::command]
async fn status(state: State<'_, AppState>) -> Res<Status> {
    Ok(node(&state).await.status())
}

#[tauri::command]
async fn create_group(
    state: State<'_, AppState>,
    group_name: String,
    name: String,
) -> Res<GroupInfo> {
    node(&state)
        .await
        .create_group(&group_name, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn join(state: State<'_, AppState>, invite: String, name: String) -> Res<String> {
    node(&state)
        .await
        .join(&invite, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_invite(state: State<'_, AppState>, hours: i64) -> Res<String> {
    node(&state)
        .await
        .create_invite(hours)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn channels(state: State<'_, AppState>) -> Res<Vec<ChannelInfo>> {
    Ok(node(&state).await.channels())
}

#[tauri::command]
async fn create_channel(
    state: State<'_, AppState>,
    name: String,
    voice: Option<bool>,
) -> Res<ChannelInfo> {
    node(&state)
        .await
        .create_channel_of_kind(&name, voice.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rename_channel(state: State<'_, AppState>, channel: String, name: String) -> Res<()> {
    node(&state)
        .await
        .rename_channel(&channel, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_channel(state: State<'_, AppState>, channel: String) -> Res<()> {
    node(&state)
        .await
        .delete_channel(&channel)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn order_channels(state: State<'_, AppState>, channels: Vec<String>) -> Res<()> {
    node(&state)
        .await
        .order_channels(&channels)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_admin(state: State<'_, AppState>, member: String, admin: bool) -> Res<()> {
    node(&state)
        .await
        .set_admin(&member, admin)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_member(state: State<'_, AppState>, member: String) -> Res<()> {
    node(&state)
        .await
        .remove_member(&member)
        .map_err(|e| e.to_string())
}

/// Messages with these words, in one channel or in all of them.
#[tauri::command]
async fn search(state: State<'_, AppState>, query: String, channel: Option<String>) -> Res<Found> {
    node(&state)
        .await
        .search(&query, channel.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_anonymous(state: State<'_, AppState>, on: bool) -> Res<()> {
    node(&state)
        .await
        .set_anonymous(on)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_group(state: State<'_, AppState>) -> Res<()> {
    node(&state).await.delete_group().map_err(|e| e.to_string())
}

#[tauri::command]
async fn messages(
    state: State<'_, AppState>,
    channel: String,
    before_ts: Option<i64>,
    before_id: Option<String>,
    limit: Option<usize>,
) -> Res<MessagePage> {
    let before = before_ts.zip(before_id);
    node(&state)
        .await
        .messages(&channel, before, limit.unwrap_or(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send(
    state: State<'_, AppState>,
    channel: String,
    text: String,
    replies: Option<Vec<String>>,
) -> Res<MessageView> {
    node(&state)
        .await
        .send_reply(&channel, &text, &replies.unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn edit_message(state: State<'_, AppState>, id: String, text: String) -> Res<()> {
    node(&state)
        .await
        .edit_message(&id, &text)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_message(state: State<'_, AppState>, id: String) -> Res<()> {
    node(&state)
        .await
        .delete_message(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pin_message(state: State<'_, AppState>, id: String, pinned: bool) -> Res<()> {
    node(&state)
        .await
        .pin_message(&id, pinned)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pinned(state: State<'_, AppState>, channel: String) -> Res<Vec<MessageView>> {
    node(&state)
        .await
        .pinned(&channel)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn members(state: State<'_, AppState>) -> Res<Vec<Member>> {
    Ok(node(&state).await.members())
}

#[tauri::command]
async fn mark_read(state: State<'_, AppState>, channel: String) -> Res<()> {
    node(&state)
        .await
        .mark_read(&channel)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn unread(state: State<'_, AppState>) -> Res<BTreeMap<String, usize>> {
    node(&state)
        .await
        .unread_counts()
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_name(state: State<'_, AppState>, name: String) -> Res<()> {
    node(&state)
        .await
        .set_name(&name)
        .map_err(|e| e.to_string())
}

/// Your profile picture, as the bytes of a small picture the window made.
#[tauri::command]
async fn set_avatar(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Res<()> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected the picture's bytes.".into());
    };
    node(&state)
        .await
        .set_avatar(bytes)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_avatar(state: State<'_, AppState>) -> Res<()> {
    node(&state)
        .await
        .remove_avatar()
        .map_err(|e| e.to_string())
}

/// Called as you type; the core only tells the others now and then.
#[tauri::command]
async fn typing(state: State<'_, AppState>, channel: String) -> Res<()> {
    node(&state).await.typing(&channel);
    Ok(())
}

#[tauri::command]
async fn export_identity(state: State<'_, AppState>) -> Res<String> {
    Ok(node(&state).await.export_identity())
}

/// Swaps in a backed-up identity. Only on a computer that hasn't joined a group yet;
/// afterwards, join with an invite from a friend and your history syncs back.
#[tauri::command]
async fn restore_identity(app: AppHandle, state: State<'_, AppState>, key: String) -> Res<Status> {
    let mut slot = state.node.write().await;
    if slot.status().group.is_some() {
        return Err(
            "This computer is already in a group, so its identity can't be replaced.".into(),
        );
    }
    state.voice.stop();
    slot.shutdown().await;
    let restored = wired_core::restore_identity(&state.dir, &key).map_err(|e| e.to_string());
    let reopened = Node::open(&state.dir, options())
        .await
        .map_err(|e| e.to_string())?;
    if let Some(old) = state
        .forwarder
        .lock()
        .unwrap()
        .replace(forward_events(&app, &reopened))
    {
        old.abort();
    }
    *slot = reopened;
    restored?;
    Ok(slot.status())
}

/// Opens a web link in the person's normal browser.
#[tauri::command]
async fn open_url(app: AppHandle, url: String) -> Res<()> {
    let parsed = Url::parse(&url).map_err(|_| "That isn't a web address.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only web links can be opened.".into());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Where the window can play a downloaded video or audio file.
#[tauri::command]
async fn media_url(state: State<'_, AppState>, hash: String, mime: String) -> Res<Option<String>> {
    Ok(node(&state)
        .await
        .file(&hash)
        .map(|_| state.media.url(&hash, &mime)))
}

/// A link's title, description and picture (only when link previews are on).
#[tauri::command]
async fn link_preview(url: String) -> Res<Option<preview::LinkPreview>> {
    Ok(preview::fetch(&url).await)
}

// --- appearance (local only) ------------------------------------------------------

const APPEARANCE_FILE: &str = "appearance.json";
const MAX_APPEARANCE: usize = 16 * 1024;

#[tauri::command]
async fn load_appearance(state: State<'_, AppState>) -> Res<Option<String>> {
    Ok(std::fs::read_to_string(state.dir.join(APPEARANCE_FILE)).ok())
}

/// Text size: zooms the whole window, the same way on Linux and Windows.
#[tauri::command]
async fn set_zoom(window: tauri::WebviewWindow, scale: f64) -> Res<()> {
    window
        .set_zoom(scale.clamp(0.5, 2.0))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_appearance(state: State<'_, AppState>, json: String) -> Res<()> {
    if json.len() > MAX_APPEARANCE || serde_json::from_str::<serde_json::Value>(&json).is_err() {
        return Err("Those settings couldn't be saved.".into());
    }
    std::fs::write(state.dir.join(APPEARANCE_FILE), json).map_err(|e| e.to_string())
}

// --- version and updates ------------------------------------------------------------

#[derive(serde::Serialize)]
struct AppInfo {
    version: &'static str,
    /// Whether this copy can install updates by itself, and if not, why.
    can_update: bool,
    reason: Option<String>,
    last_check: Option<update::UpdateInfo>,
}

#[tauri::command]
async fn app_info(state: State<'_, AppState>) -> Res<AppInfo> {
    let (can_update, reason) = match update::install_kind() {
        update::Install::Unsupported(reason) => (false, Some(reason)),
        _ => (true, None),
    };
    Ok(AppInfo {
        version: update::CURRENT,
        can_update,
        reason,
        last_check: state.last_check.lock().unwrap().clone(),
    })
}

#[tauri::command]
async fn check_update(state: State<'_, AppState>) -> Res<update::UpdateInfo> {
    let info = update::check(&update::manifest_url()).await;
    *state.last_check.lock().unwrap() = Some(info.clone());
    Ok(info)
}

/// Downloads and verifies the new version, then restarts into it.
#[tauri::command]
async fn install_update(app: AppHandle) -> Res<()> {
    let finish = update::install(&update::manifest_url()).await?;
    update::launch(&finish)?;
    app.exit(0);
    Ok(())
}

/// On startup, quietly look for a newer version and tell the UI if there is one.
fn check_in_background(app: &AppHandle, last_check: LastCheck) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let info = update::check(&update::manifest_url()).await;
        *last_check.lock().unwrap() = Some(info.clone());
        if info.available {
            let _ = app.emit("wired-update", info);
        }
    });
}

// --- window -------------------------------------------------------------------------

fn is_app_page(url: &Url) -> bool {
    let dev =
        cfg!(debug_assertions) && url.host_str() == Some("localhost") && url.port() == Some(5173);
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost") || dev
}

/// Hands a web page the window was about to go to over to the UI, which asks
/// first and opens it in the browser.
fn open_external(app: &AppHandle, url: &Url) {
    if matches!(url.scheme(), "http" | "https") {
        let _ = app.emit("wired-link", url.as_str());
    }
}

fn data_dir(app: &AppHandle) -> PathBuf {
    match std::env::var_os(DATA_DIR_VAR) {
        Some(dir) => PathBuf::from(dir),
        None => app
            .path()
            .app_data_dir()
            .unwrap_or_else(|_| Path::new(".wired").to_path_buf()),
    }
}

pub fn run() {
    privacy::no_crash_dumps();
    let mut builder = tauri::Builder::default();
    // A second copy with its own data folder is allowed (for testing with yourself);
    // otherwise launching again just focuses the open window.
    if std::env::var_os(DATA_DIR_VAR).is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window(MAIN) {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }

    let app = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .invoke_handler(tauri::generate_handler![
            status,
            create_group,
            join,
            create_invite,
            channels,
            create_channel,
            messages,
            send,
            edit_message,
            delete_message,
            pin_message,
            pinned,
            notify::notify,
            members,
            mark_read,
            unread,
            set_name,
            set_avatar,
            remove_avatar,
            typing,
            export_identity,
            restore_identity,
            app_info,
            check_update,
            install_update,
            rename_channel,
            delete_channel,
            order_channels,
            set_admin,
            remove_member,
            set_anonymous,
            search,
            delete_group,
            load_appearance,
            save_appearance,
            set_zoom,
            link_preview,
            media_url,
            open_url,
            files::pick_files,
            files::send_files,
            files::send_bytes,
            files::clipboard_files,
            files::clipboard_picture,
            files::describe_file,
            files::download,
            files::file_path,
            files::file_head,
            files::file_text,
            files::open_file,
            files::save_file,
            files::open_files_folder,
            files::file_settings,
            files::set_file_settings,
            files::storage,
            files::clear_downloads,
            files::background_path,
            files::pick_background,
            voice::voice_join,
            voice::voice_leave,
            voice::voice_set,
            voice::voice_state,
            voice::voice_apps,
            voice::voice_share,
            screen::screen_options,
            screen::screen_start,
            screen::screen_stop,
            screen::screen_status,
            screen::screen_watch,
            screen::screen_unwatch,
            screen::screen_shown,
            screen::window_fullscreen,
            voice::voice_devices,
            voice::voice_settings,
            voice::set_voice_settings,
            voice::voice_set_volume,
            voice::voice_mute_person,
            voice::mic_test,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            // Before the window exists, so its processes are covered too.
            privacy::keep_out_of_swap();
            privacy::remove_window_dumps(&handle);
            let dir = data_dir(&handle);
            let node = tauri::async_runtime::block_on(Node::open(&dir, options()))?;
            let forwarder = forward_events(&handle, &node);
            files::allow_assets(&handle, &dir, &node.files_dir());
            let lookup_app = handle.clone();
            let lookup: media::Lookup = Arc::new(move |hash: &str| {
                let (app, hash) = (lookup_app.clone(), hash.to_string());
                Box::pin(async move {
                    let state = app.try_state::<AppState>()?;
                    crate::node(&state).await.file(&hash)
                })
            });
            let media = tauri::async_runtime::block_on(media::MediaServer::start(lookup))?;
            let last_check = LastCheck::default();
            check_in_background(&handle, last_check.clone());
            app.manage(AppState {
                node: RwLock::new(node),
                forwarder: Mutex::new(Some(forwarder)),
                voice: voice::Voice::new(&dir),
                screen: Default::default(),
                dir,
                last_check,
                media,
            });

            let nav = handle.clone();
            let popups = handle.clone();
            WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
                .title("WIRED")
                .inner_size(1280.0, 820.0)
                .min_inner_size(760.0, 520.0)
                .background_color(Color(7, 10, 14, 255))
                .on_navigation(move |url| {
                    if is_app_page(url) {
                        return true;
                    }
                    open_external(&nav, url);
                    false
                })
                .on_new_window(move |url, _features| {
                    open_external(&popups, &url);
                    NewWindowResponse::Deny
                })
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => startup_failed(&e.to_string()),
    };

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Close connections cleanly so friends see us go offline right away.
            let state = app.state::<AppState>();
            state.screen.stop();
            state.voice.stop();
            privacy::remove_window_dumps(app);
            tauri::async_runtime::block_on(async {
                let node = node(&state).await;
                let _ = tokio::time::timeout(Duration::from_secs(2), node.shutdown()).await;
            });
        }
    });
}

/// Microsoft's page for the WebView2 Runtime, which draws WIRED's window on
/// Windows.
#[cfg(windows)]
const WEBVIEW2_PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2";

/// WIRED couldn't open its window. Windows release builds have no console, so
/// without this the app would just not appear: say why instead.
fn startup_failed(error: &str) -> ! {
    eprintln!("WIRED couldn't start: {error}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                IDYES, MB_ICONERROR, MB_OK, MB_YESNO, MessageBoxW, SW_SHOWNORMAL,
            },
        };
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let webview = error.to_lowercase().contains("webview");
        let text = if webview {
            format!(
                "WIRED couldn't start because Microsoft WebView2 Runtime isn't working on this computer.\n\n{error}\n\nOpen the WebView2 download page?"
            )
        } else {
            format!("WIRED couldn't start.\n\n{error}")
        };
        let (text, title) = (wide(&text), wide("WIRED"));
        let style = if webview { MB_YESNO } else { MB_OK } | MB_ICONERROR;
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        let answer =
            unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
        if webview && answer == IDYES {
            let (open, url) = (wide("open"), wide(WEBVIEW2_PAGE));
            // SAFETY: as above; null means "no parameters / default folder".
            unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    open.as_ptr(),
                    url.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                );
            }
        }
    }
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bundled_pages_stay_in_the_window() {
        assert!(is_app_page(
            &Url::parse("tauri://localhost/index.html").unwrap()
        ));
        assert!(is_app_page(
            &Url::parse("http://tauri.localhost/index.html").unwrap()
        ));
        assert!(!is_app_page(
            &Url::parse("https://tauri.localhost.evil.com/").unwrap()
        ));
        assert!(!is_app_page(&Url::parse("https://example.com").unwrap()));
        assert!(!is_app_page(&Url::parse("http://localhost:8000").unwrap()));
    }
}
