//! The window's place between starts (issue #35): where it was, how big, and whether it was
//! maximized. It is saved with the other settings (`window=` in state.txt) and given to the next
//! window, unless that place is on no screen any more.

/// The window's place, in the physical pixels of the screen it was on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowPlace {
    /// The outer top-left corner (`None` where the system does not tell it, as on Wayland).
    pub pos: Option<(i32, i32)>,
    /// The inner size, without the frame.
    pub size: (u32, u32),
    /// The screen's pixels per point then.
    pub scale: f32,
    pub maximized: bool,
}

/// Sizes outside this range are not a window anyone meant to keep.
const SIDES: std::ops::RangeInclusive<u32> = 100..=32_768;

impl WindowPlace {
    /// A `window=` value: `x|y|width|height|scale|maximized`, x and y empty when not known.
    pub fn parse(v: &str) -> Option<Self> {
        let fields: Vec<&str> = v.split('|').collect();
        let [x, y, w, h, scale, maximized] = fields.as_slice() else {
            return None;
        };
        let pos = match (x.parse(), y.parse()) {
            (Ok(x), Ok(y)) => Some((x, y)),
            _ => None,
        };
        let size: (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        let scale: f32 = scale.parse().ok()?;
        if !SIDES.contains(&size.0) || !SIDES.contains(&size.1) || !(0.25..=8.0).contains(&scale) {
            return None;
        }
        Some(Self {
            pos,
            size,
            scale,
            maximized: *maximized == "1",
        })
    }

    pub fn line(&self) -> String {
        let (x, y) = self
            .pos
            .map(|(x, y)| (x.to_string(), y.to_string()))
            .unwrap_or_default();
        let (w, h) = self.size;
        let m = if self.maximized { "1" } else { "0" };
        format!("{x}|{y}|{w}|{h}|{}|{m}", self.scale)
    }
}

impl super::BigTextApp {
    /// Notes the window's place as it is now, for the settings saved on exit. While it is
    /// maximized only that is noted: the place it goes back to stays the one from before.
    /// Nothing is noted while it is minimized or full screen.
    pub(super) fn track_window(&mut self, ctx: &egui::Context) {
        let (minimized, maximized, fullscreen, outer, native) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.minimized,
                v.maximized,
                v.fullscreen,
                v.outer_rect,
                v.native_pixels_per_point,
            )
        });
        if minimized == Some(true) || fullscreen == Some(true) {
            return;
        }
        // On macOS egui asks whether the window is maximized only when it opens.
        if !cfg!(target_os = "macos") && maximized == Some(true) {
            if let Some(p) = &mut self.window_place {
                p.maximized = true;
            }
            return;
        }
        let ppp = ctx.pixels_per_point();
        let inner = ctx.content_rect().size() * ppp;
        let size = (inner.x.round() as u32, inner.y.round() as u32);
        if !SIDES.contains(&size.0) || !SIDES.contains(&size.1) {
            return;
        }
        self.window_place = Some(WindowPlace {
            pos: outer.map(|r| {
                (
                    (r.min.x * ppp).round() as i32,
                    (r.min.y * ppp).round() as i32,
                )
            }),
            size,
            scale: native.unwrap_or(ppp / ctx.zoom_factor()),
            maximized: false,
        });
    }
}

/// Gives the window about to open the place the last one closed at (eframe's `window_builder`,
/// which runs once the system's screens can be asked). `new_window`: a second window, which
/// keeps the size and lets the system place it, so it does not cover the first one.
pub fn restore(builder: egui::ViewportBuilder, new_window: bool) -> egui::ViewportBuilder {
    match super::extras::load().window {
        Some(p) => apply(builder, &p, new_window, &screens(p.scale)),
        None => builder,
    }
}

/// Whether `p` keeps its position on the screens there are now (`None`: none known). For the
/// self-test: the window's own place, on a screen while the test runs, has to.
pub(crate) fn kept_on_screen(p: &WindowPlace) -> Option<bool> {
    let screens = screens(p.scale);
    (!screens.is_empty()).then(|| fit(p, &screens).pos.is_some())
}

fn apply(
    mut builder: egui::ViewportBuilder,
    p: &WindowPlace,
    new_window: bool,
    screens: &[Area],
) -> egui::ViewportBuilder {
    let fit = fit(p, screens);
    let s = p.scale;
    builder = builder.with_inner_size([fit.size.0 as f32 / s, fit.size.1 as f32 / s]);
    if let (Some((x, y)), false) = (fit.pos, new_window) {
        builder = builder.with_position([x as f32 / s, y as f32 / s]);
    }
    if p.maximized {
        builder = builder.with_maximized(true);
    }
    builder
}

