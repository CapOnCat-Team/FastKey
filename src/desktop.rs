use windows::Win32::{
    Foundation::*,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows::core::Result;

use crate::correct::{CONTEXT, Language};

// Only this application's SendInput batches carry this marker.
pub const OWN_INPUT: usize = 0x464B_4559;

pub fn pressed(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

pub fn shortcut() -> bool {
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(pressed)
}

pub fn busy() -> bool {
    shortcut()
        || [VK_SHIFT, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .into_iter()
            .any(pressed)
}

pub struct Automation {
    ui: IUIAutomation,
    metadata: IUIAutomationCacheRequest,
}
impl std::ops::Deref for Automation {
    type Target = IUIAutomation;
    fn deref(&self) -> &Self::Target {
        &self.ui
    }
}
pub fn automation() -> Result<Automation> {
    unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        let metadata = ui.CreateCacheRequest()?;
        // Obtain only non-text properties in one cross-process request.
        for property in [
            UIA_IsPasswordPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_HasKeyboardFocusPropertyId,
            UIA_ControlTypePropertyId,
        ] {
            metadata.AddProperty(property)?;
        }
        Ok(Automation { ui, metadata })
    }
}
pub fn focused(ui: &IUIAutomation, element: &IUIAutomationElement) -> bool {
    unsafe {
        ui.GetFocusedElement()
            .and_then(|current| ui.CompareElements(&current, element))
            .is_ok_and(|same| same.as_bool())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Target {
    window: HWND,
    focus: HWND,
    thread: u32,
}

impl Target {
    pub fn foreground(window: usize) -> Option<Self> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() || hwnd.0 as usize != window {
                return None;
            }
            let thread = GetWindowThreadProcessId(hwnd, None);
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(thread, &mut info).ok()?;
            if info.hwndFocus.is_invalid() || (info.flags.0 & !GUI_CARETBLINKING.0) != 0 {
                return None;
            }
            let mut buf = [0; 128];
            let n = GetClassNameW(info.hwndFocus, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n as usize]).to_ascii_lowercase();
            if class.contains("edit")
                && (GetWindowLongW(info.hwndFocus, GWL_STYLE) & (ES_PASSWORD | ES_READONLY)) != 0
            {
                return None;
            }
            if class == "fastkey.trainer"
                || class.contains("consolewindow")
                || class.contains("cascadia_hosting")
            {
                return None;
            }
            let thread = GetWindowThreadProcessId(info.hwndFocus, None);
            if thread == 0 {
                return None;
            }
            Some(Self {
                window: hwnd,
                focus: info.hwndFocus,
                thread,
            })
        }
    }

    pub fn focus_id(self) -> usize {
        self.focus.0 as usize
    }
    pub fn active(self) -> bool {
        Self::foreground(self.window.0 as usize) == Some(self)
    }
    pub fn caret_bounds(self, length: i32) -> Option<RECT> {
        unsafe {
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(self.thread, &mut info).ok()?;
            if info.hwndCaret.is_invalid() || info.hwndFocus != self.focus {
                return None;
            }
            let c = info.rcCaret;
            let h = c.bottom.checked_sub(c.top)?;
            if !(6..=150).contains(&h) {
                return None;
            }
            let mut point = POINT {
                x: c.left,
                y: c.bottom,
            };
            if !windows::Win32::Graphics::Gdi::ClientToScreen(info.hwndCaret, &mut point).as_bool()
            {
                return None;
            }
            Some(RECT {
                left: point.x - h * length / 2,
                right: point.x,
                top: point.y - h,
                bottom: point.y,
            })
        }
    }
    pub fn layout(self) -> HKL {
        unsafe { GetKeyboardLayout(self.thread) }
    }

    pub fn switch(self, layout: HKL) -> bool {
        // Some controls handle the request themselves, others delegate it
        // to the top-level window. Check the focus thread after each attempt.
        for hwnd in [self.focus, self.window] {
            if !self.active() {
                return false;
            }
            if self.layout() == layout {
                return true;
            }
            unsafe {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_INPUTLANGCHANGEREQUEST,
                    WPARAM(0),
                    LPARAM(layout.0 as isize),
                );
            }
            for _ in 0..3 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                if self.layout() == layout {
                    return true;
                }
            }
        }
        false
    }
}

