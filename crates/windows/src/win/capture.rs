//! Windows.Graphics.Capture. Full screen (the default): one capture item for
//! the chosen monitor. Private mode (opt-in): one item per top-level window of
//! the bound app instance, composited on black; no window means no frame,
//! and a failed window capture means no frame (never a fallback to the
//! monitor). An open menu or dialog has no capture item on some Windows
//! versions and draws itself instead (paint.rs). D3D11 staging readback,
//! then JPEG through WIC.
//!
//! Capture sessions stay open between frames, so Windows keeps its yellow
//! capture border around what is being shared for the whole run: the
//! system's own live indicator, next to the client's disclosure line.
//!
//! Windows sometimes never answers a call to its capture service. So one
//! thread makes all of them, and nobody waits for it without a limit.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spacelaunch_client_core::backend::{Capture, Frame};
use spacelaunch_client_core::privacy::{CapturePlan, TargetBinding, WindowInfo, black_out};
use spacelaunch_client_core::protocol::DisplayInfo;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, LPARAM, RECT, S_OK};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, Interface};

use super::jpeg::Jpeg;
use super::paint;
use super::probe;
use crate::frame::{self, Bgra, Layer};
use crate::winlist;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(2);
/// How many frames Windows keeps for us. When all are taken it drops the newer ones.
const FRAMES: i32 = 2;
/// The newest one comes within this time once there is room again.
const FRESH: Duration = Duration::from_millis(100);
/// The first one after a new size comes within this time. While the user drags an
/// edge, each has another size.
const RESIZED: Duration = Duration::from_millis(500);
/// More than a first picture may take.
const PATIENCE: Duration = Duration::from_secs(4);
/// After no answer, windows draw themselves for this long.
const REST: Duration = Duration::from_secs(60);
const SILENT: &str = "capture: the screen capture of Windows does not answer";

fn err(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("capture: {what}: {e}")
}

#[derive(Clone)]
struct D3d {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
}

impl D3d {
    fn new() -> Result<D3d, String> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: out pointers are valid for the call.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(err("D3D11 device"))?;
        let device = device.ok_or("capture: no D3D11 device")?;
        let context = context.ok_or("capture: no D3D11 context")?;
        // The frame pools are free-threaded: Windows uses this device from its
        // capture thread while ours copies and maps on the immediate context.
        // The immediate context is not thread-safe on its own.
        let guard: ID3D11Multithread = context.cast().map_err(err("D3D11 multithread"))?;
        // SAFETY: a valid context; the call only sets a flag.
        let _ = unsafe { guard.SetMultithreadProtected(true) };
        let dxgi: IDXGIDevice = device.cast().map_err(err("DXGI device"))?;
        // SAFETY: a valid DXGI device.
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|i| i.cast())
            .map_err(err("WinRT device"))?;
        Ok(D3d { device, context, winrt })
    }

    fn read(&self, texture: &ID3D11Texture2D, size: SizeInt32) -> Result<Bgra, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: valid out pointer; the staging texture is created, copied,
        // mapped and unmapped on this thread, and read only while mapped.
        unsafe {
            texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .map_err(err("staging texture"))?;
            let staging = staging.ok_or("capture: no staging texture")?;
            self.context.CopyResource(&staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(err("map"))?;
            let w = (size.Width.max(1) as u32).min(desc.Width);
            let h = (size.Height.max(1) as u32).min(desc.Height);
            let pitch = mapped.RowPitch as usize;
            let row = w as usize * 4;
            // D3D11 guarantees `pitch` bytes per row except the last, which
            // may end right after its pixels: never claim more than that.
            let img = if mapped.pData.is_null() || h == 0 || row == 0 || pitch < row {
                Err("capture: short texture readback".into())
            } else {
                let len = pitch * (h as usize - 1) + row;
                let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, len);
                Bgra::from_rows(w, h, pitch, bytes)
            };
            self.context.Unmap(&staging, 0);
            img
        }
    }
}

