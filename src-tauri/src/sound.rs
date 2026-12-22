//! Captures what the PC plays and the microphone, and mixes both into one 48 kHz stereo stream on the system clock.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::core::{HSTRING, Result as WinResult};

use crate::job::{Failure, Result};

pub const RATE: i64 = 48_000;
type Frame = [f32; 2];

/// System clock in units of 100 ns, the unit WASAPI stamps its packets with.
pub fn now() -> i64 {
    static FREQUENCY: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut value = 0;
        unsafe { let _ = QueryPerformanceFrequency(&mut value); }
        value.max(1)
    });
    let mut count = 0;
    unsafe { let _ = QueryPerformanceCounter(&mut count); }
    (i128::from(count) * 10_000_000 / i128::from(frequency)) as i64
}

fn to_frame(time: i64) -> i64 {
    (i128::from(time) * i128::from(RATE) / 10_000_000) as i64
}

/// Recent sound of one device, placed on the system clock.
#[derive(Default)]
struct Ring {
    start: i64,
    frames: VecDeque<Frame>,
}

impl Ring {
    const LIMIT: usize = 5 * RATE as usize;

    fn end(&self) -> i64 {
        self.start + self.frames.len() as i64
    }

    fn push(&mut self, at: i64, frames: impl Iterator<Item = Frame>) {
        let drift = at - self.end();
        let mut skip = 0;
        if self.frames.is_empty() {
            // A late packet loses the part whose time has already been written.
            skip = (self.start - at).max(0) as usize;
            self.start = self.start.max(at);
        } else if drift > RATE / 50 {
            // Nothing was playing for a while.
            let gap = (drift as usize).min(Self::LIMIT);
            self.frames.extend(std::iter::repeat_n([0.0; 2], gap));
        } else if drift < -RATE / 50 {
            skip = (-drift) as usize;
        } else if drift < -RATE / 200 {
            // The sound card clock runs a little fast. One frame per packet cannot be heard.
            skip = 1;
        } else if drift > RATE / 200 {
            let last = self.frames.back().copied().unwrap_or_default();
            self.frames.push_back(last);
        }
        self.frames.extend(frames.skip(skip));
        let extra = self.frames.len().saturating_sub(Self::LIMIT);
        self.frames.drain(..extra);
        self.start += extra as i64;
    }

    /// Adds the frames from `from` on to `mix` and forgets them.
    fn take(&mut self, from: i64, mix: &mut [Frame]) {
        for (i, out) in mix.iter_mut().enumerate() {
            let index = from + i as i64 - self.start;
            if let Some(frame) = usize::try_from(index).ok().and_then(|i| self.frames.get(i)) {
                out[0] += frame[0];
                out[1] += frame[1];
            }
        }
        let done = (from + mix.len() as i64 - self.start).clamp(0, self.frames.len() as i64);
        self.frames.drain(..done as usize);
        self.start = self.start.max(from + mix.len() as i64);
    }
}

#[derive(Default)]
struct Device {
    ring: Mutex<Ring>,
    /// Loudest sample since the meter was last read, as f32 bits.
    peak: AtomicU32,
    missing: AtomicBool,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Levels {
    pub system: Option<f32>,
    pub microphone: Option<f32>,
}

/// Open devices. They close when this is dropped.
pub struct Sound {
    system: Option<Arc<Device>>,
    microphone: Option<Arc<Device>>,
    stop: Arc<AtomicBool>,
}

impl Sound {
    pub fn open(system: bool, microphone: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let device = |wanted: bool, flow: EDataFlow| {
            wanted.then(|| {
                let device = Arc::new(Device::default());
                let (shared, stop) = (device.clone(), stop.clone());
                thread::spawn(move || listen(flow, &shared, &stop));
                device
            })
        };
        Self { system: device(system, eRender), microphone: device(microphone, eCapture), stop: stop.clone() }
    }

    pub fn is_on(&self) -> bool {
        self.system.is_some() || self.microphone.is_some()
    }

    pub fn levels(&self) -> Levels {
        let read = |device: &Option<Arc<Device>>| {
            let device = device.as_ref().filter(|d| !d.missing.load(Ordering::Relaxed))?;
            Some(f32::from_bits(device.peak.swap(0, Ordering::Relaxed)).min(1.0))
        };
        Levels { system: read(&self.system), microphone: read(&self.microphone) }
    }

    pub fn microphone_missing(&self) -> bool {
        self.microphone.as_ref().is_some_and(|d| d.missing.load(Ordering::Relaxed))
    }

    fn mix(&self, from: i64, count: usize) -> Vec<Frame> {
        let mut mix = vec![[0.0; 2]; count];
        for device in [&self.system, &self.microphone].into_iter().flatten() {
            device.ring.lock().unwrap().take(from, &mut mix);
        }
        for value in mix.iter_mut().flatten() {
            *value = value.clamp(-1.0, 1.0);
        }
        mix
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Keeps one default device open and follows the user to another one, such as new headphones.
fn listen(flow: EDataFlow, device: &Device, stop: &AtomicBool) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        while !stop.load(Ordering::SeqCst) {
            if capture(flow, device, stop).is_err() {
                device.missing.store(true, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(500));
            }
        }
        CoUninitialize();
    }
}

unsafe fn default_device(devices: &IMMDeviceEnumerator, flow: EDataFlow) -> WinResult<(IMMDevice, String)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(flow, eConsole)?;
        let id = device.GetId()?;
        let name = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as _));
        Ok((device, name))
    }
}

