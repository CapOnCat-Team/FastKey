//! Only corrections and explicit exceptions are persisted. No surrounding text.
use crate::correct::{self, Change, Language, Options};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::*,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
    },
    core::HSTRING,
};

pub type Shared = Arc<Mutex<Profile>>;
const CAPACITY: usize = 2048;
const MAX_FILE: u64 = 512 * 1024;

#[derive(Clone, Debug, PartialEq)]
enum Rule {
    Keep,
    Candidate(String),
    Replace(String),
}
#[derive(Default)]
struct Rules(VecDeque<(String, Rule)>);
impl Rules {
    fn lookup(&self, source: &str) -> Option<&Rule> {
        self.0.iter().rev().find(|r| r.0 == source).map(|r| &r.1)
    }
    fn put(&mut self, source: String, rule: Rule) {
        self.0.retain(|item| item.0 != source);
        if self.0.len() >= CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back((source, rule));
    }
}

pub struct Profile {
    rules: Rules,
    path: Option<PathBuf>,
    pub enabled: bool,
    pub error: bool,
    unreadable: bool,
}

fn transform(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        if protect {
            CryptProtectData(&source, None, None, None, None, flags, &mut out)
        } else {
            CryptUnprotectData(&source, None, None, None, None, flags, &mut out)
        }
        .map_err(io::Error::other)?;
        if out.pbData.is_null() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(result)
    }
}

fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let encrypted = transform(bytes, true)?;
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension("tmp");
    {
        let mut f = File::create(&temp)?;
        f.write_all(&encrypted)?;
        f.sync_all()?;
    }
    unsafe {
        MoveFileExW(
            &HSTRING::from(temp.as_os_str()),
            &HSTRING::from(path.as_os_str()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(io::Error::other)
    }
}

pub fn word(s: &str) -> bool {
    (3..=correct::MAX_WORD).contains(&s.chars().count())
        && s.chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, 'А'..='я' | 'ё' | 'Ё'))
}

fn source_allowed(s: &str) -> bool {
    word(s)
        || (s.chars().count() == 2 && s.chars().all(char::is_alphabetic))
        || ((3..=correct::MAX_WORD).contains(&s.chars().count())
            && s.chars().filter(char::is_ascii_alphabetic).count() >= 2
            && s.chars()
                .all(|c| c.is_ascii_alphabetic() || "[];',.`".contains(c)))
}

// Match the final token, preserving all of its punctuation on replacement.
pub fn last_token(context: &str) -> Option<(&str, &str, &str)> {
    let token = context
        .rsplit(|c: char| c.is_whitespace() || "(«“\"".contains(c))
        .next()?;
    let s = token.trim_end_matches(|c| correct::DELIMITERS.contains(c));
    if s.is_empty() || token.len() - s.len() > 6 || !source_allowed(s) {
        return None;
    }
    Some((
        &context[..context.len() - token.len()],
        s,
        &token[s.len()..],
    ))
}

fn decode(data: &[u8]) -> Option<(bool, Rules)> {
    let mut lines = std::str::from_utf8(data).ok()?.lines();
    let enabled = match lines.next()? {
        "FK1 on" => true,
        "FK1 off" => false,
        _ => return None,
    };
    let mut rules = Rules::default();
    for line in lines {
        let mut fields = line.split('\t');
        let (source, kind, target) = (fields.next()?, fields.next()?, fields.next()?);
        if fields.next().is_some()
            || !source_allowed(source)
            || source != source.to_lowercase()
            || rules.0.len() >= CAPACITY
        {
            return None;
        }
        let rule = match kind {
            "k" if target.is_empty() => Rule::Keep,
            "c" if word(target) && word(source) => Rule::Candidate(target.into()),
            "r" if word(target) && word(source) => Rule::Replace(target.into()),
            _ => return None,
        };
        rules.put(source.into(), rule);
    }
    Some((enabled, rules))
}

fn read(path: &Path) -> io::Result<(bool, Rules)> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((true, Rules::default())),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut data)?;
    if data.is_empty() || data.len() > MAX_FILE as usize {
        return Err(io::ErrorKind::InvalidData.into());
    }
    decode(&transform(&data, false)?).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

pub enum Decision {
    Standard,
    Leave,
    Use(Change),
}