/// A screen's usable area, in the pixels of the saved place.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

impl Area {
    /// The width and height that `self` and `o` have in common.
    fn overlap(&self, o: &Area) -> (i64, i64) {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        (w.max(0), h.max(0))
    }
}

#[derive(Debug, PartialEq)]
struct Fit {
    pos: Option<(i32, i32)>,
    size: (u32, u32),
}

/// The saved place on these screens. The position stays only if enough of the title bar is on a
/// screen to drag the window by; with no screens known (Wayland), there is no position. The size
/// is cut to the screen the window goes on, or to the largest one.
fn fit(p: &WindowPlace, screens: &[Area]) -> Fit {
    let px = |points: f32| (points * p.scale).round() as i64;
    let (w, h) = (i64::from(p.size.0), i64::from(p.size.1));
    let on = p.pos.and_then(|(x, y)| {
        let bar = Area {
            x: x.into(),
            y: y.into(),
            w,
            h: px(32.0),
        };
        screens
            .iter()
            .map(|s| (s, s.overlap(&bar)))
            .filter(|(_, (ow, oh))| *ow >= px(100.0).min(w) && *oh >= px(16.0))
            .max_by_key(|(_, (ow, oh))| ow * oh)
            .map(|(s, _)| *s)
    });
    let screen = on.or_else(|| screens.iter().copied().max_by_key(|s| s.w * s.h));
    let size = match screen {
        Some(s) => (
            w.min(s.w).max(*SIDES.start() as i64) as u32,
            h.min(s.h).max(*SIDES.start() as i64) as u32,
        ),
        None => p.size,
    };
    Fit {
        pos: on.and(p.pos),
        size,
    }
}

/// The work areas of the monitors, without the taskbar (the process is DPI aware by now: winit
/// makes it so before the window opens, so these are physical pixels).
#[cfg(windows)]
fn screens(_scale: f32) -> Vec<Area> {
    use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };

    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the list given to EnumDisplayMonitors below, alive during the call.
        let list = unsafe { &mut *(data as *mut Vec<Area>) };
        // SAFETY: a plain C struct, all zeros is its empty value.
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        // SAFETY: a monitor the enumeration gave, and a MONITORINFO with its size set.
        if unsafe { GetMonitorInfoW(m, &mut info) } != 0 {
            let r = info.rcWork;
            list.push(Area {
                x: r.left.into(),
                y: r.top.into(),
                w: i64::from(r.right) - i64::from(r.left),
                h: i64::from(r.bottom) - i64::from(r.top),
            });
        }
        TRUE
    }

    let mut list: Vec<Area> = Vec::new();
    // SAFETY: the callback only adds to `list`, which outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &mut list as *mut Vec<Area> as LPARAM,
        );
    }
    list
}

/// The displays in global coordinates (points from the main display's top-left corner, as winit
/// gives the window's position), in the saved place's pixels.
#[cfg(target_os = "macos")]
fn screens(scale: f32) -> Vec<Area> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }

    let mut ids = [0u32; 32];
    let mut n = 0u32;
    // SAFETY: room for `ids.len()` display ids; `n` gets how many were written.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
        return Vec::new();
    }
    let s = f64::from(scale);
    ids[..(n as usize).min(ids.len())]
        .iter()
        .map(|&id| {
            // SAFETY: a display id the list just gave.
            let r = unsafe { CGDisplayBounds(id) };
            Area {
                x: (r.origin.x * s).round() as i64,
                y: (r.origin.y * s).round() as i64,
                w: (r.size.width * s).round() as i64,
                h: (r.size.height * s).round() as i64,
            }
        })
        .collect()
}

