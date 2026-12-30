//! A translucent white wipe over the actual letters. The old word is held
//! only in a bounded in-memory bitmap until the editor reveals the new text.
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::w,
};

pub const START: u32 = WM_APP + 4;
pub const CANCEL: u32 = WM_APP + 5;
pub const TIMER: usize = 17;
const MAX_W: i32 = 720;
const MAX_H: i32 = 128;

#[derive(Clone)]
pub struct Snapshot {
    area: RECT,
    pixels: Arc<[u32]>,
}
struct Cue {
    area: RECT,
    owner: usize,
    sent: Instant,
    old: Option<Snapshot>,
    initial: bool,
}
static PENDING: Mutex<Option<Cue>> = Mutex::new(None);

fn post(tray: usize, cue: Cue) {
    if let Ok(mut next) = PENDING.lock() {
        *next = Some(cue);
        unsafe {
            let _ = PostMessageW(Some(HWND(tray as _)), START, WPARAM(0), LPARAM(0));
        }
    }
}
pub fn begin(tray: usize, owner: usize, old: &Snapshot) {
    post(
        tray,
        Cue {
            area: old.area,
            owner,
            sent: Instant::now(),
            old: Some(old.clone()),
            initial: true,
        },
    );
}
pub fn request(tray: usize, owner: usize, area: RECT, old: Option<Snapshot>) {
    let old = old.filter(|s| {
        (s.area.left - area.left).abs() <= 3
            && (s.area.top - area.top).abs() <= 2
            && (s.area.bottom - area.bottom).abs() <= 2
    });
    post(
        tray,
        Cue {
            area,
            owner,
            sent: Instant::now(),
            old,
            initial: false,
        },
    );
}

struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
    pixels: *mut u32,
    size: SIZE,
}
impl Canvas {
    fn new(w: i32, h: i32) -> Option<Self> {
        if !(2..=MAX_W).contains(&w) || !(5..=MAX_H).contains(&h) {
            return None;
        }
        let size = SIZE { cx: w, cy: h };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut s = Self {
                dc: CreateCompatibleDC(None),
                bitmap: HBITMAP::default(),
                original: HGDIOBJ::default(),
                pixels: std::ptr::null_mut(),
                size,
            };
            if s.dc.is_invalid() {
                return None;
            }
            let mut buffer = std::ptr::null_mut();
            s.bitmap =
                CreateDIBSection(Some(s.dc), &info, DIB_RGB_COLORS, &mut buffer, None, 0).ok()?;
            if buffer.is_null() {
                return None;
            }
            s.pixels = buffer.cast();
            s.original = SelectObject(s.dc, s.bitmap.into());
            if s.original.is_invalid() {
                return None;
            }
            Some(s)
        }
    }
    fn buffer(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (self.size.cx * self.size.cy) as usize)
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.original.is_invalid() {
                let _ = SelectObject(self.dc, self.original);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
            }
        }
    }
}

