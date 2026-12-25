//! Pictures of one app's windows, through ScreenCaptureKit. Only its own
//! windows are drawn, so nothing in front of them or beside them gets in,
//! password managers included.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode,
    CGDisplayMode, CGGetActiveDisplayList, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use spacelaunch_client_core::backend::{Capture, Frame};
use spacelaunch_client_core::privacy::{CapturePlan, TargetBinding, WindowInfo};
use spacelaunch_client_core::protocol::DisplayInfo;

use super::sys;

/// The longest side of a picture, in pixels.
const MAX_EDGE: f64 = 1920.0;
const QUALITY: u8 = 80;
const PATIENCE: Duration = Duration::from_secs(5);

pub struct MacCapture {
    pub target: TargetBinding,
    /// Pixels of the last picture per point, for scrolls that are given in pixels.
    pub scale: Rc<Cell<f64>>,
}

/// Carries an object from the thread that answers to the one that waits.
struct Sent<T>(T);
// SAFETY: these objects do not change any more, and only one side has them at a time.
unsafe impl<T> Send for Sent<T> {}

fn why(e: *mut NSError) -> String {
    // SAFETY: null or a live error, for as long as the block runs.
    unsafe { e.as_ref() }.map_or("no answer".into(), |e| e.localizedDescription().to_string())
}

fn shareable() -> Result<Retained<SCShareableContent>, String> {
    let (tx, rx) = channel();
    let done = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        // SAFETY: null or a live object; retained before the block returns.
        let _ = tx.send(unsafe { Retained::retain(c) }.map(Sent).ok_or_else(|| why(e)));
    });
    // SAFETY: the block is copied by the call, and owns all it uses.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &done,
        )
    };
    let got = rx.recv_timeout(PATIENCE).map_err(|_| "the screen did not answer")?;
    got.map(|c| c.0)
        .map_err(|e| format!("macOS does not let the screen be seen: {e}"))
}

fn screenshot(filter: &SCContentFilter, config: &SCStreamConfiguration) -> Result<CFRetained<CGImage>, String> {
    let (tx, rx) = channel();
    let done = RcBlock::new(move |i: *mut CGImage, e: *mut NSError| {
        let i = std::ptr::NonNull::new(i);
        // SAFETY: a live image; retained before the block returns.
        let _ = tx.send(i.map(|i| Sent(unsafe { CFRetained::retain(i) })).ok_or_else(|| why(e)));
    });
    // SAFETY: as in `shareable`.
    unsafe { SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(filter, config, Some(&done)) };
    let got = rx.recv_timeout(PATIENCE).map_err(|_| "the picture did not come")?;
    got.map(|i| i.0).map_err(|e| format!("no picture: {e}"))
}

/// The pixels, four bytes each: red, green, blue and one unused. What no
/// window covers is black.
fn pixels(image: &CGImage) -> Result<(Vec<u8>, u32, u32), String> {
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let mut data = vec![0u8; width * height * 4];
    let space = CGColorSpace::new_device_rgb().ok_or("no colours")?;
    let how = CGImageAlphaInfo::NoneSkipLast.0;
    // SAFETY: the buffer has the size these numbers say, and outlives the context.
    let to = unsafe { CGBitmapContextCreate(data.as_mut_ptr().cast(), width, height, 8, width * 4, Some(&space), how) };
    let to = to.ok_or("no room for the picture")?;
    let all = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&to), all, Some(image));
    drop(to);
    Ok((data, width as u32, height as u32))
}

pub fn jpeg(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, QUALITY)
        .encode(data, width as u16, height as u16, jpeg_encoder::ColorType::Rgba)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The size of the picture of an area on a screen with `density` pixels a point.
fn size(region: [f64; 4], density: f64) -> (usize, usize, f64) {
    let scale = density.min(MAX_EDGE / region[2].max(region[3]).max(1.0));
    let side = |v: f64| (v * scale).round().max(1.0) as usize;
    (side(region[2]), side(region[3]), scale)
}

