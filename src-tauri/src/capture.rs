//! What can be recorded: displays, windows and regions. Everything here only looks at the desktop from outside.

use std::ffi::OsString;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

use crate::job::{Failure, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    Display { id: String },
    Window { id: isize, title: String },
    /// In pixels, from the top left corner of the display.
    Region { display: String, x: i32, y: i32, width: i32, height: i32 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub main: bool,
    #[serde(skip)]
    handle: isize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: isize,
    pub title: String,
    pub width: i32,
    pub height: i32,
}

pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                let area = info.monitorInfo.rcMonitor;
                (*(list.0 as *mut Vec<Display>)).push(Display {
                    id: text(&info.szDevice),
                    name: String::new(),
                    x: area.left,
                    y: area.top,
                    width: area.right - area.left,
                    height: area.bottom - area.top,
                    main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                    handle: monitor.0 as isize,
                });
            }
        }
        true.into()
    }
    let mut list: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|d| (!d.main, d.x, d.y));
    for (i, display) in list.iter_mut().enumerate() {
        display.name = format!("Display {}", i + 1);
    }
    list
}

pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut handles as *mut _ as isize));
    }
    handles.into_iter().filter_map(describe).collect()
}

/// Only windows a person would call a window: visible, titled, not a tool window and not ours.
fn describe(window: HWND) -> Option<Window> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if style & WS_EX_TOOLWINDOW.0 != 0 || process == std::process::id() {
            return None;
        }
        if attribute::<u32>(window, DWMWA_CLOAKED).unwrap_or_default() != 0 {
            return None;
        }
        let mut title = [0u16; 256];
        let length = GetWindowTextW(window, &mut title) as usize;
        let title = String::from_utf16_lossy(&title[..length]);
        let area = bounds(window)?;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let desktop = window == GetShellWindow();
        (!title.trim().is_empty() && !desktop && width > 80 && height > 60)
            .then(|| Window { id: window.0 as isize, title, width, height })
    }
}

fn bounds(window: HWND) -> Option<RECT> {
    attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS)
}

fn attribute<T: Default>(window: HWND, which: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    unsafe { DwmGetWindowAttribute(window, which, &mut value as *mut T as _, size_of::<T>() as u32).ok()? };
    Some(value)
}

fn text(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(wide.len())])
}

fn find_display(id: &str) -> Result<Display> {
    let mut list = displays();
    let index = list.iter().position(|d| d.id == id).unwrap_or(0);
    if list.is_empty() {
        return Err(Failure::new("Windows shows no display to record."));
    }
    Ok(list.swap_remove(index))
}

/// The place of a display on the first graphics adapter, which is the one FFmpeg duplicates.
fn output_index(display: &Display) -> Option<u32> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapter = factory.EnumAdapters1(0).ok()?;
        (0..16).map_while(|i| adapter.EnumOutputs(i).ok().map(|o| (i, o))).find_map(|(i, output)| {
            let info = output.GetDesc().ok()?;
            (text(&info.DeviceName) == display.id).then_some(i)
        })
    }
}

/// A source that is ready to record.
pub struct Grab {
    pub width: i32,
    pub height: i32,
    /// The FFmpeg filter that produces its pictures.
    pub filter: String,
}

impl Source {
    pub fn grab(&self, fps: u32) -> Result<Grab> {
        match self {
            Source::Display { id } => {
                let display = find_display(id)?;
                Ok(display.grab(fps, 0, 0, display.width, display.height))
            }
            Source::Region { display, x, y, width, height } => {
                let display = find_display(display)?;
                let (x, y) = ((*x).clamp(0, display.width - 16), (*y).clamp(0, display.height - 16));
                let (width, height) = ((*width).min(display.width - x) & !1, (*height).min(display.height - y) & !1);
                if width < 16 || height < 16 {
                    return Err(Failure::new("That region is too small. Draw a bigger one."));
                }
                Ok(display.grab(fps, x, y, width, height))
            }
            Source::Window { id, title } => {
                let window = HWND(*id as *mut _);
                let area = unsafe { IsWindow(Some(window)).as_bool() }.then(|| bounds(window)).flatten();
                let Some(area) = area else {
                    return Err(Failure::new(format!("The window \"{title}\" is no longer open. Pick it again.")));
                };
                if unsafe { IsIconic(window).as_bool() } {
                    return Err(Failure::new(format!("The window \"{title}\" is minimized. Open it first.")));
                }
                let (width, height) = ((area.right - area.left) & !1, (area.bottom - area.top) & !1);
                // A window that is resized later is fitted into its first size.
                // Windows sends nothing while a window stands still. dup_frames repeats the last picture then.
                let filter = format!(
                    "gfxcapture=hwnd={id}:max_framerate={fps}:dup_frames=1:width={width}:height={height}:resize_mode=scale_aspect"
                );
                Ok(Grab { width, height, filter })
            }
        }
    }

