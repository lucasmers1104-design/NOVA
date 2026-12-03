//! NOVA Vision's screenshots. Only taken when the user asks: the panel's
//! screen button, a confirmed `look_at_screen` request, or a spoken "look at
//! my screen". NOVA's own dot and panel are excluded from every capture, and
//! images stay in memory for the conversation only.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

type CommandResult<T> = Result<T, String>;

/// Longest image edge sent to vision models; larger screenshots are scaled down.
pub const MAX_EDGE: u32 = 1568;

/// The window the user was in before opening NOVA AI (raw HWND, 0 = none).
static PREVIOUS_WINDOW: AtomicIsize = AtomicIsize::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    /// A display by its index in `targets().screens`.
    Screen { index: usize },
    /// The window the user was working in before opening NOVA AI.
    Window,
    /// Every display at once, side by side as they are arranged (1.12.2).
    All,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenInfo {
    index: usize,
    label: String,
    primary: bool,
    width: u32,
    height: u32,
    /// The screen the user's window (or the dot) is on.
    current: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Targets {
    screens: Vec<ScreenInfo>,
    window: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Screenshot {
    pub label: String,
    pub png_base64: String,
    pub width: u32,
    pub height: u32,
    /// Where the picture sits on the virtual desktop (1.13): image pixels back to screen pixels.
    pub geometry: Geometry,
}

/// The area a screenshot shows, in physical virtual-desktop pixels, and the size the
/// model saw it in. NOVA 1.13's pointing, clicking and aiming tools take coordinates in
/// the model's picture and map them back with this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub image_width: u32,
    pub image_height: u32,
}

impl Geometry {
    /// A point in the picture → the screen pixel it shows; `None` outside the picture.
    pub fn to_screen(&self, ix: f64, iy: f64) -> Option<(i32, i32)> {
        let inside = ix.is_finite() && iy.is_finite() && ix >= 0.0 && iy >= 0.0 && ix <= self.image_width as f64 && iy <= self.image_height as f64;
        if !inside || self.image_width == 0 || self.image_height == 0 {
            return None;
        }
        let sx = self.x as f64 + ix * self.width as f64 / self.image_width as f64;
        let sy = self.y as f64 + iy * self.height as f64 / self.image_height as f64;
        let right = (self.x + self.width as i32 - 1) as f64;
        let bottom = (self.y + self.height as i32 - 1) as f64;
        Some((sx.round().min(right) as i32, sy.round().min(bottom) as i32))
    }

    /// Screen pixels per picture pixel.
    pub fn scale(&self) -> f64 {
        if self.image_width == 0 { 1.0 } else { self.width as f64 / self.image_width as f64 }
    }
}

/// The last screenshot's geometry: what "x, y" in the pointing tools refer to.
static LAST_SHOT: Mutex<Option<Geometry>> = Mutex::new(None);

pub fn last_geometry() -> Option<Geometry> {
    *LAST_SHOT.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn remember(geometry: Geometry) {
    *LAST_SHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(geometry);
}

/// Averages blocks of pixels so the longest edge is at most `max_edge`.
pub fn downscale(rgba: &[u8], width: u32, height: u32, max_edge: u32) -> (Vec<u8>, u32, u32) {
    let longest = width.max(height);
    if longest <= max_edge || width == 0 || height == 0 {
        return (rgba.to_vec(), width, height);
    }
    let scale = max_edge as f64 / longest as f64;
    let (dw, dh) = (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1));
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let y0 = (dy as u64 * height as u64 / dh as u64) as u32;
        let y1 = (((dy + 1) as u64 * height as u64 / dh as u64) as u32).max(y0 + 1).min(height);
        for dx in 0..dw {
            let x0 = (dx as u64 * width as u64 / dw as u64) as u32;
            let x1 = (((dx + 1) as u64 * width as u64 / dw as u64) as u32).max(x0 + 1).min(width);
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                let row = (y * width) as usize * 4;
                for x in x0..x1 {
                    let i = row + x as usize * 4;
                    for c in 0..4 {
                        sum[c] += rgba[i + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((dy * dw + dx) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    (out, dw, dh)
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, SRCCOPY,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    pub fn hwnd(raw: isize) -> HWND {
        HWND(raw as *mut core::ffi::c_void)
    }

    /// The foreground window, unless it belongs to NOVA itself.
    pub fn foreign_foreground() -> Option<isize> {
        // SAFETY: plain queries on window handles.
        unsafe {
            let window = GetForegroundWindow();
            if window.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, Some(&mut pid));
            (pid != std::process::id()).then_some(window.0 as isize)
        }
    }

    pub fn window_title(raw: isize) -> Option<String> {
        let window = hwnd(raw);
        // SAFETY: the buffer outlives the call; the handle is checked first.
        unsafe {
            if !IsWindow(Some(window)).as_bool() || !IsWindowVisible(window).as_bool() {
                return None;
            }
            let mut buffer = [0u16; 256];
            let len = GetWindowTextW(window, &mut buffer);
            let title = String::from_utf16_lossy(&buffer[..len.max(0) as usize]);
            (!title.trim().is_empty()).then_some(title)
        }
    }

    pub fn window_center(raw: isize) -> Option<(i32, i32)> {
        let mut rect = RECT::default();
        // SAFETY: valid out pointer.
        unsafe { GetWindowRect(hwnd(raw), &mut rect).ok()? };
        Some(((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2))
    }

    pub fn exclude_from_capture(windows: &[isize], exclude: bool) {
        for &raw in windows {
            // SAFETY: changes only how NOVA's own windows appear in captures.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd(raw), if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
        }
    }

    /// Reads a GDI bitmap as top-down BGRA.
    unsafe fn read_bitmap(dc: HDC, bitmap: windows::Win32::Graphics::Gdi::HBITMAP, width: i32, height: i32) -> Result<Vec<u8>, String> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        // SAFETY: the buffer holds exactly width × height 32-bit pixels.
        let lines = unsafe { GetDIBits(dc, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) };
        if lines != height {
            return Err("Windows didn't return the screenshot pixels".into());
        }
        Ok(pixels)
    }

    /// BGRA (alpha ignored) → opaque RGBA.
    fn to_rgba(mut bgra: Vec<u8>) -> Vec<u8> {
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        bgra
    }

    /// Copies a rectangle of the desktop (physical pixels).
    pub fn capture_rect(x: i32, y: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
        if width <= 0 || height <= 0 {
            return Err("That display has no size".into());
        }
        // SAFETY: every GDI object created here is released before returning.
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap.into());
            let copied = BitBlt(memory, 0, 0, width, height, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
            let pixels = copied.map_err(|e| format!("Couldn't copy the screen: {e}")).and_then(|_| read_bitmap(memory, bitmap, width, height));
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            pixels.map(to_rgba)
        }
    }

    /// Renders one window, even if it's partly covered (not when minimized).
    pub fn capture_window(raw: isize) -> Result<(Vec<u8>, u32, u32, i32, i32), String> {
        let window = hwnd(raw);
        // SAFETY: GDI objects are released before returning; out pointers are valid.
        unsafe {
            if !IsWindow(Some(window)).as_bool() {
                return Err("That window was closed".into());
            }
            if IsIconic(window).as_bool() {
                return Err("That window is minimized. Restore it and try again.".into());
            }
            let mut outer = RECT::default();
            GetWindowRect(window, &mut outer).map_err(|e| e.to_string())?;
            // The visible frame, without the invisible resize borders.
            let mut frame = outer;
            let _ = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut frame as *mut RECT).cast(), size_of::<RECT>() as u32);
            let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
            if width <= 0 || height <= 0 {
                return Err("That window has no size".into());
            }
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap.into());
            // PW_RENDERFULLCONTENT: includes DirectComposition content such as browsers.
            let printed = PrintWindow(window, memory, PRINT_WINDOW_FLAGS(2)).as_bool();
            let pixels = if printed { read_bitmap(memory, bitmap, width, height) } else { Err("Windows couldn't render that window".into()) };
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            let pixels = to_rgba(pixels?);
            // Crop to the visible frame.
            let (cx, cy) = ((frame.left - outer.left).max(0), (frame.top - outer.top).max(0));
            let (cw, ch) = ((frame.right - frame.left).clamp(1, width - cx), (frame.bottom - frame.top).clamp(1, height - cy));
            let mut cropped = Vec::with_capacity((cw * ch * 4) as usize);
            for row in cy..cy + ch {
                let start = ((row * width + cx) * 4) as usize;
                cropped.extend_from_slice(&pixels[start..start + (cw * 4) as usize]);
            }
            Ok((cropped, cw as u32, ch as u32, outer.left + cx, outer.top + cy))
        }
    }
}

/// Remembers the last window of another app that had focus, so "this window"
/// means the one the user was in, even after clicking the dot. Event-driven
/// (no polling); must be called on a thread with a message loop (setup).
#[cfg(windows)]
pub fn watch_foreground() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT};

    unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
        if window.0.is_null() {
            return;
        }
        crate::assistant::on_foreground(window.0 as isize);
        let mut pid = 0u32;
        // SAFETY: queries the owner of a window handle Windows just reported.
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if pid != std::process::id() {
            PREVIOUS_WINDOW.store(window.0 as isize, Ordering::SeqCst);
        }
    }

    if let Some(window) = win::foreign_foreground() {
        PREVIOUS_WINDOW.store(window, Ordering::SeqCst);
    }
    // SAFETY: an out-of-context hook with a plain callback; it lives for the app's lifetime.
    unsafe {
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
    }
}

