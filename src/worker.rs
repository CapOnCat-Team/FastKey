use crate::{
    correct::{self, Change, Dictionary, Language, Options},
    desktop::{self, Field, Target},
    personal::{self, Decision, Profile, Shared},
    spell::{Com, Spelling},
    wave,
};
use std::{
    cell::{Cell, RefCell},
    hash::{BuildHasher, RandomState},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows::core::{Error, Result};

const UNDO_LIFETIME: Duration = Duration::from_secs(15);
const DOUBLE_BACK: Duration = Duration::from_millis(500);
// Only an already committed replacement can reserve the second key.
// No text or COM objects cross into the keyboard callback.
struct Armed {
    sequence: usize,
    window: usize,
    focus: usize,
    expires: Instant,
}
static ARMED: std::sync::Mutex<Option<Armed>> = std::sync::Mutex::new(None);

fn armed(sequence: usize) -> bool {
    let Ok(slot) = ARMED.try_lock() else {
        return false;
    };
    let Some(a) = slot.as_ref() else {
        return false;
    };
    if a.sequence != sequence || Instant::now() >= a.expires {
        return false;
    }
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetForegroundWindow().0 as usize == a.window
            && GetGUIThreadInfo(0, &mut info).is_ok()
            && info.hwndFocus.0 as usize == a.focus
    }
}
const MAX_DELAY: Duration = Duration::from_millis(450);
const FIELD_WAIT: Duration = Duration::from_millis(95);
// Sequence of the last key that was not a plain letter. A space can
// survive a short typing burst, but never a shortcut or cursor movement.
static BARRIER: AtomicUsize = AtomicUsize::new(0);
static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
enum Event {
    Finish,
    FirstBack,
    Backspace,
    Undo,
    Probe,
}

struct Request {
    window: usize,
    sequence: usize,
    when: Instant,
    event: Event,
    edit_from: Option<usize>,
    options: Options,
}
impl Request {
    fn following(&self) -> Option<usize> {
        let n = SEQUENCE.load(Ordering::Acquire).wrapping_sub(self.sequence);
        if self.when.elapsed() >= MAX_DELAY {
            return None;
        }
        if n == 0 {
            return Some(0);
        }
        (matches!(self.event, Event::Finish)
            && n <= 3
            && BARRIER.load(Ordering::Acquire) == self.sequence
            && self.when.elapsed() < Duration::from_millis(300))
        .then_some(n)
    }
    fn current(&self) -> bool {
        self.following().is_some()
    }
}

struct Undo {
    target: Target,
    element: IUIAutomationElement,
    change: Change,
    restore: Option<HKL>,
    prefix: u64,
    expires: Instant,
    sequence: usize,
}

// One ephemeral word. A short fingerprint of the preceding characters identifies
// the edit location without retaining the surrounding sentence.
struct Sample {
    element: IUIAutomationElement,
    target: Target,
    source: String,
    visible: String,
    restored: bool,
    prefix: u64,
    sequence: usize,
    expires: Instant,
}
struct Engine {
    tray: usize,
    profile: Shared,
    keys: RandomState,
    ui: desktop::Automation,
    db: Spelling,
    undo: Option<Undo>,
    sample: Option<Sample>,
}

