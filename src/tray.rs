use crate::{
    correct::Options,
    wave::{self, Animation, Effect, Wave},
    worker::{Listener, UNDO_ID},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

const TRAY: u32 = WM_APP + 1;
const SHOW_MENU: u32 = WM_APP + 2;
const RECREATE: u32 = WM_APP + 3;
const CLASS: PCWSTR = w!("FastKey.NotificationWindow");
const TOGGLE: usize = 1;
const SPELL: usize = 2;
const LAYOUT: usize = 3;
const SWITCH: usize = 4;
const TRAIN: usize = 7;
const HELP: usize = 5;
const EXIT: usize = 6;
const SPEED_FIRST: usize = 30;
const SPEED_LAST: usize = SPEED_FIRST + Animation::SPEEDS.len() - 1;
const FADE_FIRST: usize = 40;
const FADE_LAST: usize = FADE_FIRST + Animation::FADE.len() - 1;
const EFFECT_FIRST: usize = 20;
const EFFECT_LAST: usize = EFFECT_FIRST + Effect::ALL.len() - 1;
const PERSONAL: usize = 8;
const RESET: usize = 9;
const STARTUP: usize = 10;
static TASKBAR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

pub fn message(text: &str, style: MESSAGEBOX_STYLE) {
    unsafe {
        let _ = MessageBoxW(None, &HSTRING::from(text), w!("FastKey"), MB_OK | style);
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == TRAY && matches!(lp.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) {
            let _ = PostMessageW(Some(hwnd), SHOW_MENU, WPARAM(0), LPARAM(0));
        } else if TASKBAR.get() == Some(&msg) {
            let _ = PostMessageW(Some(hwnd), RECREATE, WPARAM(0), LPARAM(0));
        } else if msg == WM_CLOSE || msg == WM_DESTROY {
            PostQuitMessage(0);
        } else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        LRESULT(0)
    }
}

fn window() -> Result<HWND> {
    unsafe {
        let handle = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            hInstance: handle,
            lpszClassName: CLASS,
            lpfnWndProc: Some(procedure),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let _ = TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("FastKey"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(handle),
            None,
        )
    }
}

struct Tray {
    wave: Wave,
    animation: Animation,
    hwnd: HWND,
    listener: Listener,
    options: Options,
}

impl Tray {
    fn icon(&self, mode: NOTIFY_ICON_MESSAGE) -> Result<()> {
        let active = self.listener.active();
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_TIP | NIF_ICON,
            uCallbackMessage: TRAY,
            ..Default::default()
        };
        let (bitmap, text): (&[u8], &str) = if active {
            (
                include_bytes!(concat!(env!("OUT_DIR"), "/active.dib")),
                "FastKey • Включён\nПосле пробела • Отмена — 2 × Backspace",
            )
        } else {
            (
                include_bytes!(concat!(env!("OUT_DIR"), "/paused.dib")),
                "FastKey • На паузе",
            )
        };
        for (c, u) in data.szTip.iter_mut().zip(text.encode_utf16()) {
            *c = u;
        }
        unsafe {
            data.hIcon = CreateIconFromResourceEx(bitmap, true, 0x30000, 0, 0, LR_DEFAULTCOLOR)?;
            let ok = Shell_NotifyIconW(mode, &data).as_bool();
            let _ = DestroyIcon(data.hIcon);
            if !ok {
                return Err(Error::from_hresult(E_FAIL));
            }
        }
        Ok(())
    }

    fn menu(&self) -> Result<usize> {
        unsafe {
            let menu = CreatePopupMenu()?;
            let result = (|| {
                let item =
                    |flags, id, label: &str| AppendMenuW(menu, flags, id, &HSTRING::from(label));
                let check = |on| if on { MF_CHECKED } else { MF_UNCHECKED };
                item(
                    MF_STRING,
                    TOGGLE,
                    if self.listener.active() {
                        "Приостановить FastKey"
                    } else {
                        "Возобновить FastKey"
                    },
                )?;
                let _ = SetMenuDefaultItem(menu, TOGGLE as u32, 0);
                item(MF_SEPARATOR, 0, "")?;
                item(check(self.options.spelling), SPELL, "Исправлять опечатки")?;
                item(
                    check(self.options.layout),
                    LAYOUT,
                    "Исправлять неверную раскладку",
                )?;
                let flag = if self.options.layout {
                    MF_ENABLED
                } else {
                    MF_GRAYED
                };
                item(
                    check(self.options.switch) | flag,
                    SWITCH,
                    "Переключать язык ввода",
                )?;
                let effects = CreatePopupMenu()?;
                if let Err(e) = item(MF_POPUP, effects.0 as usize, "Анимация исправления")
                {
                    let _ = DestroyMenu(effects);
                    return Err(e);
                }
                for (index, effect) in Effect::ALL.into_iter().enumerate() {
                    AppendMenuW(
                        effects,
                        check(self.animation.effect == effect),
                        EFFECT_FIRST + index,
                        &HSTRING::from(effect.label()),
                    )?;
                }
                AppendMenuW(effects, MF_SEPARATOR, 0, PCWSTR::null())?;
                let submenu = |label: &str| -> Result<HMENU> {
                    let child = CreatePopupMenu()?;
                    if let Err(e) =
                        AppendMenuW(effects, MF_POPUP, child.0 as usize, &HSTRING::from(label))
                    {
                        let _ = DestroyMenu(child);
                        return Err(e);
                    }
                    Ok(child)
                };
                let speeds = submenu(&format!("Скорость  ·  {} мс", self.animation.millis))?;
                for (i, ms) in Animation::SPEEDS.into_iter().enumerate() {
                    let label = ["0,5×", "0,75×", "1×", "1,5×", "2×"][i];
                    AppendMenuW(
                        speeds,
                        check(ms == self.animation.millis),
                        SPEED_FIRST + i,
                        &HSTRING::from(format!("{label}  ·  {ms} мс")),
                    )?;
                }
                let fades = submenu(&format!(
                    "Прозрачность  ·  {}%",
                    self.animation.transparency
                ))?;
                for (i, fade) in Animation::FADE.into_iter().enumerate() {
                    AppendMenuW(
                        fades,
                        check(fade == self.animation.transparency),
                        FADE_FIRST + i,
                        &HSTRING::from(format!("{fade}%")),
                    )?;
                }
                item(MF_SEPARATOR, 0, "")?;
                let (enabled, count, error) = {
                    let profile = self.listener.profile.lock().unwrap();
                    (profile.enabled, profile.count(), profile.error)
                };
                item(check(enabled), PERSONAL, "Личный словарь и самообучение")?;
                if error {
                    item(MF_GRAYED, 0, "Ошибка чтения или записи словаря")?;
                }
                item(
                    if count > 0 || error {
                        MF_STRING
                    } else {
                        MF_GRAYED
                    },
                    RESET,
                    &format!("Очистить личный словарь…  ({count})"),
                )?;
                item(MF_SEPARATOR, 0, "")?;
                match crate::startup::enabled() {
                    Ok(on) => item(check(on), STARTUP, "Запускать при входе в Windows")?,
                    Err(_) => item(MF_STRING, STARTUP, "Автозапуск недоступен…")?,
                }
                item(MF_STRING, TRAIN, "Тренажёр печати…")?;
                item(MF_STRING, HELP, "Как пользоваться")?;
                item(MF_STRING, EXIT, "Выйти")?;
                let mut pt = POINT::default();
                GetCursorPos(&mut pt)?;
                let _ = SetForegroundWindow(self.hwnd);
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                    pt.x,
                    pt.y,
                    None,
                    self.hwnd,
                    None,
                );
                let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                Ok(cmd.0 as usize)
            })();
            let _ = DestroyMenu(menu);
            result
        }
    }

    fn help(&self) {
        let status = |ok| {
            if ok {
                "доступен"
            } else {
                "не найден"
            }
        };
        let [ru, en] = self.listener.dictionaries;
        let undo = if self.listener.hotkey {
            "Ctrl+Alt+Backspace отменяет замену и добавляет исходное слово в исключения личного словаря."
        } else {
            "Сочетание для добавления в исключения Ctrl+Alt+Backspace занято. Обычная отмена работает."
        };
        message(
            &format!(
                "FastKey  {}  •  Русский и английский\n\n\
            Проверка срабатывает только по пробелу. Например, наберите «ghbtn» или «првиет!» и нажмите пробел.\n\nОдин Backspace удаляет пробел. Два быстрых нажатия Backspace возвращают исходное слово целиком и прежнюю раскладку.\n\n\
            {undo}\n\n\
            FastKey автоматически учится на ваших правках. Исправьте слово через Backspace и продолжайте печатать. Неоднозначные правки запоминаются после двух повторений.\n\n\
            Словарь Windows для русского языка {rus}.\nСловарь Windows для английского языка {eng}.\n\n\
            Всё работает без интернета. Поля паролей пропускаются. Словарь защищён средствами Windows и хранится в %LOCALAPPDATA%\\FastKey\\personal.dat.\n\n\
            Данные модели — Tatoeba (CC0) и FrequencyWords, Hermit Dave (CC BY-SA 4.0). Подробности в model/README.md.",
                env!("CARGO_PKG_VERSION"),
                rus = status(ru),
                eng = status(en)
            ),
            MB_ICONINFORMATION,
        );
    }

    fn run(&mut self) -> Result<()> {
        self.icon(NIM_ADD)?;
        let mut msg = MSG::default();
        loop {
            let n = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
            if n == -1 {
                return Err(Error::from_thread());
            }
            if n == 0 {
                return Ok(());
            }
            match msg.message {
                WM_HOTKEY if msg.wParam.0 == UNDO_ID as usize => self.listener.undo(),
                RECREATE => self.icon(NIM_ADD)?,
                wave::CANCEL => self.wave.stop(self.hwnd),
                wave::START if self.options.wave && self.listener.active() => {
                    self.wave.start(self.hwnd, self.animation)
                }
                WM_TIMER if msg.wParam.0 == wave::TIMER => self.wave.tick(self.hwnd),
                SHOW_MENU => {
                    self.wave.stop(self.hwnd);
                    match self.menu()? {
                        TOGGLE => {
                            if self.listener.active() {
                                self.listener.pause();
                            } else {
                                self.listener.resume()?;
                            }
                            self.icon(NIM_MODIFY)?;
                        }
                        SPELL => self.options.spelling ^= true,
                        LAYOUT => self.options.layout ^= true,
                        SWITCH => self.options.switch ^= true,
                        id @ (EFFECT_FIRST..=EFFECT_LAST
                        | SPEED_FIRST..=SPEED_LAST
                        | FADE_FIRST..=FADE_LAST) => {
                            match id {
                                SPEED_FIRST..=SPEED_LAST => {
                                    self.animation.millis = Animation::SPEEDS[id - SPEED_FIRST]
                                }
                                FADE_FIRST..=FADE_LAST => {
                                    self.animation.transparency = Animation::FADE[id - FADE_FIRST]
                                }
                                _ => self.animation.effect = Effect::ALL[id - EFFECT_FIRST],
                            }
                            self.options.wave = self.animation.effect != Effect::Off;
                            if self.animation.save().is_err() {
                                message(
                                    "Не удалось сохранить выбор анимации. Он будет действовать до выхода из программы.",
                                    MB_ICONWARNING,
                                );
                            }
                        }
                        PERSONAL => {
                            let mut profile = self.listener.profile.lock().unwrap();
                            profile.toggle();
                            if profile.error {
                                drop(profile);
                                message(
                                    "Не удалось прочитать или сохранить личный словарь. Проверьте доступ к файлу personal.dat в папке FastKey.",
                                    MB_ICONWARNING,
                                );
                            }
                        }
                        RESET => {
                            let answer = unsafe {
                                MessageBoxW(
                                    Some(self.hwnd),
                                    w!(
                                        "Удалить все выученные замены и исключения? Встроенный словарь сохранится. Отменить удаление нельзя."
                                    ),
                                    w!("FastKey • Личный словарь"),
                                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                                )
                            };
                            if answer == IDYES {
                                let mut profile = self.listener.profile.lock().unwrap();
                                profile.clear();
                                if profile.error {
                                    drop(profile);
                                    message(
                                        "Не удалось очистить файл личного словаря.",
                                        MB_ICONWARNING,
                                    );
                                }
                            }
                        }
                        STARTUP => {
                            if let Err(error) = crate::startup::toggle() {
                                message(
                                    &format!("Не удалось изменить автозапуск FastKey.\n\n{error}"),
                                    MB_ICONWARNING,
                                );
                            }
                            continue;
                        }
                        TRAIN => {
                            if let Err(e) = crate::trainer::open() {
                                message(&format!("Не удалось открыть тренажёр. {e}"), MB_ICONERROR);
                            }
                            continue;
                        }
                        HELP => self.help(),
                        EXIT => return Ok(()),
                        _ => continue,
                    }
                    self.listener.configure(self.options);
                }
                _ => unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.wave.stop(self.hwnd);
        self.listener.pause();
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub fn run() -> Result<()> {
    unsafe {
        let lock = CreateMutexW(None, false, w!("Local\\FastKey.RuEn.Instance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(lock);
            if let Ok(other) = FindWindowW(CLASS, w!("FastKey")) {
                let _ = PostMessageW(Some(other), SHOW_MENU, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        let hwnd = window()?;
        let animation = Animation::load();
        let mut tray = Tray {
            animation,
            wave: Wave::default(),
            hwnd,
            listener: Listener::start(hwnd)?,
            options: Options {
                wave: animation.effect != Effect::Off,
                ..Options::default()
            },
        };
        tray.listener.configure(tray.options);
        let result = tray.run();
        drop(tray);
        let _ = CloseHandle(lock);
        result
    }
}
