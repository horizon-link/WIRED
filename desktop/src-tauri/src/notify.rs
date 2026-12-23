//! Desktop notifications, shown only while WIRED's window isn't in front.
//! Clicking one brings WIRED up and opens the channel.
//!
//! The window decides what's worth a notification and what it says (see
//! client/src/lib/notify.ts); this part puts it on the screen.

use tauri::{AppHandle, Emitter, Manager};

use crate::MAIN;

/// More than any notification shows.
const MAX_CHARS: usize = 300;

/// Brings the window up and tells it which channel to open.
fn open(app: &AppHandle, channel: &str) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit("wired-open", channel);
}

/// Shows a notification, unless the window is in front. Resolves to whether it
/// was shown.
#[tauri::command]
pub async fn notify(
    app: AppHandle,
    title: String,
    body: String,
    channel: String,
) -> Result<bool, String> {
    let in_front = app
        .get_webview_window(MAIN)
        .is_some_and(|w| w.is_focused().unwrap_or(false));
    if in_front {
        return Ok(false);
    }
    let cut = |s: &str| s.chars().take(MAX_CHARS).collect::<String>();
    platform::show(&app, &cut(&title), &cut(&body), &channel)
        .await
        .inspect_err(|e| eprintln!("couldn't show a notification: {e}"))?;
    Ok(true)
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    use futures_util::StreamExt;
    use tauri::AppHandle;
    use tokio::sync::OnceCell;
    use zbus::{Connection, Proxy, zvariant::Value};

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    struct Server {
        proxy: Proxy<'static>,
        /// Whether it reads `<b>` and the like in the text, so ours must be escaped.
        markup: bool,
        /// Notifications on screen, and the channel each one is about.
        shown: Arc<Mutex<HashMap<u32, String>>>,
    }

    static SERVER: OnceCell<Server> = OnceCell::const_new();

    async fn connect(app: &AppHandle) -> zbus::Result<Server> {
        let connection = Connection::session().await?;
        let proxy = Proxy::new(&connection, SERVICE, PATH, SERVICE).await?;
        let abilities: Vec<String> = proxy.call("GetCapabilities", &()).await?;
        let shown: Arc<Mutex<HashMap<u32, String>>> = Arc::default();

        let mut clicks = proxy.receive_signal("ActionInvoked").await?;
        let mut closed = proxy.receive_signal("NotificationClosed").await?;
        let (app, on_screen) = (app.clone(), shown.clone());
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::select! {
                    Some(signal) = clicks.next() => {
                        if let Ok((id, _)) = signal.body().deserialize::<(u32, String)>() {
                            let channel = on_screen.lock().unwrap().remove(&id);
                            if let Some(channel) = channel {
                                super::open(&app, &channel);
                            }
                        }
                    }
                    Some(signal) = closed.next() => {
                        if let Ok((id, _)) = signal.body().deserialize::<(u32, u32)>() {
                            on_screen.lock().unwrap().remove(&id);
                        }
                    }
                    else => break,
                }
            }
        });
        Ok(Server {
            proxy,
            markup: abilities.iter().any(|a| a == "body-markup"),
            shown,
        })
    }

    pub fn escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    pub async fn show(
        app: &AppHandle,
        title: &str,
        body: &str,
        channel: &str,
    ) -> Result<(), String> {
        let server = SERVER
            .get_or_try_init(|| connect(app))
            .await
            .map_err(|e| e.to_string())?;
        let body = if server.markup {
            escape(body)
        } else {
            body.to_string()
        };
        // One notification per channel: a new one takes the old one's place.
        let replaces = server
            .shown
            .lock()
            .unwrap()
            .iter()
            .find(|(_, c)| *c == channel)
            .map_or(0, |(id, _)| *id);
        let hints = HashMap::from([
            ("desktop-entry", Value::from("wired")),
            ("category", Value::from("im.received")),
        ]);
        let id: u32 = server
            .proxy
            .call(
                "Notify",
                &(
                    "WIRED",
                    replaces,
                    "wired",
                    title,
                    body.as_str(),
                    vec!["default", "Open"],
                    hints,
                    -1i32,
                ),
            )
            .await
            .map_err(|e| e.to_string())?;
        let mut shown = server.shown.lock().unwrap();
        shown.remove(&replaces);
        shown.insert(id, channel.to_string());
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use tauri::AppHandle;
    use tauri_winrt_notification::{Sound, Toast};

    pub async fn show(
        app: &AppHandle,
        title: &str,
        body: &str,
        channel: &str,
    ) -> Result<(), String> {
        // Windows shows notifications only from apps with a Start menu entry.
        // The installer makes one under this id; a copy run straight from a
        // build folder has none and borrows PowerShell's.
        let id = if cfg!(debug_assertions) {
            Toast::POWERSHELL_APP_ID
        } else {
            app.config().identifier.as_str()
        };
        let (app, channel) = (app.clone(), channel.to_string());
        Toast::new(id)
            .title(title)
            .text1(body)
            .sound(Some(Sound::Default))
            .on_activated(move |_| {
                super::open(&app, &channel);
                Ok(())
            })
            .show()
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use tauri::AppHandle;

    pub async fn show(_: &AppHandle, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("Notifications aren't supported on this system yet.".into())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn text_from_friends_cannot_add_markup() {
        assert_eq!(
            super::platform::escape("<img src='http://x'> & co"),
            "&lt;img src='http://x'&gt; &amp; co"
        );
    }
}
