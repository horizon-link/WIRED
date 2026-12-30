//! Keeps what's in memory off the disk, for the whole app: this process and the
//! ones that draw its window (WebKit or WebView2), which start from it.
//!
//! What's sent in anonymity mode is also encrypted in this process's memory, see
//! `wired_core::sealed`.

use tauri::AppHandle;

/// A crash writes no memory to disk. Has to run before anything else starts.
#[cfg(unix)]
pub fn no_crash_dumps() {
    // One byte rather than zero: Linux ignores zero when a program such as
    // systemd-coredump collects the dumps, but takes 1 to mean "don't".
    let limit = libc::rlimit {
        rlim_cur: 1,
        rlim_max: 1,
    };
    // SAFETY: a plain call with a valid pointer.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limit) } != 0 {
        eprintln!("couldn't turn crash dumps off");
    }
}

#[cfg(windows)]
pub fn no_crash_dumps() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetErrorMode, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };
    // SAFETY: plain calls. Processes started from here inherit it.
    unsafe { SetErrorMode(GetErrorMode() | SEM_NOGPFAULTERRORBOX) };
}

/// Asks systemd to run WIRED without swap.
#[cfg(target_os = "linux")]
pub fn keep_out_of_swap() {
    // Never holds up the window for long: without systemd, WIRED runs as usual.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ask_systemd());
    });
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => eprintln!("couldn't turn swap off for WIRED: {e}"),
        Err(_) => eprintln!("couldn't turn swap off for WIRED: systemd didn't answer"),
    }
}

/// Moves WIRED to a scope of its own that isn't allowed any swap. Waits until
/// it's there, because only processes started after that are in it too.
#[cfg(target_os = "linux")]
fn ask_systemd() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use zbus::zvariant::{OwnedObjectPath, Value};
    let pid = std::process::id();
    let name = format!("app-wired-{pid}.scope");
    let properties: Vec<(&str, Value)> = vec![
        ("Description", "WIRED".into()),
        ("Slice", "app.slice".into()),
        ("CollectMode", "inactive-or-failed".into()),
        ("PIDs", vec![pid].into()),
        ("MemorySwapMax", 0u64.into()),
    ];
    let extra: Vec<(&str, Vec<(&str, Value)>)> = Vec::new();
    let bus = zbus::blocking::Connection::session()?;
    let reply = bus.call_method(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        Some("org.freedesktop.systemd1.Manager"),
        "StartTransientUnit",
        &(name.as_str(), "fail", properties, extra),
    )?;
    let _job: OwnedObjectPath = reply.body().deserialize()?;
    for _ in 0..100 {
        if std::fs::read_to_string("/proc/self/cgroup")?.contains(&name) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err("it didn't move WIRED".into())
}

#[cfg(not(target_os = "linux"))]
pub fn keep_out_of_swap() {}

/// WebView2 writes its own crash reports, which can hold pieces of memory.
#[cfg(windows)]
pub fn remove_window_dumps(app: &AppHandle) {
    use tauri::Manager;
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let reports = dir.join("EBWebView").join("Crashpad").join("reports");
    for entry in std::fs::read_dir(reports).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(entry.path());
    }
}

#[cfg(not(windows))]
pub fn remove_window_dumps(_app: &AppHandle) {}