impl Engine {
    fn run(&mut self, requests: Receiver<Request>) {
        loop {
            let now = Instant::now();
            if self.undo.as_ref().is_some_and(|u| u.expires <= now) {
                self.undo = None;
            }
            if self.sample.as_ref().is_some_and(|s| s.expires <= now) {
                self.sample = None;
            }
            let deadline = self
                .undo
                .iter()
                .map(|u| u.expires)
                .chain(self.sample.iter().map(|s| s.expires))
                .min();
            let job = if let Some(limit) = deadline {
                match requests.recv_timeout(limit.saturating_duration_since(now)) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                }
            } else {
                let Ok(r) = requests.recv() else { break };
                r
            };
            if job.current() {
                let last = self.undo.take();
                self.undo = self.process(job, last);
            } else if matches!(job.event, Event::FirstBack)
                && self.sample.as_ref().is_some_and(|s| !s.target.active())
            {
                self.sample = None;
            }
        }
    }

    fn prefix(&self, s: &str) -> u64 {
        self.keys
            .hash_one(s.chars().rev().take(10).collect::<String>())
    }
    fn remember(
        &mut self,
        job: &Request,
        target: Target,
        field: &Field,
        original: &str,
        visible: Option<&str>,
    ) {
        self.sample = None;
        if !self.profile.lock().unwrap().enabled && !matches!(job.event, Event::Backspace) {
            return;
        }
        let Some((prefix, source, _)) = personal::last_token(original) else {
            return;
        };
        let shown = visible.unwrap_or(source);
        if (!personal::word(source) || !personal::word(shown))
            && !matches!(job.event, Event::Backspace)
        {
            return;
        }
        self.sample = Some(Sample {
            element: field.element.clone(),
            target,
            source: source.into(),
            visible: shown.into(),
            restored: false,
            prefix: self.prefix(prefix),
            sequence: job.sequence,
            expires: Instant::now() + UNDO_LIFETIME,
        });
    }
    fn manual(&mut self, job: &Request, target: Target, field: &Field, typed: &str) -> bool {
        let Some(old) = self.sample.take() else {
            return false;
        };
        if job.edit_from != Some(old.sequence)
            || target != old.target
            || Instant::now() >= old.expires
            || !field.matches(&self.ui, &old.element)
        {
            return false;
        }
        let Some((prefix, word, _)) = personal::last_token(typed) else {
            return false;
        };
        if self.prefix(prefix) != old.prefix {
            return false;
        }
        if old.restored && old.visible == word {
            return true;
        }
        if !personal::word(word)
            || (!correct::related(&old.source, word) && !correct::related(&old.visible, word))
        {
            return false;
        }
        if old.visible == word {
            return false;
        }
        let source = old.source.to_lowercase();
        let lower = word.to_lowercase();
        let changed_by_us = old.restored || old.source != old.visible;
        let known = |s: &str| {
            self.db.known(
                if s.is_ascii() {
                    Language::En
                } else {
                    Language::Ru
                },
                s,
            )
        };
        let strong =
            changed_by_us || (known(&source) == Some(false) && known(&lower) == Some(true));
        if !job.current() || !target.active() {
            return false;
        }
        let mut profile = self.profile.lock().unwrap();
        if !profile.enabled {
            return false;
        }
        if source == lower {
            if changed_by_us {
                profile.reject(&old.source);
            }
        } else {
            // A capital at the start of a sentence is not a permanent preference.
            let value = if old.source.starts_with(char::is_uppercase)
                && word.starts_with(char::is_uppercase)
            {
                lower.as_str()
            } else {
                word
            };
            profile.observe(&old.source, value, strong);
        }
        true
    }

    // The low-level notification may arrive just before the editor commits
    // the space (or deletes it). Wait only while the UIA range is stale.
    fn read_ready(&self, job: &Request, target: Target, expected: &str) -> Option<(Field, usize)> {
        let mut retry = false;
        loop {
            let count = job.following()?;
            if !target.active() {
                return None;
            }
            if !desktop::busy()
                && let Some(field) = Field::read(&self.ui)
                && let Some((text, _)) = split_tail(&field.text, count)
                && text.ends_with(expected)
                && job.following() == Some(count)
            {
                return Some((field, count));
            }
            if job.when.elapsed() >= FIELD_WAIT || matches!(job.event, Event::Probe) {
                return None;
            }
            if retry {
                thread::sleep(Duration::from_millis(2));
            } else {
                // Yield once to let the focused process handle WM_CHAR. A
                // fixed sleep here delays every correction by a timer tick.
                thread::yield_now();
                retry = true;
            }
        }
    }

    fn process(&mut self, job: Request, last: Option<Undo>) -> Option<Undo> {
        let target = Target::foreground(job.window);
        // An edit in a different control cannot teach a rule about the
        // earlier word, even if focus is returned before the next space.
        if matches!(job.event, Event::FirstBack)
            && self.sample.as_ref().is_some_and(|s| {
                Some(s.target) != target
                    || s.sequence.wrapping_add(1) != job.sequence
                    || !desktop::focused(&self.ui, &s.element)
            })
        {
            self.sample = None;
        }
        let target = target?;
        if matches!(job.event, Event::FirstBack) {
            return last
                .filter(|u| u.target == target && u.sequence.wrapping_add(1) == job.sequence);
        }
        let old_layout = target.layout();
        let (field, mut change, switch) = match job.event {
            Event::FirstBack => unreachable!(),
            Event::Probe => {
                let (field, _) = self.read_ready(&job, target, "")?;
                self.remember(&job, target, &field, &field.text, None);
                return None;
            }
            Event::Finish => {
                let (field, count) = self.read_ready(&job, target, " ")?;
                let (context, _) = split_tail(&field.text, count)?;
                let typed = context.strip_suffix(' ')?;
                let manual = self.manual(&job, target, &field, typed);
                self.remember(&job, target, &field, typed, None);
                if manual {
                    return None;
                }
                let decision = self
                    .profile
                    .lock()
                    .unwrap()
                    .decide(context, ' ', job.options);
                let change = match decision {
                    Decision::Leave => return None,
                    Decision::Use(c) => c,
                    Decision::Standard => correct::propose(&self.db, context, ' ', job.options)?,
                };
                let layout = change
                    .layout
                    .and_then(|lang| desktop::installed(lang, old_layout));
                (field, change, layout)
            }
            Event::Undo | Event::Backspace => {
                let undo = last?;
                let steps = if matches!(job.event, Event::Backspace) {
                    2
                } else {
                    1
                };
                if undo.sequence.wrapping_add(steps) != job.sequence
                    || target != undo.target
                    || Instant::now() >= undo.expires
                {
                    return None;
                }
                let mut before = undo.change.after;
                let mut after = undo.change.before;
                if matches!(job.event, Event::Backspace) {
                    // Let the application handle the real Backspace. Only undo
                    // if it removed exactly the trailing space of our change.
                    if before.pop() != Some(' ') || after.pop() != Some(' ') {
                        return None;
                    }
                }
                let (field, _) = self.read_ready(&job, target, &before)?;
                if !field.matches(&self.ui, &undo.element)
                    || self.prefix(field.text.strip_suffix(&before)?) != undo.prefix
                {
                    return None;
                }
                (
                    field,
                    Change {
                        before,
                        after,
                        layout: None,
                    },
                    undo.restore,
                )
            }
        };
        // Re-read just before replacement. If typing continued, the same
        // completed word and its prefix must still be at the same position.
        let (context, _) = field.text.rsplit_once(&change.before)?;
        let prefix = self.prefix(context);
        let (tail, old) = loop {
            let (now, count) = self.read_ready(&job, target, &change.before)?;
            let (current, tail) = split_tail(&now.text, count)?;
            if self.prefix(current.strip_suffix(&change.before)?) != prefix
                || !now.matches(&self.ui, &field.element)
                || (count == 0 && now.text != field.text)
            {
                return None;
            }
            let old = if job.options.wave && count == 0 && matches!(job.event, Event::Finish) {
                now.word_bounds(&change.before)
                    .and_then(|r| wave::capture(job.window, r))
            } else {
                None
            };
            if job.following()? == count {
                break (tail.to_owned(), old);
            }
        };
        if !tail.is_empty() {
            change.before.push_str(&tail);
            if let Some(lang) = change.layout
                && switch.is_some()
            {
                change.after.push_str(&correct::continuation(&tail, lang));
            } else {
                change.after.push_str(&tail);
            }
        }
        let count = tail.chars().count();
        if !target.active()
            || target.layout() != old_layout
            || desktop::busy()
            || job.following() != Some(count)
        {
            return None;
        }
        if job.following() != Some(count) || !desktop::replace(&change.before, &change.after) {
            return None;
        }
        if count == 0 && matches!(job.event, Event::Finish) {
            *ARMED.lock().unwrap() = Some(Armed {
                sequence: job.sequence,
                window: job.window,
                focus: target.focus_id(),
                expires: Instant::now() + UNDO_LIFETIME,
            });
        }
        if let Some(snapshot) = old.as_ref()
            && job.following() == Some(0)
        {
            wave::begin(self.tray, job.window, snapshot);
        }
        let switched = switch.is_some_and(|layout| target.switch(layout));
        if count > 0 {
            return None;
        }
        let plain = |c| correct::DELIMITERS.contains(c);
        match job.event {
            Event::Undo | Event::Backspace => {
                let src = change.after.trim_end_matches(plain);
                if matches!(job.event, Event::Undo) {
                    self.profile.lock().unwrap().reject(src);
                }
                let restored = format!("{context}{}", change.after.trim_end());
                self.remember(&job, target, &field, &restored, None);
                if matches!(job.event, Event::Backspace)
                    && let Some(sample) = self.sample.as_mut()
                {
                    // EDIT_FROM refers to the sequence just before Backspace.
                    sample.sequence = job.sequence.wrapping_sub(2);
                    sample.restored = true;
                }
                return None;
            }
            Event::Finish => {
                self.remember(
                    &job,
                    target,
                    &field,
                    field.text.strip_suffix(' ')?,
                    Some(change.after.trim_end_matches(plain)),
                );
            }
            Event::Probe | Event::FirstBack => unreachable!(),
        }
        if job.options.wave {
            // Editors can publish their new range asynchronously, especially
            // in a browser process. The replacement itself has already happened.
            let until = Instant::now() + Duration::from_millis(170);
            while job.following() == Some(0) && target.active() && Instant::now() < until {
                if let Some(result) = Field::read(&self.ui)
                    && result.matches(&self.ui, &field.element)
                    && result.text.ends_with(&change.after)
                    && job.following() == Some(0)
                {
                    if let Some(rect) = result.word_bounds(&change.after) {
                        wave::request(self.tray, job.window, rect, old);
                    } else if old.is_none()
                        && let Some(rect) = target
                            .caret_bounds(change.after.chars().count() as i32)
                            .or_else(|| result.first_word_glint(&change.after))
                    {
                        wave::request(self.tray, job.window, rect, None);
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(3));
            }
        }
        Some(Undo {
            target,
            element: field.element,
            change,
            prefix,
            restore: switched.then_some(old_layout),
            expires: Instant::now() + UNDO_LIFETIME,
            sequence: job.sequence,
        })
    }
}

