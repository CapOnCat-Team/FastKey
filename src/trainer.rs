use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForSystem, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("FastKey.Trainer");
const LESSONS: [(&str, &str); 3] = [
    (
        "Русские слова",
        "утро письмо встреча сегодня спасибо пожалуйста действительно обязательно здравствуйте путешествие объявление внимание скорость печати",
    ),
    (
        "Технологии",
        "клавиатура клавиши раскладка переключение компьютер браузер аккаунт мессенджер скриншот интерфейс фреймворк репозиторий программист",
    ),
    (
        "Предложения",
        "Утром я открыл окно. На столе лежала новая клавиатура. Я напечатал письмо, проверил текст и отправил его другу.",
    ),
];
#[derive(Default)]
struct Session {
    mode: usize,
    words: Vec<&'static str>,
    index: usize,
    pos: usize,
    errors: usize,
    attempts: usize,
    missed: Vec<&'static str>,
    wrong: bool,
    start: Option<Instant>,
    elapsed: Duration,
}
impl Session {
    fn new(mode: usize) -> Self {
        Self {
            mode,
            words: LESSONS[mode].1.split_whitespace().collect(),
            ..Self::default()
        }
    }
    fn pause(&mut self) {
        if let Some(t) = self.start.take() {
            self.elapsed += t.elapsed();
        }
    }
    fn done(&self) -> bool {
        self.index == self.words.len()
    }
    fn input(&mut self, ch: char) {
        if self.done() {
            return;
        }
        if ch == '\u{8}' {
            if !self.wrong {
                self.pos = self.pos.saturating_sub(1);
            }
            self.wrong = false;
            return;
        }
        if ch.is_control() {
            return;
        }
        self.start.get_or_insert_with(Instant::now);
        let word = self.words[self.index];
        self.attempts += 1;
        self.wrong = word.chars().nth(self.pos).unwrap_or(' ') != ch;
        if self.wrong {
            self.errors += 1;
            if !self.missed.contains(&word) {
                self.missed.push(word);
            }
        } else if ch == ' ' {
            self.index += 1;
            self.pos = 0;
            if self.done() {
                self.pause();
            }
        } else {
            self.pos += 1;
        }
    }
    fn repeat(&mut self) {
        let mut next = Self::new(self.mode);
        if self.done() && !self.missed.is_empty() {
            next.words = std::mem::take(&mut self.missed);
        }
        *self = next;
    }
    fn stats(&self) -> (usize, usize) {
        let seconds =
            (self.elapsed + self.start.map(|t| t.elapsed()).unwrap_or_default()).as_secs_f64();
        let count = self.words[..self.index]
            .iter()
            .map(|w| w.chars().count() + 1)
            .sum::<usize>()
            + self.pos;
        (
            (count as f64 * 60. / seconds.max(1.)) as usize,
            if self.attempts == 0 {
                100
            } else {
                ((self.attempts - self.errors) * 100 + self.attempts / 2) / self.attempts
            },
        )
    }
}
thread_local! {static GAME:RefCell<Session>=RefCell::new(Session::new(0));}