/// The monitors on X11 (RandR), or the whole screen without RandR 1.5. None on Wayland, where a
/// program does not place its window.
#[cfg(target_os = "linux")]
fn screens(_scale: f32) -> Vec<Area> {
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Vec::new();
    }
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return Vec::new();
    };
    let Some(root) = conn.setup().roots.get(screen) else {
        return Vec::new();
    };
    let monitors = conn
        .randr_get_monitors(root.root, true)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.monitors)
        .unwrap_or_default();
    if monitors.is_empty() {
        return vec![Area {
            x: 0,
            y: 0,
            w: root.width_in_pixels.into(),
            h: root.height_in_pixels.into(),
        }];
    }
    monitors
        .iter()
        .map(|m| Area {
            x: m.x.into(),
            y: m.y.into(),
            w: m.width.into(),
            h: m.height.into(),
        })
        .collect()
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn screens(_scale: f32) -> Vec<Area> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(pos: Option<(i32, i32)>, w: u32, h: u32) -> WindowPlace {
        WindowPlace {
            pos,
            size: (w, h),
            scale: 1.5,
            maximized: false,
        }
    }

    const LEFT: Area = Area {
        x: 0,
        y: 0,
        w: 2560,
        h: 1400,
    };
    const RIGHT: Area = Area {
        x: 2560,
        y: -200,
        w: 1920,
        h: 1040,
    };

    #[test]
    fn the_settings_line_reads_back() {
        for p in [
            place(Some((-1900, 40)), 1600, 900),
            place(None, 1200, 800),
            WindowPlace {
                maximized: true,
                scale: 1.0,
                ..place(Some((10, 10)), 300, 200)
            },
        ] {
            assert_eq!(WindowPlace::parse(&p.line()), Some(p), "{}", p.line());
            let line = format!("window={}\n", p.line());
            let parsed = super::super::extras::parse(&line).window;
            assert_eq!(parsed, Some(p));
            let back = super::super::extras::Persisted {
                window: parsed,
                ..Default::default()
            };
            assert!(super::super::extras::serialize(&back).contains(&line));
        }
        for bad in [
            "",
            "1|2|3",
            "1|2|50|50|1|0",
            "1|2|800|600|0|0",
            "1|2|800|600|x|0",
            "1|2|-800|600|1|0",
        ] {
            assert_eq!(WindowPlace::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_place_on_a_screen_comes_back_whole() {
        let p = place(Some((2700, -150)), 1500, 900);
        let f = fit(&p, &[LEFT, RIGHT]);
        assert_eq!(
            f,
            Fit {
                pos: Some((2700, -150)),
                size: (1500, 900)
            }
        );
    }

    #[test]
    fn a_place_on_a_screen_now_gone_opens_at_the_usual_place() {
        // The right monitor was unplugged.
        let p = place(Some((2700, -150)), 1500, 900);
        assert_eq!(
            fit(&p, &[LEFT]),
            Fit {
                pos: None,
                size: (1500, 900)
            }
        );
        // Only the far right end of the title bar shows: not enough to drag it by.
        let p = place(Some((-1450, 100)), 1500, 900);
        assert_eq!(fit(&p, &[LEFT]).pos, None);
        // The title bar above the top of the screen, only the window's lower part on it.
        let p = place(Some((100, -500)), 1500, 900);
        assert_eq!(fit(&p, &[LEFT]).pos, None);
        // Most of it off to the left, but a good part of the title bar on the screen.
        let p = place(Some((-1000, 100)), 1500, 900);
        assert_eq!(fit(&p, &[LEFT]).pos, Some((-1000, 100)));
    }

    #[test]
    fn the_size_is_cut_to_the_screen() {
        let p = place(Some((2600, 0)), 3000, 2000);
        assert_eq!(
            fit(&p, &[LEFT, RIGHT]),
            Fit {
                pos: Some((2600, 0)),
                size: (1920, 1040)
            }
        );
        // Off every screen: cut to the largest.
        let p = place(Some((9000, 9000)), 3000, 2000);
        assert_eq!(
            fit(&p, &[RIGHT, LEFT]),
            Fit {
                pos: None,
                size: (2560, 1400)
            }
        );
    }

    #[test]
    fn with_no_screens_known_only_the_size_comes_back() {
        let p = place(Some((10, 10)), 1500, 900);
        assert_eq!(
            fit(&p, &[]),
            Fit {
                pos: None,
                size: (1500, 900)
            }
        );
    }

    #[test]
    fn the_window_gets_the_place_in_points() {
        let p = WindowPlace {
            maximized: true,
            ..place(Some((300, 150)), 1500, 900)
        };
        let b = apply(egui::ViewportBuilder::default(), &p, false, &[LEFT]);
        assert_eq!(b.position, Some(egui::pos2(200.0, 100.0)));
        assert_eq!(b.inner_size, Some(egui::vec2(1000.0, 600.0)));
        assert_eq!(b.maximized, Some(true));
        // A second window: the size, not the place.
        let b = apply(egui::ViewportBuilder::default(), &p, true, &[LEFT]);
        assert_eq!(b.position, None);
        assert_eq!(b.inner_size, Some(egui::vec2(1000.0, 600.0)));
    }
}