// Count only newly inserted letters. A digit, punctuation or a different
// number of characters is not a continuation of this space.
fn split_tail(text: &str, count: usize) -> Option<(&str, &str)> {
    if count == 0 {
        return Some((text, ""));
    }
    let (index, _) = text.char_indices().rev().nth(count - 1)?;
    let (main, tail) = text.split_at(index);
    tail.chars()
        .all(|c| c.is_ascii_alphabetic() || matches!(c, 'А'..='я' | 'ё' | 'Ё'))
        .then_some((main, tail))
}

struct Sender {
    tx: SyncSender<Request>,
    options: Options,
}

const PROBE_TIMER: usize = 28;
thread_local! {
    static SENDER:RefCell<Option<Sender>>=const{RefCell::new(None)};
    static FIRST_BACK:Cell<Option<(usize,Instant)>>=const{Cell::new(None)};
    static BACK_UP:Cell<bool>=const{Cell::new(false)};
    static EDIT_FROM:Cell<Option<usize>>=const{Cell::new(None)};
    static PROBE:Cell<Option<(usize,usize)>>=const{Cell::new(None)};
    static LEARNING:Cell<bool>=const{Cell::new(false)};
    static WINDOW:Cell<HWND>=const{Cell::new(HWND(std::ptr::null_mut()))};
}
fn queue(event: Event) -> bool {
    let edit_from = if matches!(event, Event::FirstBack | Event::Backspace) {
        None
    } else {
        EDIT_FROM.take()
    };
    SENDER.with_borrow(|sender| {
        if let Some(sender) = sender {
            return sender
                .tx
                .try_send(Request {
                    window: unsafe { GetForegroundWindow().0 as usize },
                    sequence: SEQUENCE.load(Ordering::Acquire),
                    when: Instant::now(),
                    event,
                    edit_from,
                    options: sender.options,
                })
                .is_ok();
        }
        false
    })
}
fn cancel_probe() {
    if PROBE.take().is_some() {
        unsafe {
            let _ = KillTimer(Some(WINDOW.get()), PROBE_TIMER);
        }
    }
}
unsafe extern "system" fn probe(_: HWND, _: u32, _: usize, _: u32) {
    let scheduled = PROBE.get();
    cancel_probe();
    if LEARNING.get()
        && EDIT_FROM.get().is_none()
        && scheduled
            == Some((SEQUENCE.load(Ordering::Acquire), unsafe {
                GetForegroundWindow().0 as usize
            }))
    {
        queue(Event::Probe);
    }
}
fn observe_key(key: &KBDLLHOOKSTRUCT) -> bool {
    let first = FIRST_BACK.take();
    let before = SEQUENCE.fetch_add(1, Ordering::AcqRel);
    cancel_probe();
    let shortcut = desktop::shortcut();
    let letter = (0x41..=0x5a).contains(&key.vkCode) && !shortcut;
    let space = key.vkCode == VK_SPACE.0 as u32;
    let back = key.vkCode == VK_BACK.0 as u32;
    if !letter {
        BARRIER.store(before.wrapping_add(1), Ordering::Release);
    }
    if space || back || matches!(key.vkCode, 0x0d | 0x25..=0x28 | 0x2e) {
        unsafe {
            let _ = PostMessageW(Some(WINDOW.get()), wave::CANCEL, WPARAM(0), LPARAM(0));
        }
    }
    if space && !shortcut {
        queue(Event::Finish);
    } else if back && !shortcut && !desktop::pressed(VK_SHIFT) {
        let released = BACK_UP.replace(false);
        if let Some((seq, at)) = first
            && released
            && before == seq.wrapping_add(1)
            && at.elapsed() <= DOUBLE_BACK
            && armed(seq)
            && queue(Event::Backspace)
        {
            return true;
        }
        if EDIT_FROM.get().is_none() {
            EDIT_FROM.set(Some(before));
            if armed(before) {
                FIRST_BACK.set(Some((before, Instant::now())));
            }
            queue(Event::FirstBack);
        }
    } else if letter || (!shortcut && matches!(key.vkCode, 0xBA..=0xBF | 0xC0 | 0xDB..=0xDE)) {
        // The text always comes from a verified editable field, never from key codes.
        if LEARNING.get() && EDIT_FROM.get().is_none() {
            unsafe {
                PROBE.set(Some((
                    before.wrapping_add(1),
                    GetForegroundWindow().0 as usize,
                )));
                SetTimer(Some(WINDOW.get()), PROBE_TIMER, 75, Some(probe));
            }
        }
    } else {
        EDIT_FROM.set(None);
    }
    false
}