    /// True once the recorded window has been closed.
    pub fn is_gone(&self) -> bool {
        matches!(self, Source::Window { id, .. } if !unsafe { IsWindow(Some(HWND(*id as *mut _))).as_bool() })
    }

    /// Window numbers change when a program is started again, so a lost window is looked up by its title.
    pub fn found_again(self) -> Self {
        match &self {
            Source::Window { title, .. } if self.is_gone() => match windows().into_iter().find(|w| w.title == *title) {
                Some(window) => Source::Window { id: window.id, title: window.title },
                None => self,
            },
            _ => self,
        }
    }

    /// Where the source is on the desktop right now, for the small preview.
    fn area(&self) -> Option<RECT> {
        match self {
            Source::Window { id, .. } => {
                let window = HWND(*id as *mut _);
                unsafe { IsWindow(Some(window)).as_bool() && !IsIconic(window).as_bool() }.then(|| bounds(window)).flatten()
            }
            Source::Display { id } => find_display(id).ok().map(|d| RECT { left: d.x, top: d.y, right: d.x + d.width, bottom: d.y + d.height }),
            Source::Region { display, x, y, width, height } => find_display(display).ok().map(|d| {
                let (left, top) = (d.x + x, d.y + y);
                RECT { left, top, right: left + width, bottom: top + height }
            }),
        }
    }

    /// A small JPEG of the source, copied from the desktop.
    pub fn preview(&self) -> Option<Vec<u8>> {
        let area = self.area()?;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let scale = (960.0 / f64::from(width)).min(540.0 / f64::from(height)).min(1.0);
        let small = |v: i32| ((f64::from(v) * scale) as i32).max(1);
        let pixels = copy_desktop(area, small(width), small(height))?;
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&pixels).ok()?;
        Some(jpeg)
    }
}

impl Display {
    fn grab(&self, fps: u32, x: i32, y: i32, width: i32, height: i32) -> Grab {
        let filter = match output_index(self) {
            Some(index) => format!("ddagrab=output_idx={index}:framerate={fps}:offset_x={x}:offset_y={y}:video_size={width}x{height}"),
            // A display on another graphics adapter.
            None => format!(
                "gfxcapture=hmonitor={}:max_framerate={fps}:dup_frames=1:crop_left={x}:crop_top={y}:crop_right={}:crop_bottom={}",
                self.handle,
                self.width - x - width,
                self.height - y - height
            ),
        };
        Grab { width, height, filter }
    }
}

fn copy_desktop(area: RECT, width: i32, height: i32) -> Option<image::RgbImage> {
    let mut data = vec![0u8; (width * height * 4) as usize];
    let copied = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        SetStretchBltMode(memory, HALFTONE);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let drawn = StretchBlt(memory, 0, 0, width, height, Some(screen), area.left, area.top, w, h, SRCCOPY).as_bool();
        SelectObject(memory, old);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let lines = GetDIBits(memory, bitmap, 0, height as u32, Some(data.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        drawn && lines == height
    };
    if !copied {
        return None;
    }
    let rgb = data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    image::RgbImage::from_raw(width as u32, height as u32, rgb)
}

/// True while a game owns the whole screen, which Windows may not let anyone record.
pub fn exclusive_full_screen() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

/// Scales inside FFmpeg and hands over pixels the encoder can take, in the color matrix that players expect of HD video.
pub fn filter(grab: &Grab, size: Option<(i32, i32)>, pixels: &str) -> OsString {
    let resize = size.map(|(w, h)| format!("{w}:{h}:")).unwrap_or_default();
    format!("{},showinfo,hwdownload,format=bgra,scale={resize}flags=fast_bilinear:threads=4:out_color_matrix=bt709:out_range=tv,format={pixels}[v]", grab.filter).into()
}
