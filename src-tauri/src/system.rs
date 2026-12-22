//! Small favors asked of Windows: staying awake, short tones, opening files and running only once.

use std::marker::PhantomData;
use std::path::Path;
use std::sync::OnceLock;
use std::thread;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// Keeps the PC from falling asleep while it lives. Windows ties this to the thread, so it must stay on one.
pub struct Awake(PhantomData<*const ()>);

impl Awake {
    pub fn system() -> Self {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self(PhantomData)
    }

    /// Also keeps the screen on, which a screen recording needs.
    pub fn screen() -> Self {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
        Self(PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Cue {
    Started,
    Saved,
    Failed,
}

/// Plays a short cue and returns when it is over.
pub fn play(cue: Cue) {
    let tones: &[(u32, u32)] = match cue {
        Cue::Started => &[(660, 80), (990, 110)],
        Cue::Saved => &[(990, 80), (660, 110)],
        Cue::Failed => &[(330, 300)],
    };
    for &(pitch, length) in tones {
        let _ = unsafe { Beep(pitch, length) };
    }
}

/// Opens a file or folder with the program Windows has set for it.
pub fn open(path: &Path) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

static WAKE_UP: OnceLock<usize> = OnceLock::new();

/// True for the first Darzi. A later one asks the first to come forward and should then leave.
pub fn is_first() -> bool {
    unsafe {
        let Ok(event) = CreateEventW(None, false, false, w!("Local\\Darzi.come-forward")) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
            return false;
        }
        let _ = WAKE_UP.set(event.0 as usize);
        true
    }
}

/// Calls `show` whenever another Darzi was started. The thread sleeps the rest of the time.
pub fn on_second_start(show: impl Fn() + Send + 'static) {
    let Some(&event) = WAKE_UP.get() else { return };
    thread::spawn(move || {
        while unsafe { WaitForSingleObject(HANDLE(event as *mut _), INFINITE) }.0 == 0 {
            show();
        }
    });
}