pub fn open() -> Result<()> {
    unsafe {
        if let Ok(hwnd) = FindWindowW(CLASS, None) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
            return Ok(());
        }
        let h = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            hInstance: h,
            lpszClassName: CLASS,
            lpfnWndProc: Some(proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let dpi = GetDpiForSystem() as i32;
        let mut rect = RECT {
            right: 680 * dpi / 96,
            bottom: 360 * dpi / 96,
            ..Default::default()
        };
        AdjustWindowRect(&mut rect, style, false)?;
        GAME.with_borrow_mut(|s| *s = Session::new(0));
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("FastKey  •  Тренажёр печати"),
            style | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(h),
            None,
        )?;
        Ok(())
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => paint(hwnd),
            WM_KILLFOCUS => GAME.with_borrow_mut(Session::pause),
            WM_CHAR => GAME.with_borrow_mut(|s| {
                if let Some(ch) = char::from_u32(wp.0 as u32) {
                    s.input(ch)
                }
            }),
            WM_KEYDOWN if wp.0 == 27 => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_KEYDOWN if wp.0 == 13 => GAME.with_borrow_mut(Session::repeat),
            WM_KEYDOWN if wp.0 == 9 => {
                GAME.with_borrow_mut(|s| *s = Session::new((s.mode + 1) % LESSONS.len()))
            }
            WM_LBUTTONDOWN => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                let x = (lp.0 as i16 as i32) * 680 / r.right.max(1);
                let y = ((lp.0 >> 16) as i16 as i32) * 360 / r.bottom.max(1);
                GAME.with_borrow_mut(|s| {
                    if (18..60).contains(&y) && (25..655).contains(&x) {
                        *s = Session::new(((x - 25) / 210) as usize);
                    }
                    if (300..346).contains(&y) && (25..430).contains(&x) {
                        s.repeat();
                    }
                });
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        if msg != WM_PAINT {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        LRESULT(0)
    }
}
const INK: u32 = 0x302318;
const GREEN: u32 = 0x736800;
const RED: u32 = 0x3431bf;
const MUTED: u32 = 0x79695d;
fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, r.right, r.bottom);
        let old = SelectObject(dc, bitmap.into());
        let px = |v: i32| v * r.right / 680;
        let fill = |x, y, w, h, color| {
            let brush = CreateSolidBrush(COLORREF(color));
            FillRect(
                dc,
                &RECT {
                    left: px(x),
                    top: px(y),
                    right: px(x + w),
                    bottom: px(y + h),
                },
                brush,
            );
            let _ = DeleteObject(brush.into());
        };
        SetBkMode(dc, TRANSPARENT);
        let label = |x, y, size, color, text: &str| {
            let font = CreateFontW(
                -px(size),
                0,
                0,
                0,
                if size > 20 { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let prev = SelectObject(dc, font.into());
            SetTextColor(dc, COLORREF(color));
            let _ = TextOutW(dc, px(x), px(y), &text.encode_utf16().collect::<Vec<_>>());
            SelectObject(dc, prev);
            let _ = DeleteObject(font.into());
        };
        fill(0, 0, 680, 360, 0xfaf8f6);
        GAME.with_borrow(|s| {
            for (i, (name, _)) in LESSONS.iter().enumerate() {
                let x = 25 + i as i32 * 210;
                fill(x, 18, 204, 42, if i == s.mode { INK } else { 0xefe9e5 });
                label(
                    x + 20,
                    27,
                    18,
                    if i == s.mode { 0xffffff } else { INK },
                    name,
                );
            }
            let (speed, accuracy) = s.stats();
            label(
                25,
                78,
                18,
                MUTED,
                &format!(
                    "{} / {} слов       {} зн/мин       Точность {}%       Ошибок {}",
                    s.index,
                    s.words.len(),
                    speed,
                    accuracy,
                    s.errors
                ),
            );
            fill(25, 111, 624, 5, 0xe6ded7);
            fill(
                25,
                111,
                624 * s.index as i32 / s.words.len() as i32,
                5,
                GREEN,
            );
            fill(25, 132, 624, 152, 0xffffff);
            if s.done() {
                label(46, 156, 34, GREEN, "Урок завершён");
                label(
                    46,
                    222,
                    19,
                    INK,
                    &format!("Слов для повторения: {}", s.missed.len()),
                );
            } else {
                let word = s.words[s.index];
                let expected = word.chars().nth(s.pos);
                label(
                    46,
                    146,
                    17,
                    MUTED,
                    &format!(
                        "Далее    {}",
                        s.words
                            .iter()
                            .skip(s.index + 1)
                            .take(3)
                            .copied()
                            .collect::<Vec<_>>()
                            .join("   ")
                    ),
                );
                label(46, 171, 38, INK, word);
                if s.pos > 0 {
                    label(
                        46,
                        171,
                        38,
                        GREEN,
                        &word.chars().take(s.pos).collect::<String>(),
                    );
                }
                let key = expected
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "пробел".into());
                let hint = if s.wrong {
                    format!("Ошибка. Нажмите «{key}»")
                } else if expected.is_none() {
                    "Нажмите пробел".into()
                } else {
                    format!("Печатайте по образцу   •   Следующий знак «{key}»")
                };
                label(46, 238, 18, if s.wrong { RED } else { GREEN }, &hint);
            }
            fill(25, 300, 405, 46, INK);
            label(
                45,
                311,
                18,
                0xffffff,
                if s.done() && !s.missed.is_empty() {
                    "Enter    Повторить трудные слова"
                } else {
                    "Enter    Начать заново"
                },
            );
            label(454, 312, 17, MUTED, "Tab   Урок     Esc   Выход");
        });
        let _ = BitBlt(screen, 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perfect_lessons() {
        for (i, (_, text)) in LESSONS.iter().enumerate() {
            let mut s = Session::new(i);
            for c in text.chars().chain([' ']) {
                s.input(c);
            }
            assert!(s.done());
            assert_eq!(s.stats().1, 100);
            assert!(s.start.is_none());
        }
    }

    #[test]
    #[ignore = "opens the native trainer window"]
    fn trainer_window() {
        unsafe {
            assert!(FindWindowW(CLASS, None).is_err());
            open().unwrap();
            let hwnd = FindWindowW(CLASS, None).unwrap();
            SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(9)), None);
            for c in "клавиатура ".chars() {
                SendMessageW(hwnd, WM_CHAR, Some(WPARAM(c as usize)), None);
            }
            let _ = UpdateWindow(hwnd);
            GAME.with_borrow(|s| assert_eq!((s.mode, s.index, s.errors), (1, 1, 0)));
            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    fn repeat_only_misses() {
        let mut s = Session {
            words: vec!["да", "нет"],
            ..Default::default()
        };
        for c in "да нт".chars() {
            s.input(c);
        }
        assert!(s.wrong);
        assert_eq!(s.pos, 1);
        for c in "\u{8}ет ".chars() {
            s.input(c);
        }
        assert!(s.done());
        assert_eq!(s.stats().1, 88);
        s.repeat();
        assert_eq!(s.words, ["нет"]);
        assert_eq!(s.attempts, 0);
    }
}
