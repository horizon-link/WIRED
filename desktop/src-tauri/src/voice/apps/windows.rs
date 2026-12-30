//! Windows: the list comes from the volume mixer's sessions, and the sound
//! from "process loopback", which records one program and what it started.
//! Needs Windows 10 version 2004 or later.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
            AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
            AudioSessionStateActive, DEVICE_STATE_ACTIVE, IActivateAudioInterfaceAsyncOperation,
            IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
            IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eRender,
        },
        System::{
            Com::{
                BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                CreateEventW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW, WaitForSingleObject,
            },
            Variant::VT_BLOB,
        },
    },
    core::{Interface, PWSTR, Ref, implement},
};

use super::{App, Samples, Source, Stream};

/// Sound samples as 32-bit floats.
const FORMAT_FLOAT: u16 = 3;

pub struct System;

/// A thread of its own per program: it waits for sound and passes it on.
pub struct Recording {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Closes a handle when it goes out of use.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: we opened it, and nobody else closes it.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn use_com() {
    // Already set up on this thread is fine too.
    // SAFETY: a plain call.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// The full path of a program that's running.
fn program(pid: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: the buffer and its length go together.
    unsafe {
        let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
    }
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

/// Which process started which.
fn parents() -> HashMap<u32, u32> {
    let mut parents = HashMap::new();
    // SAFETY: the entry says its own size, as Windows asks.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return parents;
        };
        let all = Owned(all);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(all.0, &mut entry).is_ok();
        while more {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(all.0, &mut entry).is_ok();
        }
    }
    parents
}

/// Whether a process is WIRED (this one or another that's open) or was started
/// by it: WebView2 plays its sound. Sharing that would send everyone in the call
/// their own voice back.
fn is_ours(mut pid: u32, parents: &HashMap<u32, u32>) -> bool {
    let me = std::process::id();
    for _ in 0..12 {
        let wired = || program(pid).is_some_and(|p| name(&p) == "Wired-desktop");
        if pid == me || wired() {
            return true;
        }
        match parents.get(&pid) {
            Some(&parent) if parent != 0 && parent != pid => pid = parent,
            _ => return false,
        }
    }
    false
}

/// "C:\…\Spotify.exe" → "Spotify"
fn name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let mut letters = stem.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

impl System {
    pub fn new() -> anyhow::Result<Self> {
        use_com();
        Ok(Self)
    }
}

impl Source for System {
    type Recording = Recording;

    fn streams(&self) -> anyhow::Result<Vec<Stream>> {
        use_com();
        let mut pids = Vec::new();
        // SAFETY: COM is set up on this thread, and every object is owned.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            // Every output, in case the app doesn't use the default one.
            let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..outputs.GetCount()? {
                let Ok(manager) = outputs
                    .Item(i)
                    .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                else {
                    continue;
                };
                let sessions = manager.GetSessionEnumerator()?;
                for j in 0..sessions.GetCount()? {
                    let Ok(session) = sessions
                        .GetSession(j)
                        .and_then(|s| s.cast::<IAudioSessionControl2>())
                    else {
                        continue;
                    };
                    let playing = session
                        .GetState()
                        .is_ok_and(|s| s == AudioSessionStateActive);
                    if let Ok(pid) = session.GetProcessId()
                        && playing
                        && pid != 0
                    {
                        pids.push(pid);
                    }
                }
            }
        }
        pids.sort_unstable();
        pids.dedup();
        let parents = parents();
        // Recording a program includes what it started: don't add those twice.
        let started_by_another = |pid: u32| {
            let mut at = pid;
            for _ in 0..12 {
                match parents.get(&at) {
                    Some(&parent) if parent != 0 && parent != at => at = parent,
                    _ => return false,
                }
                if pids.contains(&at) {
                    return true;
                }
            }
            false
        };
        Ok(pids
            .iter()
            .copied()
            .filter(|pid| !is_ours(*pid, &parents) && !started_by_another(*pid))
            .filter_map(|pid| {
                let path = program(pid)?;
                Some(Stream {
                    key: pid,
                    app: App {
                        name: name(&path),
                        id: path.to_lowercase(),
                    },
                })
            })
            .collect())
    }