#[cfg(not(windows))]
pub fn watch_foreground() {}

fn previous_window() -> Option<isize> {
    let raw = PREVIOUS_WINDOW.load(Ordering::SeqCst);
    (raw != 0).then_some(raw)
}

#[derive(Clone, Copy)]
struct Display {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    primary: bool,
}

fn displays<R: Runtime>(app: &AppHandle<R>) -> Vec<Display> {
    let primary = app.primary_monitor().ok().flatten().map(|m| *m.position());
    app.available_monitors()
        .map(|monitors| {
            monitors
                .iter()
                .map(|m| Display {
                    x: m.position().x,
                    y: m.position().y,
                    width: m.size().width,
                    height: m.size().height,
                    primary: primary == Some(*m.position()),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The display showing the user's previous window, else the dot, else the primary display.
fn current_display<R: Runtime>(app: &AppHandle<R>, all: &[Display]) -> usize {
    let point = {
        #[cfg(windows)]
        {
            previous_window().and_then(win::window_center)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
    .or_else(|| {
        let dot = app.get_webview_window(crate::assistant::DOT_LABEL)?;
        let (pos, size) = (dot.outer_position().ok()?, dot.outer_size().ok()?);
        Some((pos.x + size.width as i32 / 2, pos.y + size.height as i32 / 2))
    });
    point
        .and_then(|(x, y)| all.iter().position(|d| x >= d.x && x < d.x + d.width as i32 && y >= d.y && y < d.y + d.height as i32))
        .or_else(|| all.iter().position(|d| d.primary))
        .unwrap_or(0)
}

pub fn targets<R: Runtime>(app: &AppHandle<R>) -> Targets {
    let all = displays(app);
    let current = current_display(app, &all);
    let screens = all
        .iter()
        .enumerate()
        .map(|(index, d)| ScreenInfo {
            index,
            label: if all.len() == 1 { "Your screen".into() } else { format!("Display {}{}", index + 1, if d.primary { " (main)" } else { "" }) },
            primary: d.primary,
            width: d.width,
            height: d.height,
            current: index == current,
        })
        .collect();
    #[cfg(windows)]
    let window = previous_window().and_then(win::window_title);
    #[cfg(not(windows))]
    let window = None;
    Targets { screens, window }
}

/// A display's rectangle in virtual-screen pixels, by its index (0 = first).
pub fn display_rect<R: Runtime>(app: &AppHandle<R>, index: usize) -> Option<(i32, i32, i32, i32)> {
    displays(app).get(index).map(|d| (d.x, d.y, d.width as i32, d.height as i32))
}

/// How many displays are connected.
pub fn display_count<R: Runtime>(app: &AppHandle<R>) -> usize {
    displays(app).len()
}

/// Every display's rectangle in virtual-screen pixels, the main display first, then the
/// others in their order: (x, y, width, height).
pub fn display_rects_main_first<R: Runtime>(app: &AppHandle<R>) -> Vec<(i32, i32, i32, i32)> {
    let mut all = displays(app);
    // Stable: the others keep their order.
    all.sort_by_key(|d| !d.primary);
    all.iter().map(|d| (d.x, d.y, d.width as i32, d.height as i32)).collect()
}

/// The box around every display, in virtual-screen pixels: (x, y, width, height).
fn bounds(all: &[Display]) -> Option<(i32, i32, i32, i32)> {
    let left = all.iter().map(|d| d.x).min()?;
    let top = all.iter().map(|d| d.y).min()?;
    let right = all.iter().map(|d| d.x + d.width as i32).max()?;
    let bottom = all.iter().map(|d| d.y + d.height as i32).max()?;
    Some((left, top, right - left, bottom - top))
}

/// "Display 1 (main) left, Display 2 right": where each display is in an "all displays" picture.
fn arrangement(all: &[Display]) -> String {
    let Some((left, top, width, height)) = bounds(all) else { return String::new() };
    all.iter()
        .enumerate()
        .map(|(i, d)| {
            let cx = (d.x - left) as f64 + d.width as f64 / 2.0;
            let cy = (d.y - top) as f64 + d.height as f64 / 2.0;
            let column = if cx < width as f64 / 3.0 { "left" } else if cx > width as f64 * 2.0 / 3.0 { "right" } else { "middle" };
            let row = if all.len() > 1 && height as f64 > d.height as f64 * 1.5 { if cy < height as f64 / 2.0 { " top" } else { " bottom" } } else { "" };
            format!("Display {}{} {column}{row}", i + 1, if d.primary { " (main)" } else { "" })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The screen the user is looking at.
pub fn current_target<R: Runtime>(app: &AppHandle<R>) -> Target {
    let all = displays(app);
    Target::Screen { index: current_display(app, &all) }
}

fn own_windows<R: Runtime>(app: &AppHandle<R>) -> Vec<isize> {
    [crate::assistant::DOT_LABEL, crate::assistant::PANEL_LABEL]
        .iter()
        .filter_map(|label| app.get_webview_window(label))
        .filter_map(|w| w.hwnd().ok())
        .map(|h| h.0 as isize)
        .collect()
}

/// Takes the screenshot. Blocking (a few hundred milliseconds); call off the UI thread.
#[cfg(windows)]
pub fn capture<R: Runtime>(app: &AppHandle<R>, target: &Target) -> CommandResult<Screenshot> {
    let (rgba, width, height, label, x, y) = match target {
        Target::Screen { index } => {
            let all = displays(app);
            let display = *all.get(*index).ok_or("That display isn't connected anymore")?;
            let own = own_windows(app);
            win::exclude_from_capture(&own, true);
            let pixels = win::capture_rect(display.x, display.y, display.width as i32, display.height as i32);
            win::exclude_from_capture(&own, false);
            let label = if all.len() == 1 { "Your screen".to_string() } else { format!("Display {}", index + 1) };
            (pixels?, display.width, display.height, label, display.x, display.y)
        }
        Target::All => {
            let all = displays(app);
            let (x, y, width, height) = bounds(&all).ok_or("No display is connected")?;
            let own = own_windows(app);
            win::exclude_from_capture(&own, true);
            let pixels = win::capture_rect(x, y, width, height);
            win::exclude_from_capture(&own, false);
            let label = if all.len() == 1 { "Your screen".to_string() } else { format!("All {} displays ({})", all.len(), arrangement(&all)) };
            (pixels?, width as u32, height as u32, label, x, y)
        }
        Target::Window => {
            let raw = previous_window().ok_or("NOVA doesn't know which window you were using. Click it and open NOVA AI again.")?;
            let title = win::window_title(raw).unwrap_or_else(|| "Window".into());
            let (pixels, width, height, x, y) = win::capture_window(raw)?;
            (pixels, width, height, title, x, y)
        }
    };
    finish(rgba, width, height, label, x, y, MAX_EDGE, true)
}

/// Scales, encodes and remembers where the picture is on screen.
#[cfg(windows)]
/// `remember`: the model sees this picture, so its x/y map back through it.
fn finish(rgba: Vec<u8>, width: u32, height: u32, label: String, x: i32, y: i32, max_edge: u32, remember_it: bool) -> CommandResult<Screenshot> {
    let (scaled, w, h) = downscale(&rgba, width, height, max_edge);
    let png = crate::shell::encode_png(w, h, &scaled)?;
    let geometry = Geometry { x, y, width, height, image_width: w, image_height: h };
    if remember_it {
        remember(geometry);
    }
    Ok(Screenshot { label, png_base64: base64::engine::general_purpose::STANDARD.encode(png), width: w, height: h, geometry })
}

/// A rectangle of the screen as the user sees it (1.13: a game's picture, which
/// `PrintWindow` can't render for OpenGL and DirectX windows). NOVA's own windows are left out.
#[cfg(windows)]
pub fn capture_area<R: Runtime>(app: &AppHandle<R>, x: i32, y: i32, width: i32, height: i32, label: &str, max_edge: u32) -> CommandResult<Screenshot> {
    let own = own_windows(app);
    win::exclude_from_capture(&own, true);
    let pixels = win::capture_rect(x, y, width, height);
    win::exclude_from_capture(&own, false);
    finish(pixels?, width.max(0) as u32, height.max(0) as u32, label.to_string(), x, y, max_edge, true)
}

#[cfg(not(windows))]
pub fn capture_area<R: Runtime>(_app: &AppHandle<R>, _x: i32, _y: i32, _width: i32, _height: i32, _label: &str, _max_edge: u32) -> CommandResult<Screenshot> {
    Err("Screenshots require Windows".into())
}

/// A display for the user's eyes (the phone), not the model's: the model's last picture
/// stays the one its x and y refer to. NOVA's own windows are left out.
#[cfg(windows)]
pub fn capture_for_person<R: Runtime>(app: &AppHandle<R>, x: i32, y: i32, width: i32, height: i32, max_edge: u32) -> CommandResult<Screenshot> {
    let own = own_windows(app);
    win::exclude_from_capture(&own, true);
    let pixels = win::capture_rect(x, y, width, height);
    win::exclude_from_capture(&own, false);
    finish(pixels?, width.max(0) as u32, height.max(0) as u32, String::new(), x, y, max_edge, false)
}

#[cfg(not(windows))]
pub fn capture_for_person<R: Runtime>(_app: &AppHandle<R>, _x: i32, _y: i32, _width: i32, _height: i32, _max_edge: u32) -> CommandResult<Screenshot> {
    Err("Screenshots require Windows".into())
}

/// Full-resolution pixels (RGBA) of a small screen area, for the zoomed check of a marker.
#[cfg(windows)]
pub fn grab(x: i32, y: i32, width: i32, height: i32) -> CommandResult<Vec<u8>> {
    win::capture_rect(x, y, width, height)
}

#[cfg(not(windows))]
pub fn grab(_x: i32, _y: i32, _width: i32, _height: i32) -> CommandResult<Vec<u8>> {
    Err("Screenshots require Windows".into())
}

#[cfg(not(windows))]
pub fn capture<R: Runtime>(_app: &AppHandle<R>, _target: &Target) -> CommandResult<Screenshot> {
    Err("Screenshots require Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscales_to_the_longest_edge_by_averaging() {
        // 4×2 image: left half black, right half white.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 255 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (out, w, h) = downscale(&rgba, 4, 2, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(&out[..4], &[0, 0, 0, 255]);
        assert_eq!(&out[4..8], &[255, 255, 255, 255]);
        let (same, w, h) = downscale(&rgba, 4, 2, 10);
        assert_eq!((w, h), (4, 2));
        assert_eq!(same, rgba);
    }

    #[test]
    fn keeps_aspect_ratio_of_wide_screens() {
        let rgba = vec![128u8; 3840 * 2160 * 4];
        let (out, w, h) = downscale(&rgba, 3840, 2160, MAX_EDGE);
        assert_eq!((w, h), (1568, 882));
        assert_eq!(out.len(), (w * h * 4) as usize);
        assert!(out.iter().all(|&v| v == 128));
    }

    #[test]
    fn all_displays_form_one_box_and_say_where_each_is() {
        let d = |x, y, primary| Display { x, y, width: 1920, height: 1080, primary };
        let three = [d(0, 0, true), d(1920, 0, false), d(-1920, 0, false)];
        assert_eq!(bounds(&three), Some((-1920, 0, 5760, 1080)));
        assert_eq!(arrangement(&three), "Display 1 (main) middle, Display 2 right, Display 3 left");
        let stacked = [d(0, 0, true), d(0, -1080, false)];
        assert_eq!(bounds(&stacked), Some((0, -1080, 1920, 2160)));
        assert!(arrangement(&stacked).contains("Display 2 middle top"));
        assert_eq!(bounds(&[]), None);
    }

    #[test]
    fn picture_points_map_back_to_the_screen() {
        // A 3840×2160 display left of the main one, shown to the model as 1568×882.
        let g = Geometry { x: -3840, y: 0, width: 3840, height: 2160, image_width: 1568, image_height: 882 };
        assert_eq!(g.to_screen(0.0, 0.0), Some((-3840, 0)));
        assert_eq!(g.to_screen(784.0, 441.0), Some((-1920, 1080)));
        assert_eq!(g.to_screen(1568.0, 882.0), Some((-1, 2159)));
        assert_eq!(g.to_screen(1569.0, 10.0), None);
        assert_eq!(g.to_screen(-1.0, 10.0), None);
        assert_eq!(g.to_screen(f64::NAN, 10.0), None);
        assert!((g.scale() - 3840.0 / 1568.0).abs() < 1e-9);
    }

    #[test]
    fn targets_serialize_with_a_kind_tag() {
        assert_eq!(serde_json::to_value(Target::All).unwrap(), serde_json::json!({ "kind": "all" }));
        assert_eq!(serde_json::to_value(Target::Screen { index: 1 }).unwrap(), serde_json::json!({ "kind": "screen", "index": 1 }));
        assert_eq!(serde_json::from_value::<Target>(serde_json::json!({ "kind": "window" })).unwrap(), Target::Window);
    }
}