// Read precisely one UIA-provided, single-line word rectangle. Never capture
// the caret approximation, a whole edit control, or another foreground window.
pub fn capture(owner: usize, area: RECT) -> Option<Snapshot> {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    let mut image = Canvas::new(w, h)?;
    unsafe {
        if GetForegroundWindow().0 as usize != owner {
            return None;
        }
        for x in [area.left, area.left + w / 2, area.right - 1] {
            for y in [area.top, area.top + h / 2, area.bottom - 1] {
                let hwnd = WindowFromPoint(POINT { x, y });
                if GetAncestor(hwnd, GA_ROOT).0 as usize != owner {
                    return None;
                }
            }
        }
        let source = GetDC(None);
        if source.is_invalid() {
            return None;
        }
        let result = BitBlt(
            image.dc,
            0,
            0,
            w,
            h,
            Some(source),
            area.left,
            area.top,
            SRCCOPY,
        );
        let _ = ReleaseDC(None, source);
        result.ok()?;
        if GetForegroundWindow().0 as usize != owner {
            return None;
        }
    }
    let pixels = image.buffer();
    if pixels.iter().all(|v| v & 0xffffff == pixels[0] & 0xffffff) {
        return None;
    }
    Some(Snapshot {
        area,
        pixels: Arc::from(&*pixels),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    Wave,
    Pulse,
    Glint,
    Off,
}
impl Effect {
    pub const ALL: [Self; 4] = [Self::Wave, Self::Pulse, Self::Glint, Self::Off];
    pub fn label(self) -> &'static str {
        match self {
            Self::Wave => "Белая волна",
            Self::Pulse => "Импульс",
            Self::Glint => "Блик",
            Self::Off => "Без анимации",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Wave => "wave",
            Self::Pulse => "pulse",
            Self::Glint => "glint",
            Self::Off => "off",
        }
    }
    fn path() -> std::io::Result<std::path::PathBuf> {
        let root = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| std::io::Error::other("LOCALAPPDATA"))?;
        Ok(root.join("FastKey").join("effect.txt"))
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Animation {
    pub effect: Effect,
    pub millis: u64,
    pub transparency: u8,
}
impl Animation {
    pub const SPEEDS: [u64; 5] = [900, 600, 450, 300, 225];
    pub const FADE: [u8; 6] = [0, 20, 40, 60, 80, 90];
    fn parse(value: &str) -> Self {
        let mut parts = value.split_whitespace();
        let name = parts.next().unwrap_or_default();
        let effect = Effect::ALL
            .into_iter()
            .find(|e| e.id() == name)
            .unwrap_or(Effect::Wave);
        let millis = parts
            .next()
            .and_then(|v| v.parse().ok())
            .filter(|v| Self::SPEEDS.contains(v))
            .unwrap_or(450);
        let transparency = parts
            .next()
            .and_then(|v| v.parse().ok())
            .filter(|v| Self::FADE.contains(v))
            .unwrap_or(0);
        Self {
            effect,
            millis,
            transparency,
        }
    }
    pub fn load() -> Self {
        let text = Effect::path()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        Self::parse(&text)
    }
    fn encode(self) -> String {
        format!("{} {} {}", self.effect.id(), self.millis, self.transparency)
    }
    pub fn save(self) -> std::io::Result<()> {
        let file = Effect::path()?;
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, self.encode())
    }
}
struct Surface {
    animation: Animation,
    window: HWND,
    image: Canvas,
    at: POINT,
    owner: usize,
    since: Instant,
    previous: Option<Vec<u32>>,
    initial: bool,
}
impl Surface {
    fn new(cue: Cue, animation: Animation) -> Option<Self> {
        let r = cue.area;
        let mut width = (r.right - r.left).clamp(2, MAX_W);
        let height = (r.bottom - r.top).clamp(5, MAX_H);
        let previous = cue.old.map(|s| {
            let old_w = (s.area.right - s.area.left) as usize;
            let old_h = (s.area.bottom - s.area.top) as usize;
            width = width.max(old_w as i32);
            let mut pixels = Vec::with_capacity((width * height) as usize);
            // Extend a shorter word with a border colour sampled inside it.
            let background = s.pixels[old_w - 1];
            for y in 0..height as usize {
                let start = y.min(old_h - 1) * old_w;
                pixels.extend_from_slice(&s.pixels[start..start + old_w]);
                pixels.resize((y + 1) * width as usize, background);
            }
            pixels
        });
        let at = POINT {
            x: r.left,
            y: r.top,
        };
        let image = Canvas::new(width, height)?;
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TRANSPARENT,
                w!("STATIC"),
                if previous.is_some() {
                    w!("FastKey.Wave")
                } else {
                    w!("FastKey.Shine")
                },
                WS_POPUP,
                at.x,
                at.y,
                width,
                height,
                None,
                None,
                None,
                None,
            )
            .ok()?
        };
        Some(Self {
            window,
            image,
            at,
            owner: cue.owner,
            since: Instant::now(),
            previous,
            animation,
            initial: cue.initial,
        })
    }
    fn draw(&mut self) -> bool {
        let age = self.since.elapsed();
        let duration = Duration::from_millis(self.animation.millis);
        if age >= duration || unsafe { GetForegroundWindow().0 as usize } != self.owner {
            return false;
        }
        let size = self.image.size;
        let t = age.as_secs_f32() / duration.as_secs_f32();
        render(
            self.image.buffer(),
            size.cx as usize,
            size.cy as usize,
            t,
            self.previous.as_deref(),
            self.animation.effect,
            self.animation.transparency,
        );
        unsafe {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.window,
                None,
                Some(&self.at),
                Some(&size),
                Some(self.image.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}
#[derive(Default)]
pub struct Wave(Option<Surface>);
impl Wave {
    pub fn start(&mut self, hwnd: HWND, animation: Animation) {
        let Some(cue) = PENDING.lock().ok().and_then(|mut slot| slot.take()) else {
            return;
        };
        if cue.sent.elapsed() > Duration::from_millis(125) {
            return;
        }

        let Some(mut surface) = Surface::new(cue, animation) else {
            return;
        };
        // The first frame already follows the old word. Continue from that
        // frame when a browser publishes the final width asynchronously.
        if !surface.initial
            && let Some(previous) = &self.0
            && previous.initial
            && previous.owner == surface.owner
            && (previous.at.x - surface.at.x).abs() <= 3
            && (previous.at.y - surface.at.y).abs() <= 2
        {
            surface.since = previous.since;
        }
        if !surface.draw() {
            return;
        }
        unsafe {
            if SetTimer(Some(hwnd), TIMER, 16, None) == 0 {
                return;
            }
            let _ = ShowWindow(surface.window, SW_SHOWNOACTIVATE);
        }
        self.0 = Some(surface);
    }
    pub fn tick(&mut self, hwnd: HWND) {
        if let Some(surface) = &mut self.0
            && !surface.draw()
        {
            self.stop(hwnd);
        }
    }
    pub fn stop(&mut self, hwnd: HWND) {
        if self.0.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
        }
    }
}

// Pixels behind the moving front are transparent, exposing the real editor.
// Ahead of it the old letters stay intact. Composite the white crest in
// premultiplied BGRA so there is no dark outline on a light background.
fn render(
    pixels: &mut [u32],
    w: usize,
    h: usize,
    t: f32,
    old: Option<&[u32]>,
    effect: Effect,
    transparency: u8,
) {
    let smooth = |z: f32| {
        let a = z.clamp(0., 1.);
        a * a * (3. - 2. * a)
    };
    let width = w as f32;
    let height = h as f32;
    let radius = (0.32 * width).clamp(8., 1.15 * height + 10.);
    let bend = 0.20 * height;
    let pad = 0.20 * radius + bend;
    let progress = t * 0.52 + smooth(t) * 0.48;
    let x0 = progress * (width + 2. * pad) - pad;
    // Only attenuate the white highlight. Fading the snapshot as well
    // would superimpose old and new letters while the front is moving.
    let strength =
        (1. - f32::from(transparency) / 100.) * smooth(t / 0.11) * smooth((1. - t) / 0.16);
    for y in 0..h {
        let v = (y as f32 + 0.5) / height;
        let curve = (v * std::f32::consts::TAU - 1.6 * t).sin();
        let front = x0 + bend * (0.66 * curve + 0.34 * (1. - 2. * v));
        let envelope = smooth(v * 7.) * smooth((1. - v) * 7.) * strength;
        for x in 0..w {
            let i = y * w + x;
            let u = (x as f32 + 0.5) / width;
            let d = match effect {
                Effect::Wave => (x as f32 + 0.5 - front) / radius,
                // Two curved crests travel outwards from the centre.
                Effect::Pulse => {
                    ((2. * u - 1.).abs() + 0.12 * (2. * v - 1.).powi(2) + 0.15 - 1.42 * progress)
                        / 0.31
                }
                // A slender slanted reflection sweeps up from the baseline.
                Effect::Glint => (1. - v + 0.27 * u + 0.12 - 1.51 * progress) / 0.26,
                Effect::Off => {
                    pixels[i] = 0;
                    continue;
                }
            };
            let keep = smooth(d * 2.7 + 0.5);
            let core = (1. - (d * 1.65).abs()).max(0.);
            let halo = (1. - d * d).max(0.).powi(2);
            let echo = (1. - ((d + 0.51) * 6.).abs()).max(0.);
            let white = envelope
                * match effect {
                    Effect::Pulse => 0.46 * core + 0.44 * halo + 0.22 * echo,
                    Effect::Glint => 0.56 * core * core + 0.38 * halo + 0.24 * echo,
                    _ => 0.49 * core + 0.45 * halo + 0.14 * echo,
                };
            let previous = old.map_or(0, |p| p[i]);
            let retain = if old.is_some() {
                keep * (1. - white)
            } else {
                0.
            };
            let channel = |c: u32| (white * 255. + retain * (c & 255) as f32).round() as u32;
            pixels[i] = (channel(255) << 24)
                | (channel(previous >> 16) << 16)
                | (channel(previous >> 8) << 8)
                | channel(previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animation_preferences_and_intensity() {
        let legacy = Animation::parse("glint");
        assert_eq!(
            legacy,
            Animation {
                effect: Effect::Glint,
                millis: 450,
                transparency: 0
            }
        );
        assert_eq!(Animation::parse("glint 0 200"), legacy);
        for effect in Effect::ALL {
            for millis in Animation::SPEEDS {
                for transparency in Animation::FADE {
                    let settings = Animation {
                        effect,
                        millis,
                        transparency,
                    };
                    assert_eq!(Animation::parse(&settings.encode()), settings);
                }
            }
            if effect == Effect::Off {
                continue;
            }
            let mut p = [0u32; 96 * 24];
            let mut peak = 256;
            for fade in Animation::FADE {
                render(&mut p, 96, 24, 0.5, None, effect, fade);
                let next = p.iter().map(|v| v >> 24).max().unwrap();
                assert!(next > 0 && next < peak);
                peak = next;
            }
        }
    }
    #[test]
    fn distinct_reveal_directions() {
        let old = [0xff324152u32; 96 * 24];
        let mut p = [0u32; 96 * 24];
        for effect in [Effect::Glint, Effect::Pulse] {
            render(&mut p, 96, 24, 0., Some(&old), effect, 0);
            assert_eq!(p, old);
            render(&mut p, 96, 24, 0.5, Some(&old), effect, 0);
            if effect == Effect::Pulse {
                assert_eq!(p[12 * 96 + 48], 0);
                assert_eq!(p[12 * 96 + 2], old[0]);
                assert_eq!(p[12 * 96 + 93], old[0]);
            } else {
                assert_eq!(p[22 * 96 + 48], 0);
                assert_eq!(p[96 + 48], old[0]);
            }
            render(&mut p, 96, 24, 1., Some(&old), effect, 0);
            assert!(p.iter().all(|v| *v == 0));
        }
    }
    #[test]
    fn white_translucent_front_crosses_the_letters() {
        let mut p = [0u32; 96 * 24];
        render(&mut p, 96, 24, 0.5, None, Effect::Wave, 0);
        assert!(p[12 * 96..13 * 96].iter().any(|v| v >> 24 > 210));
        for v in p {
            let alpha = v >> 24;
            assert!(alpha < 245 && [0, 8, 16].iter().all(|s| ((v >> s) & 255) == alpha));
        }
    }
    #[test]
    fn original_pixels_give_way_to_the_editor_from_left_to_right() {
        let mut p = [0u32; 96 * 24];
        let old = [0xff324152u32; 96 * 24];
        render(&mut p, 96, 24, 0., Some(&old), Effect::Wave, 0);
        assert_eq!(p, old);
        render(&mut p, 96, 24, 0.5, Some(&old), Effect::Wave, 0);
        assert_eq!(p[96 * 12 + 4], 0);
        assert_eq!(p[96 * 12 + 91], old[0]);
        render(&mut p, 96, 24, 1., Some(&old), Effect::Wave, 0);
        assert!(p.iter().all(|v| *v == 0));
    }
}
