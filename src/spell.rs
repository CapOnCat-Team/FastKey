use crate::correct::{Dictionary, Language};
use windows::Win32::Globalization::*;
use windows::Win32::System::Com::*;
use windows::core::{PCWSTR, PWSTR, Result, w};

pub struct Com;
impl Com {
    pub fn start() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub struct Spelling {
    ru: Option<ISpellChecker>,
    en: Option<ISpellChecker>,
}

impl Spelling {
    pub fn new() -> Self {
        unsafe {
            let factory: Option<ISpellCheckerFactory> =
                CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL).ok();
            let make = |name| factory.as_ref()?.CreateSpellChecker(name).ok();
            Self {
                ru: make(w!("ru-RU")),
                en: make(w!("en-US")).or_else(|| make(w!("en-GB"))),
            }
        }
    }

    fn checker(&self, lang: Language) -> Option<&ISpellChecker> {
        match lang {
            Language::Ru => self.ru.as_ref(),
            Language::En => self.en.as_ref(),
        }
    }

    pub fn supported(&self, lang: Language) -> bool {
        self.checker(lang).is_some()
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl Dictionary for Spelling {
    fn known(&self, lang: Language, word: &str) -> Option<bool> {
        let buffer = wide(word);
        unsafe {
            let errors = self.checker(lang)?.Check(PCWSTR(buffer.as_ptr())).ok()?;
            let mut first = None;
            errors.Next(&mut first).ok().ok()?;
            Some(first.is_none())
        }
    }
    fn suggestions(&self, lang: Language, word: &str) -> Vec<String> {
        let mut words = Vec::new();
        let Some(checker) = self.checker(lang) else {
            return words;
        };
        let buffer = wide(word);
        unsafe {
            let Ok(entries) = checker.Suggest(PCWSTR(buffer.as_ptr())) else {
                return words;
            };
            // A truncated list cannot prove that a suggestion is unique.
            for _ in 0..32 {
                let mut ptr = [PWSTR::null()];
                let mut count = 0;
                if entries.Next(&mut ptr, Some(&mut count)).is_err() {
                    return Vec::new();
                }
                if count == 0 || ptr[0].is_null() {
                    return words;
                }
                let suggestion = ptr[0].to_string();
                CoTaskMemFree(Some(ptr[0].0.cast()));
                if let Ok(s) = suggestion {
                    words.push(s);
                }
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::*;
    #[test]
    fn windows_dictionaries() {
        let _com = Com::start().unwrap();
        let db = Spelling::new();
        for (lang, words) in [
            (
                Ru,
                "привет првиет превет пирвет приветт руддщ проверкка здравтсвуйте погодаа",
            ),
            (
                En,
                "hello helo ghbdtn teh hlelo wrold langauge computerr windwos qwerty",
            ),
        ] {
            println!("{lang:?} available = {}", db.supported(lang));
            for word in words.split_whitespace() {
                println!(
                    "{word}: {:?} {:?}",
                    db.known(lang, word),
                    db.suggestions(lang, word)
                );
            }
            if db.supported(lang) {
                assert_eq!(
                    db.known(lang, words.split_whitespace().next().unwrap()),
                    Some(true)
                );
                assert_eq!(
                    db.known(lang, if lang == Ru { "руддщ" } else { "ghbdtn" }),
                    Some(false)
                );
            }
        }
    }
}