pub fn installed(language: Language, current: HKL) -> Option<HKL> {
    let code = match language {
        Language::Ru => 0x19,
        Language::En => 0x09,
    };
    if current.0 as usize & 0x3ff == code {
        return None;
    }
    let mut list = [HKL::default(); 64];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    list.into_iter()
        .take(count as usize)
        .filter(|hkl| (hkl.0 as usize & 0x3ff) == code)
        .max_by_key(|hkl| (hkl.0 as usize & 0xffff) == 0x0400 + code)
}

pub struct Field {
    pub element: IUIAutomationElement,
    pub text: String,
    range: IUIAutomationTextRange,
}

impl Field {
    pub fn read(ui: &Automation) -> Option<Self> {
        // Never request a text range before checking the provider's password flag.
        unsafe {
            let element = ui.GetFocusedElementBuildCache(&ui.metadata).ok()?;
            if element.CachedIsPassword().ok()?.as_bool()
                || !element.CachedIsEnabled().ok()?.as_bool()
                || !element.CachedHasKeyboardFocus().ok()?.as_bool()
            {
                return None;
            }
            let kind = element.CachedControlType().ok()?;
            let standard = [
                UIA_EditControlTypeId,
                UIA_DocumentControlTypeId,
                UIA_ComboBoxControlTypeId,
            ]
            .contains(&kind);
            if !standard
                && ![
                    UIA_GroupControlTypeId,
                    UIA_CustomControlTypeId,
                    UIA_PaneControlTypeId,
                ]
                .contains(&kind)
            {
                return None;
            }
            let value = element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok();
            if let Some(value) = &value
                && value.CurrentIsReadOnly().ok()?.as_bool()
            {
                return None;
            }
            let pattern = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let ranges = pattern.GetSelection().ok()?;
            if ranges.Length().ok()? != 1 {
                return None;
            }
            let range = ranges.GetElement(0).ok()?;
            let start = TextPatternRangeEndpoint_Start;
            let end = TextPatternRangeEndpoint_End;
            if range.CompareEndpoints(start, &range, end).ok()? != 0 {
                return None;
            }
            // Chromium exposes some contenteditable regions as groups. Require an
            // explicitly writable insertion point for those and other custom controls.
            let read_only = range
                .GetAttributeValue(UIA_IsReadOnlyAttributeId)
                .ok()
                .and_then(|v| bool::try_from(&v).ok());
            if read_only == Some(true) || (!standard && read_only != Some(false)) {
                return None;
            }
            range
                .MoveEndpointByUnit(start, TextUnit_Character, -CONTEXT)
                .ok()?;
            // Firefox can move past the start of an <input> into unrelated
            // page content. Clamp to the focused control before requesting text.
            let document = pattern.DocumentRange().ok()?;
            if range.CompareEndpoints(end, &document, start).ok()? < 0 {
                return None;
            }
            // Chromium can put ProseMirror's caret just beyond the final
            // text node. Accept this only for an empty structural gap.
            if range.CompareEndpoints(end, &document, end).ok()? > 0 {
                if kind != UIA_EditControlTypeId
                    || value.is_none()
                    || read_only != Some(false)
                    || element.CurrentFrameworkId().ok()? != "Chrome"
                    || !element
                        .CurrentClassName()
                        .ok()?
                        .to_string()
                        .split_ascii_whitespace()
                        .any(|s| s == "ProseMirror")
                {
                    return None;
                }
                let gap = document.Clone().ok()?;
                gap.MoveEndpointByRange(start, &document, end).ok()?;
                gap.MoveEndpointByRange(end, &range, end).ok()?;
                if !gap.GetText(1).ok()?.is_empty() {
                    return None;
                }
            }
            if range.CompareEndpoints(start, &document, start).ok()? < 0 {
                range.MoveEndpointByRange(start, &document, start).ok()?;
            }
            let chars = range.GetText(CONTEXT * 2 + 1).ok()?;
            if chars.len() > (CONTEXT * 2) as usize {
                return None;
            }
            let text = String::from_utf16(&chars).ok()?.replace('\u{a0}', " ");
            Some(Self {
                element,
                text,
                range,
            })
        }
    }

