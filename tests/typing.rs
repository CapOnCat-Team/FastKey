//! Opt-in desktop test. Only sends input while our own test field has focus.
use std::{
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::LoadLibraryW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

struct Fixture {
    app: Child,
    local: std::path::PathBuf,
    parent: HWND,
    initial: HKL,
}
fn launch(local: &std::path::Path) -> Child {
    let path = local.join("FastKey/effect.txt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let effect = if path.exists() {
        "glint 600 60"
    } else {
        "pulse 300 20"
    };
    std::fs::write(&path, effect).unwrap();
    println!("Testing effect {effect}");
    Command::new(env!("CARGO_BIN_EXE_fastkey"))
        .env("LOCALAPPDATA", local)
        .spawn()
        .unwrap()
}

fn app_window(pid: u32) -> Option<HWND> {
    unsafe {
        let w = FindWindowW(w!("FastKey.NotificationWindow"), w!("FastKey")).ok()?;
        let mut owner = 0;
        GetWindowThreadProcessId(w, Some(&mut owner));
        (owner == pid).then_some(w)
    }
}

impl Fixture {
    fn shutdown(&mut self) {
        unsafe {
            if let Some(w) = app_window(self.app.id()) {
                let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        for _ in 0..20 {
            if self.app.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.app.kill();
        let _ = self.app.wait();
    }
    fn restart(&mut self) {
        self.shutdown();
        assert!(self.app.wait().unwrap().success());
        self.app = launch(&self.local);
        pump(1350);
        assert!(app_window(self.app.id()).is_some());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.shutdown();
        unsafe {
            let _ = ActivateKeyboardLayout(self.initial, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0));
            let _ = DestroyWindow(self.parent);
        }
        let _ = std::fs::remove_file(self.local.join("FastKey/personal.dat"));
        let _ = std::fs::remove_file(self.local.join("FastKey/effect.txt"));
        let _ = std::fs::remove_dir(self.local.join("FastKey"));
        let _ = std::fs::remove_dir(&self.local);
    }
}

fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let remaining = until.saturating_duration_since(Instant::now());
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(
                None,
                remaining.as_millis() as u32 + 1,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
}

fn send(parent: HWND, edit: HWND, keys: &[VIRTUAL_KEY]) {
    unsafe {
        let mut events = vec![];
        for (vk, flags) in keys
            .iter()
            .map(|k| (*k, KEYBD_EVENT_FLAGS(0)))
            .chain(keys.iter().rev().map(|k| (*k, KEYEVENTF_KEYUP)))
        {
            events.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            });
        }
        assert_eq!(GetForegroundWindow(), parent, "Test window lost foreground");
        assert_eq!(GetFocus(), edit, "Test control lost focus");
        assert_eq!(
            SendInput(&events, size_of::<INPUT>() as i32),
            events.len() as u32
        );
    }
}

fn content(edit: HWND) -> String {
    let mut buf = [0; 160];
    let len = unsafe { GetWindowTextW(edit, &mut buf) };
    String::from_utf16_lossy(&buf[..len as usize])
}

fn prepare(edit: HWND, word: &str) {
    unsafe {
        let _ = SetFocus(Some(edit));
        SetWindowTextW(edit, &HSTRING::from(word)).unwrap();
        let end = word.encode_utf16().count();
        let _ = SendMessageW(edit, 0xb1, Some(WPARAM(end)), Some(LPARAM(end as isize))); // EM_SETSEL
    }
    pump(45);
}

fn check(edit: HWND, expected: &str) -> bool {
    let start = Instant::now();
    for _ in 0..60 {
        pump(10);
        if content(edit) == expected {
            break;
        }
    }
    pump(45);
    println!(
        "Expected {expected:?}, got {:?} after {:?}, layout {:04x}",
        content(edit),
        start.elapsed(),
        unsafe { GetKeyboardLayout(0) }.0 as usize & 0xffff
    );
    content(edit) == expected
}

#[test]
#[ignore = "uses the foreground desktop and a temporary test window"]
fn type_in_windows_controls() {
    unsafe {
        assert!(
            FindWindowW(w!("FastKey.NotificationWindow"), w!("FastKey")).is_err(),
            "Quit FastKey before the test"
        );
        let initial = GetKeyboardLayout(0);
        let mut list = [HKL::default(); 32];
        let count = GetKeyboardLayoutList(Some(&mut list));
        let layout = |code: usize| {
            list[..count as usize]
                .iter()
                .copied()
                .find(|h| h.0 as usize & 0xffff == code)
                .unwrap()
        };
        let (en, ru) = (layout(0x0409), layout(0x0419));
        let parent = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("FastKey • Проверка ввода"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            440,
            165,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = LoadLibraryW(w!("Msftedit.dll")).unwrap();
        let make = |class, y, style| {
            CreateWindowExW(
                WS_EX_CLIENTEDGE,
                class,
                w!(""),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32),
                10,
                y,
                380,
                30,
                Some(parent),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let edit = make(w!("EDIT"), 8, ES_AUTOHSCROLL);
        let rich = make(w!("RICHEDIT50W"), 43, ES_MULTILINE);
        let password = make(w!("EDIT"), 78, ES_PASSWORD);
        let _ = SetForegroundWindow(parent);
        // Never learn from tests in the user's real profile.
        let local = std::env::temp_dir().join(format!(
            "FastKey-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&local).unwrap();
        let app = launch(&local);
        let mut fixture = Fixture {
            local,
            app,
            parent,
            initial,
        };
        pump(1800);
        assert!(fixture.app.try_wait().unwrap().is_none());
        assert!(app_window(fixture.app.id()).is_some());
        ActivateKeyboardLayout(en, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)).unwrap();
        let mut passed = true;
        for (ctrl, before, key, after) in [
            (edit, "Првиет", VK_SPACE, "Привет "),
            (edit, "A wrold", VK_OEM_PERIOD, "A wrold."),
            (edit, "ghbdtn", VK_SPACE, "привет "),
        ] {
            prepare(ctrl, before);
            send(parent, ctrl, &[key]);
            passed &= check(ctrl, after);
            if key == VK_OEM_PERIOD {
                pump(170);
                passed &= check(edit, "A wrold.");
                send(parent, edit, &[VK_SPACE]);
                passed &= check(edit, "A world. ");
            }
            if before == "Првиет" {
                pump(70);
                let wave = FindWindowW(w!("STATIC"), w!("FastKey.Wave")).expect("No wave");
                assert!(IsWindowVisible(wave).as_bool());
                assert_eq!(GetFocus(), edit);
                assert_eq!(GetForegroundWindow(), parent);
                let flags = GetWindowLongW(wave, GWL_EXSTYLE) as u32;
                let required = (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0;
                assert_eq!(flags & required, required);
                let mut overlay = RECT::default();
                let mut input = RECT::default();
                GetWindowRect(wave, &mut overlay).unwrap();
                GetWindowRect(edit, &mut input).unwrap();
                println!("Wave {overlay:?}, field {input:?}");
                assert!(
                    overlay.left < input.right
                        && overlay.right > input.left
                        && overlay.top < input.bottom
                        && overlay.bottom > input.top
                );
                pump(470);
                assert!(!IsWindow(Some(wave)).as_bool());
            }
        }
        passed &= GetKeyboardLayout(0) == ru;
        send(parent, edit, &[VK_CONTROL, VK_MENU, VK_BACK]);
        passed &= check(edit, "ghbdtn ");
        passed &= GetKeyboardLayout(0) == en;
        prepare(edit, "ghbtn");
        send(parent, edit, &[VK_SPACE]);
        passed &= check(edit, "привет ");
        passed &= GetKeyboardLayout(0) == ru;
        send(parent, edit, &[VK_BACK]);
        passed &= check(edit, "привет");
        passed &= GetKeyboardLayout(0) == ru;
        send(parent, edit, &[VK_BACK]);
        passed &= check(edit, "ghbtn");
        passed &= GetKeyboardLayout(0) == en;
        send(parent, edit, &[VK_SPACE]);
        pump(200);
        passed &= check(edit, "ghbtn ");
        // Test a negative example, a corrected automatic replacement and
        // a repeated manual edit made before the first separator.
        prepare(edit, "ghbdtn");
        send(parent, edit, &[VK_SPACE]);
        pump(270);
        passed &= check(edit, "ghbdtn ");
        prepare(edit, "hellp");
        send(parent, edit, &[VK_SPACE]);
        passed &= check(edit, "hello ");
        send(parent, edit, &[VK_BACK]);
        send(parent, edit, &[VK_BACK]);
        passed &= check(edit, "hellp");
        for key in [VK_BACK, VK_BACK, VK_P, VK_SPACE] {
            send(parent, edit, &[key]);
            pump(25);
        }
        pump(210);
        passed &= check(edit, "help ");
        for _ in 0..2 {
            prepare(edit, "zunare");
            send(parent, edit, &[VK_X]);
            pump(150);
            for key in [VK_BACK, VK_T, VK_SPACE] {
                send(parent, edit, &[key]);
                pump(25);
            }
            pump(200);
            passed &= check(edit, "zunaret ");
        }
        assert!(fixture.local.join("FastKey/personal.dat").is_file());
        fixture.restart();
        println!("Restarted with isolated personal dictionary");
        for (src, want) in [
            ("ghbdtn", "ghbdtn "),
            ("hellp", "help "),
            ("Zunarex", "Zunaret "),
            ("ghbtn", "привет "),
        ] {
            prepare(edit, src);
            send(parent, edit, &[VK_SPACE]);
            pump(240);
            passed &= check(edit, want);
        }
        ActivateKeyboardLayout(ru, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)).unwrap();
        prepare(rich, "руддщ");
        send(parent, rich, &[VK_SPACE]);
        passed &= check(rich, "hello ");
        passed &= GetKeyboardLayout(0) == en;
        for (ctrl, word, expected) in [
            (rich, "Пример проверкка", "Пример проверка "),
            (edit, "computerr", "computer "),
            (edit, "ПРивет", "Привет "),
            (rich, "Привеn", "Привет "),
            (edit, "уведолмения", "уведомления "),
            (edit, "Я погладил свою кшку", "Я погладил свою кошку "),
            (rich, "Я съел свою кшку", "Я съел свою кашку "),
            (
                edit,
                "Пора изменить текущие нсатройи",
                "Пора изменить текущие настройки ",
            ),
            (
                rich,
                "Мы установили новое пиложеениие",
                "Мы установили новое приложение ",
            ),
            (edit, "незнаю", "не знаю "),
            (edit, "быстор", "быстро "),
            (rich, "omrninng", "morning "),
            (password, "првиет", "првиет "),
            (edit, "user@wrold.com", "user@wrold.com "),
        ] {
            prepare(ctrl, word);
            send(parent, ctrl, &[VK_SPACE]);
            pump(230);
            passed &= check(ctrl, expected);
        }
        // Even if two controls end in the same word, undo belongs to its original field.
        prepare(edit, "wrold");
        send(parent, edit, &[VK_SPACE]);
        passed &= check(edit, "world ");
        prepare(rich, "world ");
        send(parent, rich, &[VK_CONTROL, VK_MENU, VK_BACK]);
        pump(250);
        passed &= check(rich, "world ");

        // The native Backspace in a different control must only delete the space.
        prepare(edit, "wrold");
        send(parent, edit, &[VK_SPACE]);
        passed &= check(edit, "world ");
        prepare(rich, "world ");
        send(parent, rich, &[VK_BACK]);
        pump(170);
        passed &= check(rich, "world");
        prepare(edit, "wrold");
        send(parent, edit, &[VK_SPACE]);
        send(parent, edit, &[VK_A]);
        passed &= check(edit, "world a");
        send(parent, edit, &[VK_BACK]);
        pump(110);
        passed &= check(edit, "world ");
        prepare(edit, "ghbtn");
        send(parent, edit, &[VK_SPACE]);
        send(parent, edit, &[VK_R]);
        passed &= check(edit, "привет к");
        passed &= GetKeyboardLayout(0) == ru;
        ActivateKeyboardLayout(en, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)).unwrap();

        prepare(edit, "Првиет!");
        send(parent, edit, &[VK_SPACE]);
        passed &= check(edit, "Привет! ");
        send(parent, edit, &[VK_BACK]);
        pump(600);
        passed &= check(edit, "Привет!");
        send(parent, edit, &[VK_BACK]);
        pump(150);
        passed &= check(edit, "Привет");

        // A non-letter must invalidate an old proposal before any backspaces.
        prepare(edit, "wrold");
        send(parent, edit, &[VK_SPACE]);
        send(parent, edit, &[VK_1]);
        pump(200);
        passed &= check(edit, "wrold 1");

        let cycles = std::env::var("FASTKEY_TEST_CYCLES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_default();
        let mut waves = 0;
        for i in 0..cycles {
            let (field, bad, good) = match i % 4 {
                0 => (edit, "Првиет", "Привет "),
                1 => (rich, "wrold", "world "),
                2 => (edit, "computerr", "computer "),
                _ => (rich, "проверкка", "проверка "),
            };
            prepare(field, bad);
            send(parent, field, &[VK_SPACE]);
            let limit = Instant::now() + Duration::from_millis(650);
            while Instant::now() < limit && content(field) != good {
                pump(8);
            }
            assert_eq!(
                GetForegroundWindow(),
                parent,
                "lost foreground during cycle {i}"
            );
            assert_eq!(GetFocus(), field, "focus moved during cycle {i}");
            assert_eq!(content(field), good, "cycle {i}");
            // Give the editor time to publish the final range and start the overlay.
            pump(85);
            if let Ok(overlay) = FindWindowW(w!("STATIC"), w!("FastKey.Wave")) {
                waves += usize::from(IsWindowVisible(overlay).as_bool());
            }
        }
        println!("Completed {cycles} additional corrections, wave visible on {waves} checks");
        println!("FastKey PID {} at idle", fixture.app.id());
        pump(3200);
        assert!(FindWindowW(w!("STATIC"), w!("FastKey.Wave")).is_err());
        assert!(passed, "one or more typing checks failed");
    }
}