// All UI Automation, disk and spelling work runs on the separate worker.
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let key = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if key.dwExtraInfo != desktop::OWN_INPUT && !matches!(key.vkCode, 0x10..=0x12 | 0xA0..=0xA5)
        {
            if matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP) && key.vkCode == VK_BACK.0 as u32 {
                BACK_UP.set(true);
            } else if matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) && observe_key(key) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

pub const UNDO_ID: i32 = 1;

pub struct Listener {
    pub profile: Shared,
    hook: Option<HHOOK>,
    pub dictionaries: [bool; 2],
    pub hotkey: bool,
    window: HWND,
}

impl Listener {
    pub fn start(window: HWND) -> Result<Self> {
        let tray = window.0 as usize;
        let shared = Profile::open();
        let profile = shared.clone();
        WINDOW.set(window);
        LEARNING.set(shared.lock().unwrap().enabled);
        let (tx, rx) = mpsc::sync_channel(3);
        let (ready, init) = mpsc::channel();
        thread::spawn(move || {
            let Ok(_com) = Com::start() else {
                return;
            };
            let Ok(ui) = desktop::automation() else {
                return;
            };
            let db = Spelling::new();
            let _ = ready.send([db.supported(Language::Ru), db.supported(Language::En)]);
            Engine {
                tray,
                profile,
                keys: RandomState::new(),
                sample: None,
                ui,
                db,
                undo: None,
            }
            .run(rx);
        });
        let dictionaries = init.recv().map_err(|_| Error::from_hresult(E_FAIL))?;
        SENDER.set(Some(Sender {
            tx,
            options: Options::default(),
        }));
        let mut listener = Self {
            profile: shared,
            hook: None,
            dictionaries,
            hotkey: false,
            window,
        };
        listener.resume()?;
        Ok(listener)
    }
    pub fn active(&self) -> bool {
        self.hook.is_some()
    }