fn bounds(display: u32) -> [f64; 4] {
    let r = CGDisplayBounds(display);
    [r.origin.x, r.origin.y, r.size.width, r.size.height]
}

pub fn displays() -> Vec<DisplayInfo> {
    let (mut ids, mut n) = ([0 as CGDirectDisplayID; 16], 0);
    // SAFETY: room for as many as the first number says.
    unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) };
    let info = |id: &u32| {
        let [x, y, w, h] = bounds(*id);
        let mode = CGDisplayCopyDisplayMode(*id);
        let wide = CGDisplayMode::pixel_width(mode.as_deref()) as f64;
        DisplayInfo {
            id: *id,
            width_pt: w,
            height_pt: h,
            scale: if wide > 0.0 && w > 0.0 { wide / w } else { 1.0 },
            origin: [x, y],
        }
    };
    ids.iter().take(n as usize).map(info).collect()
}

impl Capture for MacCapture {
    fn displays(&self) -> Vec<DisplayInfo> {
        displays()
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        displays().iter().any(|d| d.id == display).then(|| bounds(display))
    }

    fn windows(&self) -> Vec<WindowInfo> {
        let info = |w: sys::Window| {
            Some(WindowInfo {
                owner: if w.pid == self.target.pid {
                    self.target
                } else {
                    sys::binding(w.pid)?
                },
                rect: w.rect,
                on_screen: w.on_screen,
            })
        };
        sys::on_screen().into_iter().filter_map(info).collect()
    }

    /// A program that an AI started has no run loop, which would free what macOS lends.
    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        objc2::rc::autoreleasepool(|_| self.picture(display, plan))
    }
}

impl MacCapture {
    fn picture(&self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        let content = shareable()?;
        let ours: Vec<u32> = sys::on_screen()
            .into_iter()
            .filter(|w| w.pid == self.target.pid)
            .map(|w| w.id)
            .collect();
        // SAFETY: plain questions to objects that are ours.
        let (screens, windows) = unsafe { (content.displays(), content.windows()) };
        let screen: Retained<SCDisplay> = screens
            .iter()
            .find(|d| unsafe { d.displayID() } == display)
            .ok_or("that screen is gone")?;
        let windows: Vec<Retained<SCWindow>> = windows
            .iter()
            .filter(|w| ours.contains(&unsafe { w.windowID() }))
            .collect();
        if windows.is_empty() {
            return Err("the app has no window that can be seen".into());
        }
        let windows = NSArray::from_retained_slice(&windows);
        let density = displays().iter().find(|d| d.id == display).map_or(1.0, |d| d.scale);
        let (width, height, scale) = size(plan.region, density);
        let [x, y, w, h] = plan.region;
        let from = bounds(display);
        // SAFETY: plain settings on new objects.
        let image = unsafe {
            let filter = SCContentFilter::initWithDisplay_includingWindows(SCContentFilter::alloc(), &screen, &windows);
            let config = SCStreamConfiguration::new();
            config.setSourceRect(CGRect::new(CGPoint::new(x - from[0], y - from[1]), CGSize::new(w, h)));
            config.setWidth(width);
            config.setHeight(height);
            config.setShowsCursor(false);
            config.setIgnoreShadowsDisplay(true);
            screenshot(&filter, &config)?
        };
        let (data, width, height) = pixels(&image)?;
        self.scale.set(scale);
        Ok(Frame {
            jpeg: jpeg(&data, width, height)?,
            width,
            height,
            owner: Some(self.target),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_sharp_but_never_huge() {
        assert_eq!(size([0.0, 0.0, 800.0, 600.0], 2.0), (1600, 1200, 2.0));
        assert_eq!(size([0.0, 0.0, 800.0, 600.0], 1.0), (800, 600, 1.0));
        let (w, h, scale) = size([0.0, 0.0, 1470.0, 900.0], 2.0);
        assert_eq!((w, h), (1920, 1176));
        assert!(scale < 1.31);
    }
}