    // Work on a private range. No selection is changed in the editor.
    pub fn word_bounds(&self, token: &str) -> Option<RECT> {
        let length = token.chars().count() as i32;
        let word = token.trim_end_matches(|c| crate::correct::DELIMITERS.contains(c));
        let trailing = length - word.chars().count() as i32;
        use windows::Win32::System::{Ole::*, Variant::VT_R8};
        unsafe {
            let range = self.range.Clone().ok()?;
            let start = TextPatternRangeEndpoint_Start;
            let end = TextPatternRangeEndpoint_End;
            range.MoveEndpointByRange(start, &self.range, end).ok()?;
            if range
                .MoveEndpointByUnit(start, TextUnit_Character, -length)
                .ok()?
                != -length
            {
                return None;
            }
            range
                .MoveEndpointByUnit(end, TextUnit_Character, -trailing)
                .ok()?;
            let a = range.GetBoundingRectangles().ok()?;
            if a.is_null() {
                return None;
            }
            let result = (|| {
                if SafeArrayGetDim(a) != 1
                    || SafeArrayGetElemsize(a) != 8
                    || SafeArrayGetVartype(a).ok()? != VT_R8
                {
                    return None;
                }
                let first = SafeArrayGetLBound(a, 1).ok()?;
                let last = SafeArrayGetUBound(a, 1).ok()?;
                if last.checked_sub(first)? != 3 {
                    return None;
                }
                let mut v = [0f64; 4];
                for (i, d) in v.iter_mut().enumerate() {
                    let index = last - 3 + i as i32;
                    SafeArrayGetElement(a, &index, (d as *mut f64).cast()).ok()?;
                    if !d.is_finite() || d.abs() > 1e6 {
                        return None;
                    }
                }
                let [x, y, w, h] = v;
                if !(1.0..=2000.0).contains(&w) || !(5.0..=160.0).contains(&h) {
                    return None;
                }
                Some(RECT {
                    left: x.round() as i32,
                    top: y.round() as i32,
                    right: (x + w).round() as i32,
                    bottom: (y + h).round() as i32,
                })
            })();
            let _ = SafeArrayDestroy(a);
            let r = result?;
            let field = self.element.CurrentBoundingRectangle().ok()?;
            (r.left >= field.left
                && r.right <= field.right
                && r.top >= field.top
                && r.bottom <= field.bottom)
                .then_some(r)
        }
    }

    pub fn matches(&self, ui: &IUIAutomation, element: &IUIAutomationElement) -> bool {
        unsafe {
            ui.CompareElements(&self.element, element)
                .is_ok_and(|v| v.as_bool())
        }
    }

    // Some Firefox input fields return no rectangles when the range starts
    // at character zero. This last resort is only for a translucent glint.
    // Never use an estimated rectangle to capture pixels.
    pub fn first_word_glint(&self, token: &str) -> Option<RECT> {
        if self.text != token
            || unsafe { self.element.CachedControlType().ok()? } != UIA_EditControlTypeId
        {
            return None;
        }
        let r = unsafe { self.element.CurrentBoundingRectangle().ok()? };
        let h = r.bottom.checked_sub(r.top)?;
        let width = r.right.checked_sub(r.left)?;
        if !(12..=80).contains(&h) || width < 24 {
            return None;
        }
        let n = token.trim_end().chars().count() as i32;
        let inset = (h / 7).min(10);
        Some(RECT {
            left: r.left + inset,
            top: r.top + inset,
            right: r.left + (inset + n * h / 3).min(width - inset),
            bottom: r.bottom - inset,
        })
    }
}

fn key_pair(out: &mut Vec<INPUT>, key: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) {
    for dw_flags in [flags, flags | KEYEVENTF_KEYUP] {
        let ki = KEYBDINPUT {
            wVk: key,
            wScan: unit,
            dwFlags: dw_flags,
            dwExtraInfo: OWN_INPUT,
            ..Default::default()
        };
        out.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki },
        });
    }
}

pub fn replace(before: &str, after: &str) -> bool {
    // Leave the common prefix in the editor. In a long word with a
    // typo near its end this saves nearly all synthetic input events.
    let prefix: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let (before, after) = (&before[prefix..], &after[prefix..]);
    let mut batch = Vec::with_capacity((before.len() + after.len()) * 2);
    for _ in before.chars() {
        key_pair(&mut batch, VK_BACK, 0, KEYBD_EVENT_FLAGS(0));
    }
    for unit in after.encode_utf16() {
        key_pair(&mut batch, VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE);
    }
    unsafe { SendInput(&batch, size_of::<INPUT>() as i32) == batch.len() as u32 }
}