    fn record(&self, key: u32, into: Samples, _give_up: &AtomicBool) -> anyhow::Result<Recording> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let thread = {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("wired-app-sound".into())
                .spawn(move || {
                    use_com();
                    if let Err(e) = record(key, &into, &stop, &ready) {
                        let _ = ready.send(Err(e));
                    }
                })?
        };
        let recording = Recording {
            stop,
            thread: Some(thread),
        };
        started
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| anyhow::anyhow!("The sound system didn't answer."))??;
        Ok(recording)
    }
}

/// Tells the waiting thread that Windows is done.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Asks Windows for the sound of one program.
fn open(pid: u32) -> anyhow::Result<IAudioClient> {
    let mut wanted = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Never dropped: it would try to free `wanted`, which is ours.
    let params = std::mem::ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&raw mut wanted).cast(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let (tx, rx) = mpsc::channel();
    let done: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
    // SAFETY: `wanted` and `params` outlive the operation, which we wait for.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*params),
            &done,
        )?;
        // Windows always finishes this, and reads `wanted` until then.
        rx.recv()?;
        let mut result = windows::core::HRESULT(0);
        let mut client = None;
        operation.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client
            .ok_or_else(|| anyhow::anyhow!("Windows gave no sound for that app."))?
            .cast()
            .map_err(Into::into)
    }
}

fn record(
    pid: u32,
    into: &Samples,
    stop: &AtomicBool,
    ready: &mpsc::Sender<anyhow::Result<()>>,
) -> anyhow::Result<()> {
    let client = open(pid).map_err(|e| {
        anyhow::anyhow!("Sharing an app's sound needs Windows 10 2004 or later. ({e})")
    })?;
    let format = WAVEFORMATEX {
        wFormatTag: FORMAT_FLOAT,
        nChannels: 2,
        nSamplesPerSec: super::super::dsp::RATE,
        nAvgBytesPerSec: super::super::dsp::RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // SAFETY: COM objects used on the thread that made them; each buffer is
    // read before it's given back.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            // 20 ms, in units of 100 ns.
            200_000,
            0,
            &format,
            None,
        )?;
        let event = Owned(CreateEventW(None, false, false, None)?);
        client.SetEventHandle(event.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let _ = ready.send(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            if WaitForSingleObject(event.0, 100) != WAIT_OBJECT_0 {
                continue;
            }
            while capture.GetNextPacketSize().unwrap_or(0) > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let samples = frames as usize * 2;
                if let Ok(mut q) = into.lock() {
                    if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        q.extend(std::iter::repeat_n(0.0, samples));
                    } else {
                        let data = data.cast::<f32>();
                        q.extend((0..samples).map(|i| data.add(i).read_unaligned()));
                    }
                    let extra = q.len().saturating_sub(48_000) / 2 * 2;
                    q.drain(..extra);
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_get_a_name_people_know() {
        assert_eq!(
            name(r"C:\Users\kei\AppData\Roaming\Spotify\Spotify.exe"),
            "Spotify"
        );
        assert_eq!(
            name(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            "Firefox"
        );
        assert_eq!(name("TIDAL.exe"), "TIDAL");
    }

    #[test]
    fn our_own_sound_is_left_out() {
        let parents = parents();
        assert!(parents.contains_key(&std::process::id()));
        assert!(is_ours(std::process::id(), &parents));
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 3 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        assert!(is_ours(child.id(), &super::parents()));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Recording needs no sound card, so this also runs where there's none.
    #[test]
    fn a_program_can_be_recorded() {
        let system = System::new().unwrap();
        let samples = Samples::default();
        let recording = system
            .record(std::process::id(), samples, &AtomicBool::new(false))
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        drop(recording);
    }
}