    pub fn resume(&mut self) -> Result<()> {
        if self.active() {
            return Ok(());
        }
        unsafe {
            self.hook = Some(SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(on_key),
                Some(GetModuleHandleW(None)?.into()),
                0,
            )?);
            self.hotkey = RegisterHotKey(
                Some(self.window),
                UNDO_ID,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                VK_BACK.0 as u32,
            )
            .is_ok();
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        cancel_probe();
        EDIT_FROM.set(None);
        BARRIER.store(
            SEQUENCE.fetch_add(1, Ordering::AcqRel).wrapping_add(1),
            Ordering::Release,
        );
        if let Some(hook) = self.hook.take() {
            unsafe {
                let _ = UnhookWindowsHookEx(hook);
                if self.hotkey {
                    let _ = UnregisterHotKey(Some(self.window), UNDO_ID);
                }
            }
        }
    }

    pub fn undo(&self) {
        if self.active() && self.hotkey {
            queue(Event::Undo);
        }
    }
    pub fn configure(&self, options: Options) {
        cancel_probe();
        EDIT_FROM.set(None);
        LEARNING.set(self.profile.lock().unwrap().enabled);
        BARRIER.store(
            SEQUENCE.fetch_add(1, Ordering::AcqRel).wrapping_add(1),
            Ordering::Release,
        );
        SENDER.with_borrow_mut(|sender| {
            if let Some(s) = sender {
                s.options = options;
            }
        });
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.pause();
        SENDER.set(None);
    }
}