unsafe fn capture(flow: EDataFlow, device: &Device, stop: &AtomicBool) -> WinResult<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let (endpoint, id) = default_device(&devices, flow)?;
        let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: 3, // 32-bit float
            nChannels: 2,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if flow == eRender {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)?;
        let reader: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        device.missing.store(false, Ordering::Relaxed);

        let mut checked = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            while reader.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut state, mut time) = (std::ptr::null_mut(), 0, 0, 0u64);
                reader.GetBuffer(&mut data, &mut count, &mut state, None, Some(&mut time))?;
                let silent = state & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let at = if state & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || time == 0 {
                    to_frame(now()) - i64::from(count)
                } else {
                    to_frame(time as i64)
                };
                let frames = std::slice::from_raw_parts(data as *const Frame, if silent { 0 } else { count as usize });
                let peak = frames.iter().flatten().fold(0f32, |peak, value| peak.max(value.abs()));
                if peak > f32::from_bits(device.peak.load(Ordering::Relaxed)) {
                    device.peak.store(peak.to_bits(), Ordering::Relaxed);
                }
                device.ring.lock().unwrap().push(at, frames.iter().copied());
                reader.ReleaseBuffer(count)?;
            }
            if checked.elapsed() > Duration::from_secs(2) {
                checked = Instant::now();
                if default_device(&devices, flow)?.1 != id {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = client.Stop();
        Ok(())
    }
}

/// Learns when the first captured picture happened, from the arrival time of the pictures.
#[derive(Default)]
pub struct Clock(Mutex<ClockState>);

#[derive(Default)]
struct ClockState {
    first: Option<i64>,
    pictures: u32,
    origin: i64,
}

impl Clock {
    /// `pts` is in seconds from the first picture.
    pub fn picture(&self, pts: f64) {
        let mut state = self.0.lock().unwrap();
        let origin = now() - (pts * 1e7) as i64;
        // The fastest arrival is the one closest to the truth.
        state.origin = if state.first.is_none() { origin } else { state.origin.min(origin) };
        state.first.get_or_insert(now());
        state.pictures += 1;
    }

    pub fn started(&self) -> bool {
        self.0.lock().unwrap().first.is_some()
    }

    pub fn pictures(&self) -> u32 {
        self.0.lock().unwrap().pictures
    }

    /// Known once a few pictures have come in.
    fn origin(&self) -> Option<i64> {
        let state = self.0.lock().unwrap();
        let first = state.first?;
        (state.pictures >= 10 || now() - first > 7_000_000).then_some(state.origin)
    }
}

/// The mixed sound as a named pipe that FFmpeg reads like a file.
pub struct Feed {
    name: String,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Feed {
    pub fn start(sound: Arc<Sound>, clock: Arc<Clock>) -> Result<Self> {
        let name = format!(r"\\.\pipe\darzi-{}-{}", std::process::id(), now());
        let pipe = unsafe {
            CreateNamedPipeW(&HSTRING::from(&name), PIPE_ACCESS_OUTBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 1 << 20, 0, 0, None)
        };
        if pipe.is_invalid() {
            return Err(Failure::with_log("The sound recorder could not start.", windows::core::Error::from_thread().to_string()));
        }
        let file = unsafe { File::from_raw_handle(pipe.0 as _) };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            use std::os::windows::io::AsRawHandle;
            // An error here only means that FFmpeg was quicker and is already connected.
            let _ = unsafe { ConnectNamedPipe(windows::Win32::Foundation::HANDLE(file.as_raw_handle() as _), None) };
            let _ = feed(file, &sound, &clock, &stopped);
        });
        Ok(Self { name, stop, thread: Some(thread) })
    }

    pub fn input(&self) -> Vec<OsString> {
        crate::args![
            "-thread_queue_size", "4096", "-probesize", "32", "-analyzeduration", "0", "-f", "f32le", "-ar", RATE.to_string(),
            "-ch_layout", "stereo", "-i", &self.name
        ]
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Frees the thread if FFmpeg never came to read.
        let _ = File::open(&self.name);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn feed(mut pipe: File, sound: &Sound, clock: &Clock, stop: &AtomicBool) -> std::io::Result<()> {
    let mut write = |frames: &[Frame]| {
        let bytes: Vec<u8> = frames.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        pipe.write_all(&bytes)
    };
    // FFmpeg wants to see some sound before it starts the screen capture.
    let mut sent = RATE / 10;
    write(&vec![[0.0; 2]; sent as usize])?;
    while !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(20));
        let Some(origin) = clock.origin() else { continue };
        // Stay a little behind, so late packets still find their place.
        let from = to_frame(origin) + sent;
        let ready = to_frame(now()) - RATE * 15 / 100 - from;
        if ready > 0 {
            let count = ready.min(RATE);
            write(&sound.mix(from, count as usize))?;
            sent += count;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(from: i64, count: i64) -> impl Iterator<Item = Frame> {
        (from..from + count).map(|i| [i as f32, -(i as f32)])
    }

    #[test]
    fn ring_keeps_sound_on_the_clock() {
        let mut ring = Ring::default();
        ring.push(1000, tone(1000, 480));
        ring.push(1480, tone(1480, 480));
        // A pause of 5000 frames, then more sound.
        ring.push(6960, tone(6960, 480));
        let mut mix = vec![[0.0; 2]; 7000];
        ring.take(500, &mut mix);
        assert_eq!(mix[0], [0.0; 2]);
        assert_eq!(mix[500], [1000.0, -1000.0]);
        assert_eq!(mix[1459], [1959.0, -1959.0]);
        assert_eq!(mix[1460], [0.0; 2]);
        assert_eq!(mix[6460], [6960.0, -6960.0]);
        // Overlapping packets do not push later sound back.
        ring.push(7440 - 1200, tone(6240, 1500));
        let mut rest = vec![[0.0; 2]; 40];
        ring.take(7500, &mut rest);
        assert_eq!(rest[0], [7500.0, -7500.0]);
    }
}