fn drain_frames<T>(
    mut next: impl FnMut() -> windows::core::Result<T>,
    mut close: impl FnMut(T),
) -> windows::core::Result<Option<T>> {
    let mut newest = None;
    loop {
        match next() {
            Ok(frame) => {
                if let Some(old) = newest.replace(frame) {
                    close(old);
                }
            }
            // A successful TryGetNextFrame with a null interface means the pool
            // is empty. windows-rs represents that as Error::empty() (S_OK).
            Err(e) if e.code() == S_OK => return Ok(newest),
            Err(e) => {
                if let Some(frame) = newest {
                    close(frame);
                }
                return Err(e);
            }
        }
    }
}

/// One open capture: an item (monitor or window), its frame pool and session,
/// and the last frame (Windows only sends a frame when something changed).
struct Stream {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    last: Option<Bgra>,
}

impl Stream {
    fn open(d3d: &D3d, item: GraphicsCaptureItem) -> Result<Stream, String> {
        let size = item.Size().map_err(err("item size"))?;
        Stream::sized(d3d, item, size)
    }

    fn sized(d3d: &D3d, item: GraphicsCaptureItem, size: SizeInt32) -> Result<Stream, String> {
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&d3d.winrt, FORMAT, FRAMES, size)
            .map_err(err("frame pool"))?;
        let session = pool.CreateCaptureSession(&item).map_err(err("session"))?;
        session.StartCapture().map_err(err("start"))?;
        Ok(Stream {
            item,
            pool,
            session,
            size,
            last: None,
        })
    }

    /// The newest frame: drain what Windows queued, keep the last, read it
    /// back. Waits for the first frame; later, an unchanged screen reuses the
    /// previous one. When there was no room left, or the size changed, it waits
    /// for the next one.
    fn latest(&mut self, d3d: &D3d) -> Result<&Bgra, String> {
        let start = Instant::now();
        let (mut is_first, mut is_old) = (true, false);
        let mut patience = FRESH;
        loop {
            let mut many = 0;
            let newest = drain_frames(
                || self.pool.TryGetNextFrame().inspect(|_| many += 1),
                |frame| {
                    let _ = frame.Close();
                },
            )
            .inspect_err(|_| self.last = None)
            .map_err(err("next frame"))?;
            // Whatever comes after the first time had room.
            let was_full = std::mem::take(&mut is_first) && many >= FRAMES;
            is_old |= was_full;
            if let Some(f) = newest {
                // A failed read consumes the update. An empty poll afterwards
                // must not present the previous pixels as current.
                let previous = self.last.take();
                let content = f.ContentSize().map_err(err("content size"))?;
                if !frame::has_pixels(content.Width, content.Height) {
                    // A minimized or mid-resize window sends an empty frame:
                    // skip it (Recreate would fail with E_INVALIDARG) and keep
                    // the last frame, as for an unchanged screen.
                    let _ = f.Close();
                    self.last = previous;
                } else {
                    let surface = f.Surface().map_err(err("surface"))?;
                    let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(err("surface access"))?;
                    // SAFETY: the surface wraps a D3D11 texture on our device.
                    let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(err("texture"))?;
                    let img = d3d.read(&texture, content);
                    let _ = f.Close();
                    is_old = was_full;
                    if content.Width != self.size.Width || content.Height != self.size.Height {
                        // This one is cut to the old size. With only new buffers, the next
                        // would come when the app draws again; a new capture has one at once.
                        *self = Stream::sized(d3d, self.item.clone(), content)?;
                        (is_old, patience) = (true, RESIZED);
                    }
                    self.last = Some(img?);
                }
            }
            let is_done = match self.last {
                Some(_) => !is_old || start.elapsed() >= patience,
                None => start.elapsed() >= FIRST_FRAME_WAIT,
            };
            if is_done {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.last
            .as_ref()
            .ok_or_else(|| "capture: Windows.Graphics.Capture sent no frame".into())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// What the capture thread keeps.
#[derive(Default)]
struct Kept {
    /// By their owner and what they show: monitors as -(display id), windows by HWND.
    streams: HashMap<(u64, isize), Stream>,
    /// Making a new one for every session left a system handle open each time,
    /// so one is kept until Windows says it is lost.
    d3d: Option<D3d>,
}

impl Kept {
    fn d3d(&mut self) -> Result<D3d, String> {
        // SAFETY: a plain status read on a live device.
        let lives = |d: &&D3d| unsafe { d.device.GetDeviceRemovedReason() }.is_ok();
        if let Some(d) = self.d3d.as_ref().filter(lives) {
            return Ok(d.clone());
        }
        // Pictures of one device cannot be read with another.
        self.streams.clear();
        Ok(self.d3d.insert(D3d::new()?).clone())
    }

    /// After an error the next look starts with a new one.
    fn latest(&mut self, key: (u64, isize), d3d: &D3d) -> Result<Bgra, String> {
        let stream = self.streams.get_mut(&key).ok_or("capture: no stream")?;
        let image = stream.latest(d3d).cloned();
        if image.is_err() {
            self.streams.remove(&key);
        }
        image
    }
}

type Job = Box<dyn FnOnce(&mut Kept) + Send>;

struct Worker {
    id: u64,
    jobs: Sender<Job>,
    /// Nobody waits for it any more.
    left: Arc<AtomicBool>,
}

impl Worker {
    fn start() -> Worker {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let (jobs, todo) = channel::<Job>();
        let left = Arc::new(AtomicBool::new(false));
        let is_left = left.clone();
        std::thread::spawn(move || {
            // SAFETY: a plain call on a new thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut kept = Kept::default();
            for job in todo {
                if is_left.load(Ordering::Relaxed) {
                    break;
                }
                job(&mut kept);
            }
        });
        Worker {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            jobs,
            left,
        }
    }
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static RESTS_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Let the capture thread do this, without waiting for it. Says which one has it.
fn post(mut job: Job) -> Option<u64> {
    let mut worker = WORKER.lock().ok()?;
    // The second time when the thread has ended.
    for _ in 0..2 {
        let to = worker.get_or_insert_with(Worker::start);
        match to.jobs.send(job) {
            Ok(()) => return Some(to.id),
            Err(back) => job = back.0,
        }
        *worker = None;
    }
    None
}

/// What the capture thread says to this. When it stays silent, the next one to
/// ask gets a new thread. The old one ends if it ever wakes up; until then
/// Windows can go on showing its border around what it captured.
fn ask<T: Send + 'static>(
    patience: Duration,
    job: impl FnOnce(&mut Kept) -> T + Send + 'static,
) -> Result<T, RecvTimeoutError> {
    let (to, answer) = channel();
    let asked = post(Box::new(move |k| drop(to.send(job(k)))));
    let answer = answer.recv_timeout(patience);
    // Only the one that was asked: another caller may have started a new one.
    if let (Err(RecvTimeoutError::Timeout), Ok(mut worker)) = (&answer, WORKER.lock())
        && let Some(w) = worker.take_if(|w| Some(w.id) == asked)
    {
        w.left.store(true, Ordering::Relaxed);
    }
    answer
}

fn silence(e: RecvTimeoutError) -> String {
    match e {
        RecvTimeoutError::Timeout => SILENT.into(),
        RecvTimeoutError::Disconnected => "capture: the capture thread failed; look again".into(),
    }
}

/// Have a window draw itself. An app can get stuck while it does.
fn draw_itself(hwnd: isize, rect: [f64; 4]) -> Result<Option<Bgra>, String> {
    let (to, image) = channel();
    std::thread::spawn(move || drop(to.send(paint::window(probe::hwnd(hwnd), rect))));
    let image = image.recv_timeout(PATIENCE);
    image.unwrap_or_else(|_| Err("the app does not draw its window".into()))
}

enum Picture {
    Taken(Bgra),
    /// Some Windows versions refuse a menu, a drop-down list and a dialog, not
    /// an app's main window.
    Refused(String),
}

fn window_stream(kept: &mut Kept, owner: u64, hwnd: isize) -> Result<Picture, String> {
    let d3d = kept.d3d()?;
    let key = (owner, hwnd);
    if let Entry::Vacant(free) = kept.streams.entry(key) {
        // SAFETY: a top-level window handle of the bound target, checked by the caller.
        let item: windows::core::Result<GraphicsCaptureItem> = unsafe { interop()?.CreateForWindow(probe::hwnd(hwnd)) };
        let item = match item {
            Err(e) if e.code() == windows::Win32::Foundation::E_INVALIDARG => {
                return Ok(Picture::Refused(err("window item")(e)));
            }
            item => item.map_err(err("window item"))?,
        };
        free.insert(Stream::open(&d3d, item)?);
    }
    kept.latest(key, &d3d).map(Picture::Taken)
}

fn monitor_stream(kept: &mut Kept, owner: u64, key: isize, monitor: isize) -> Result<Bgra, String> {
    let d3d = kept.d3d()?;
    let key = (owner, key);
    if let Entry::Vacant(free) = kept.streams.entry(key) {
        // SAFETY: a monitor handle from EnumDisplayMonitors.
        let item: GraphicsCaptureItem =
            unsafe { interop()?.CreateForMonitor(HMONITOR(monitor as *mut _)) }.map_err(err("monitor item"))?;
        free.insert(Stream::open(&d3d, item)?);
    }
    kept.latest(key, &d3d)
}

fn interop() -> Result<IGraphicsCaptureItemInterop, String> {
    windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(err("interop"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Monitor {
    handle: HMONITOR,
    /// `[left, top, right, bottom]`, physical pixels.
    rect: [i32; 4],
}

unsafe extern "system" fn collect_monitor(m: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is the &mut Vec<(HMONITOR, bool, RECT)> passed below.
    let out = unsafe { &mut *(lparam.0 as *mut Vec<(HMONITOR, bool, RECT)>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: valid monitor handle from the enumeration and a sized struct.
    if unsafe { GetMonitorInfoW(m, &mut info) }.as_bool() {
        out.push((m, info.dwFlags & MONITORINFOF_PRIMARY != 0, info.rcMonitor));
    }
    BOOL(1)
}

/// Monitors, the primary first: display 1 is the primary monitor.
fn monitors() -> Vec<Monitor> {
    let mut found: Vec<(HMONITOR, bool, RECT)> = Vec::new();
    // SAFETY: the callback only pushes into `found`, which outlives the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect_monitor), LPARAM(&mut found as *mut _ as isize)) };
    found.sort_by_key(|(_, primary, r)| (!primary, r.left, r.top));
    found
        .into_iter()
        .map(|(handle, _, r)| Monitor {
            handle,
            rect: [r.left, r.top, r.right, r.bottom],
        })
        .collect()
}

pub struct WinCapture {
    /// Whose streams are whose on the capture thread.
    id: u64,
    jpeg: Jpeg,
    monitors: Vec<Monitor>,
    /// Private mode: the bound app instance. None: full screen only.
    target: Option<TargetBinding>,
}

impl WinCapture {
    pub fn new(target: Option<TargetBinding>) -> Result<WinCapture, String> {
        let mut session = 0u32;
        // SAFETY: a plain out-parameter call on this process's own id.
        let session = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }
            .ok()
            .map(|_| session);
        // Windows leaves a handle open on every one of these calls, so a yes is kept.
        static SUPPORTED: AtomicBool = AtomicBool::new(false);
        let supported = if SUPPORTED.load(Ordering::Relaxed) {
            Ok(true)
        } else {
            ask(PATIENCE, |_| {
                GraphicsCaptureSession::IsSupported().map_err(|e| format!("{} ({:#010x})", e.message(), e.code().0))
            })
            .map_err(silence)?
        };
        SUPPORTED.store(supported == Ok(true), Ordering::Relaxed);
        if let Some(why) = frame::capture_unavailable(session, supported) {
            return Err(why);
        }
        let monitors = monitors();
        if monitors.is_empty() {
            return Err("capture: no monitor".into());
        }
        ask(PATIENCE, |k| k.d3d().map(|_| ())).map_err(silence)??;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Ok(WinCapture {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            jpeg: Jpeg::new()?,
            monitors,
            target,
        })
    }

    /// Close the streams of this capture that are not to be kept.
    fn close(&self, keep: impl Fn(isize) -> bool + Send + 'static) {
        let id = self.id;
        post(Box::new(move |k| {
            k.streams.retain(|(owner, key), _| *owner != id || keep(*key))
        }));
    }

    /// Re-enumerate monitors and drop streams whose layout moved (#748).
    /// The session calls this at the top of every capture cycle, so
    /// bounds, the display list and the frame crop can never disagree
    /// with live window/input coordinates. Cheap (EnumDisplayMonitors
    /// only); a failed enumeration keeps the last known layout.
    fn refresh_layout(&mut self) {
        let fresh = monitors();
        if fresh.is_empty() {
            return;
        }
        let old_pairs: Vec<(isize, [i32; 4])> = self.monitors.iter().map(|m| (m.handle.0 as isize, m.rect)).collect();
        let new_pairs: Vec<(isize, [i32; 4])> = fresh.iter().map(|m| (m.handle.0 as isize, m.rect)).collect();
        let stale: Vec<isize> = winlist::stale_monitor_keys(&old_pairs, &new_pairs);
        if !stale.is_empty() {
            self.close(move |key| !stale.contains(&key));
        }
        self.monitors = fresh;
    }

    fn monitor_image(&mut self, display: u32) -> Result<(Bgra, [i32; 4]), String> {
        self.refresh_layout();
        let m = *self
            .monitors
            .get(display.wrapping_sub(1) as usize)
            .ok_or("capture: unknown display")?;
        let (id, key, handle) = (self.id, -(display as isize), m.handle.0 as isize);
        let img = ask(PATIENCE, move |k| monitor_stream(k, id, key, handle)).map_err(silence)??;
        Ok((img, m.rect))
    }

    /// SpaceLaunch: a whole screen as a JPEG, no side longer than `edge`. What `hidden` gives
    /// after the picture was taken is black in it; when it fails, there is no picture.
    pub fn screen(
        &mut self,
        display: u32,
        edge: u32,
        hidden: impl FnOnce() -> Result<Vec<[f64; 4]>, String>,
    ) -> Result<Vec<u8>, String> {
        let (mut img, [left, top, right, bottom]) = self.monitor_image(display)?;
        let region = [left, top, right - left, bottom - top].map(f64::from);
        black_out(&mut img.data, img.width, img.height, 4, region, &hidden()?);
        self.jpeg.encode(&frame::fit(img, edge))
    }

    /// None: the window closed since it was listed, or it shows nothing.
    fn window_image(&self, hwnd: isize, rect: [f64; 4]) -> Result<Option<Bgra>, String> {
        let rests = || RESTS_UNTIL.lock().is_ok_and(|t| t.is_some_and(|t| Instant::now() < t));
        if !rests() {
            let id = self.id;
            match ask(PATIENCE, move |k| window_stream(k, id, hwnd)) {
                Ok(Ok(Picture::Taken(image))) => return Ok(Some(image)),
                Ok(Ok(Picture::Refused(e))) => return draw_itself(hwnd, rect).map_err(|why| format!("{e}; {why}")),
                Ok(Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {}
                Err(e) => return Err(silence(e)),
            }
            if let Ok(mut until) = RESTS_UNTIL.lock() {
                *until = Some(Instant::now() + REST);
            }
        }
        // Still this window only, never the screen.
        draw_itself(hwnd, rect).map_err(|why| format!("{SILENT}; {why}"))
    }

    fn encode(&self, img: Bgra, owner: Option<TargetBinding>) -> Result<Frame, String> {
        let img = frame::fit(img, frame::MAX_EDGE);
        Ok(Frame {
            jpeg: self.jpeg.encode(&img)?,
            width: img.width,
            height: img.height,
            owner,
        })
    }
}

impl Drop for WinCapture {
    fn drop(&mut self) {
        self.close(|_| false);
    }
}

fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let x1 = a[0].max(b[0]);
    let y1 = a[1].max(b[1]);
    let x2 = (a[0] + a[2]).min(b[0] + b[2]);
    let y2 = (a[1] + a[3]).min(b[1] + b[3]);
    (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
}

impl Capture for WinCapture {
    fn refresh(&mut self) {
        self.refresh_layout();
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        // Per-monitor DPI aware: points are physical pixels on Windows.
        self.monitors
            .iter()
            .enumerate()
            .map(|(i, m)| DisplayInfo {
                id: i as u32 + 1,
                width_pt: (m.rect[2] - m.rect[0]) as f64,
                height_pt: (m.rect[3] - m.rect[1]) as f64,
                scale: 1.0,
                origin: [m.rect[0] as f64, m.rect[1] as f64],
            })
            .collect()
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        // Layout is refreshed by the session (refresh()) before this read
        // each capture cycle; never the startup layout (#748).
        let m = self.monitors.get(display.checked_sub(1)? as usize)?;
        Some([
            m.rect[0] as f64,
            m.rect[1] as f64,
            (m.rect[2] - m.rect[0]) as f64,
            (m.rect[3] - m.rect[1]) as f64,
        ])
    }

    fn windows(&self) -> Vec<WindowInfo> {
        probe::windows().into_iter().map(|(_, w)| w).collect()
    }

    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        let Some(keep) = &plan.keep else {
            // Full screen: the monitor, cropped to the plan's region.
            let (img, rect) = self.monitor_image(display)?;
            let mut img = frame::crop(&img, [rect[0] as f64, rect[1] as f64], plan.region)?;
            let hide = plan.hidden_after_grab(probe::password_manager_windows);
            black_out(&mut img.data, img.width, img.height, 4, plan.region, &hide);
            return self.encode(img, None);
        };
        // Private mode: only the bound instance's own windows, each from its
        // own capture item. Anything missing fails closed.
        let target = self.target.ok_or("capture: Private mode without a bound target")?;
        let windows = probe::windows();
        let order = winlist::paint_order(&windows, target);
        let mut wanted: Vec<(isize, [f64; 4], [f64; 4])> = Vec::new();
        for (hwnd, rect) in order {
            // The app the window belongs to (a Store app frame: the app, not the frame host).
            let (pid, _) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid || probe::start_time(pid) != Some(target.start_time) {
                return Err("capture: a window changed owner".into());
            }
            for k in keep {
                if let Some(part) = intersect(rect, *k) {
                    wanted.push((hwnd, rect, part));
                }
            }
        }
        if wanted.is_empty() {
            return Err("capture: no window of the target app on screen".into());
        }
        // Close streams of windows that are gone; the monitor streams stay.
        let live: Vec<isize> = wanted.iter().map(|(h, _, _)| *h).collect();
        self.close(move |k| k < 0 || live.contains(&k));
        let mut images: Vec<(Bgra, [f64; 4], [f64; 4])> = Vec::new();
        for (hwnd, rect, part) in wanted {
            let Some(img) = self.window_image(hwnd, rect)? else {
                continue;
            };
            // Checked again after the read: a Store frame can be handed to
            // another app between the check above and the capture. Its pixels
            // are dropped, never composited.
            let (pid, _) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid || probe::start_time(pid) != Some(target.start_time) {
                self.close(move |k| k != hwnd);
                continue;
            }
            images.push((img, rect, part));
        }
        if images.is_empty() {
            return Err("capture: no window of the target app on screen".into());
        }
        let layers: Vec<Layer> = images
            .iter()
            .map(|(image, rect, part)| Layer {
                image,
                origin: [rect[0], rect[1]],
                keep: *part,
            })
            .collect();
        let mut img = frame::composite(plan.region, &layers);
        let hide = plan.hidden_after_grab(probe::password_manager_windows);
        black_out(&mut img.data, img.width, img.height, 4, plan.region, &hide);
        self.encode(img, Some(target))
    }

    fn password_manager_windows(&self) -> Vec<[f64; 4]> {
        probe::password_manager_windows()
    }
}

#[cfg(test)]
mod tests {
    use super::{ask, drain_frames, post};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::RO_E_CLOSED;
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    use windows::core::Error;

    #[test]
    fn nobody_waits_for_a_capture_that_never_answers() {
        let short = Duration::from_millis(200);
        let start = Instant::now();
        let silent = ask(short, |_| std::thread::sleep(Duration::from_secs(20)));
        assert!(silent.is_err() && start.elapsed() < Duration::from_secs(5));
        assert_eq!(ask(Duration::from_secs(5), |k| k.streams.len()), Ok(0), "a new thread");

        // One that waited longer for a silent thread leaves the new one alone.
        let stuck = || {
            ask(Duration::from_millis(900), |_| {
                std::thread::sleep(Duration::from_secs(20))
            })
        };
        let late = std::thread::spawn(stuck);
        std::thread::sleep(short);
        assert!(ask(short, |_| ()).is_err());
        let new = post(Box::new(|_| ()));
        assert!(late.join().unwrap().is_err());
        assert_eq!(post(Box::new(|_| ())), new);
    }

    /// Needs a desktop with a window: `cargo test -p spacelaunch-windows draws_itself -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_window_draws_itself_while_windows_is_silent() {
        // SAFETY: a plain call; the program does the same when it starts.
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let capture = super::WinCapture::new(None).unwrap();
        let mut size = None;
        let is_big = |w: &[f64; 4]| w[2] > 300.0 && w[3] > 300.0;
        let all = super::probe::windows();
        let (hwnd, rect) = all
            .iter()
            .filter(|(_, w)| w.on_screen)
            .map(|(h, w)| (*h, w.rect))
            .find(|(_, r)| is_big(r))
            .unwrap();
        for silent in [false, true, true] {
            if silent {
                super::post(Box::new(|_| std::thread::sleep(Duration::from_secs(20))));
            }
            let start = Instant::now();
            let image = capture.window_image(hwnd, rect).unwrap().unwrap();
            println!(
                "silent {silent}: {}x{} in {:?}",
                image.width,
                image.height,
                start.elapsed()
            );
            assert!(start.elapsed() < Duration::from_secs(6) && !image.is_black());
            assert_eq!(
                *size.get_or_insert((image.width, image.height)),
                (image.width, image.height)
            );
        }
    }

    #[test]
    fn empty_pool_keeps_only_the_newest_queued_frame() {
        let mut frames = [1, 2].into_iter();
        let mut closed = Vec::new();
        let mut next = || frames.next().ok_or_else(Error::empty);
        assert_eq!(drain_frames(&mut next, |f| closed.push(f)).unwrap(), Some(2));
        assert_eq!(drain_frames(next, |f| closed.push(f)).unwrap(), None);
        assert_eq!(closed, [1]);
    }

    #[test]
    fn closed_pool_is_an_error_even_without_a_queued_frame() {
        let result = drain_frames::<u8>(|| Err(Error::from_hresult(RO_E_CLOSED)), |_| unreachable!());
        assert_eq!(result.unwrap_err().code(), RO_E_CLOSED);
    }

    #[test]
    fn device_loss_discards_queued_frames() {
        let mut frames = [Ok(1), Ok(2), Err(Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED))].into_iter();
        let mut closed = Vec::new();
        let result = drain_frames(|| frames.next().unwrap(), |f| closed.push(f));
        assert_eq!(result.unwrap_err().code(), DXGI_ERROR_DEVICE_REMOVED);
        assert_eq!(closed, [1, 2]);
    }
}