impl Profile {
    pub fn open() -> Shared {
        let path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("FastKey").join("personal.dat"));
        Arc::new(Mutex::new(Self::load(path)))
    }
    fn load(path: Option<PathBuf>) -> Self {
        if let Some(ref p) = path
            && let Ok((enabled, rules)) = read(p)
        {
            Self {
                path,
                rules,
                enabled,
                error: false,
                unreadable: false,
            }
        } else {
            Self {
                path,
                rules: Rules::default(),
                enabled: false,
                error: true,
                unreadable: true,
            }
        }
    }
    fn persist(&mut self) {
        if self.unreadable {
            return;
        }
        let mut text = String::from(if self.enabled {
            "FK1 on\n"
        } else {
            "FK1 off\n"
        });
        for (src, r) in &self.rules.0 {
            let (kind, target) = match r {
                Rule::Keep => ("k", ""),
                Rule::Candidate(v) => ("c", v.as_str()),
                Rule::Replace(v) => ("r", v.as_str()),
            };
            text.push_str(&format!("{src}\t{kind}\t{target}\n"));
        }
        self.error = self
            .path
            .as_ref()
            .is_none_or(|p| save(p, text.as_bytes()).is_err());
    }
    pub fn count(&self) -> usize {
        self.rules.0.len()
    }
    pub fn toggle(&mut self) {
        if self.unreadable {
            return;
        }
        self.enabled = !self.enabled;
        self.persist();
    }
    pub fn clear(&mut self) {
        if self.unreadable {
            self.enabled = true;
        }
        self.unreadable = false;
        self.rules = Rules::default();
        self.persist();
    }
    pub fn reject(&mut self, source: &str) {
        if !self.enabled || !source_allowed(source) {
            return;
        }
        self.rules.put(source.to_lowercase(), Rule::Keep);
        self.persist();
    }

    pub fn observe(&mut self, source: &str, target: &str, strong: bool) {
        if !self.enabled || !word(source) || !word(target) {
            return;
        }
        let key = source.to_lowercase();
        let typed = target.to_lowercase();
        if key == typed {
            return;
        }
        if matches!(self.rules.lookup(&key), Some(Rule::Replace(s)) if s == target) {
            return;
        }
        let repeated =
            matches!(self.rules.lookup(&key),Some(Rule::Candidate(s)) if s.to_lowercase()==typed);
        let rule = if strong || repeated {
            Rule::Replace(target.into())
        } else {
            Rule::Candidate(target.into())
        };
        self.rules.put(key, rule);
        self.persist();
    }

    pub fn decide(&self, context: &str, key: char, opts: Options) -> Decision {
        if key != ' ' {
            return Decision::Leave;
        }
        if !self.enabled {
            return Decision::Standard;
        }
        let Some((_, src, suffix)) = context.strip_suffix(key).and_then(last_token) else {
            return Decision::Standard;
        };
        let lower = src.to_lowercase();
        match self.rules.lookup(&lower) {
            Some(Rule::Keep) => Decision::Leave,
            Some(Rule::Replace(target)) => {
                if src.chars().skip(1).any(char::is_uppercase)
                    && !src.chars().all(char::is_uppercase)
                {
                    return Decision::Leave;
                }
                let layout = src.is_ascii() != target.is_ascii();
                if (layout && !opts.layout) || (!layout && !opts.spelling) {
                    return Decision::Leave;
                }
                let lang = if target.is_ascii() {
                    Language::En
                } else {
                    Language::Ru
                };
                let after = correct::case_like(src, target.clone());
                Decision::Use(Change {
                    before: format!("{src}{suffix}{key}"),
                    after: format!("{after}{suffix}{key}"),
                    layout: (layout && opts.switch).then_some(lang),
                })
            }
            _ => Decision::Standard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_profile_round_trip_and_recovery() {
        let file = std::env::temp_dir().join(format!(
            "FastKey-profile-{}-{}.dat",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let load = || Profile::load(Some(file.clone()));
        let mut p = load();
        p.reject("ghbdtn");
        p.observe("клавишша", "клавиша", false);
        assert!(!p.error);
        assert!(!fs::read(&file).unwrap().windows(6).any(|s| s == b"ghbdtn"));
        let mut p = load();
        let opts = Options::default();
        assert!(matches!(p.decide("GHBDTN! ", ' ', opts), Decision::Leave));
        assert!(matches!(
            p.decide("клавишша ", ' ', opts),
            Decision::Standard
        ));
        p.observe("клавишша", "клавиша", false);
        let mut p = load();
        assert!(
            matches!(p.decide("Тут Клавишша, ",' ',opts),Decision::Use(c) if c.after=="Клавиша, ")
        );
        assert!(matches!(p.decide("клавишша!", '!', opts), Decision::Leave));
        p.toggle();
        assert!(!load().enabled);
        p.toggle();
        p.clear();
        assert_eq!(load().count(), 0);
        fs::write(&file, b"broken file").unwrap();
        let mut p = load();
        assert!(p.error);
        p.reject("ghbdtn");
        assert_eq!(fs::read(&file).unwrap(), b"broken file");
        fs::remove_file(file).unwrap();
    }
}
