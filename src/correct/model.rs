//! Read-only compact unigram and bigram model. No startup parsing or heap index.
use super::{Dictionary, Language, MAX_WORD};

pub(super) struct Model {
    lang: Language,
    alphabet: &'static str,
    offsets: &'static [u8],
    words: &'static [u8],
    pairs: &'static [u8],
}

fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

enum KeyMatch {
    Unique(String),
    Ambiguous,
    Other,
}

// The last four tokens in the current sentence, newest first.
// Keep unknown slots so the words on either side cannot form a false trigram.
struct Context {
    ids: [Option<usize>; 4],
    infinitive: bool,
    accusative_feminine: bool,
    phrases: Vec<(&'static str, i32)>,
}
impl Context {
    fn new(model: &Model, sentence: &str) -> Self {
        let mut words = sentence.split_whitespace().rev();
        let recent: [&str; 4] = std::array::from_fn(|_| {
            words
                .next()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_alphabetic())
        });
        let mut phrases = Vec::new();
        if model.lang == Language::Ru && !recent[0].is_empty() {
            for row in include_str!("../../model/phrases.txt").lines() {
                let mut terms = row.split_ascii_whitespace();
                let Some(target) = terms.next_back() else {
                    continue;
                };
                if let Some(i) = recent.iter().position(|w| terms.clone().any(|v| v == *w)) {
                    phrases.push((target, 46 - 4 * i as i32));
                }
            }
        }
        Self {
            ids: recent.map(|w| model.id(w)),
            infinitive: model.lang == Language::Ru
                && recent.iter().take(3).any(|&w| {
                    matches!(
                        w,
                        "хочу"
                            | "хотим"
                            | "хочет"
                            | "хотел"
                            | "хотела"
                            | "нужно"
                            | "надо"
                            | "можно"
                            | "могу"
                            | "хотите"
                            | "решил"
                            | "решила"
                            | "должен"
                            | "должна"
                            | "должны"
                            | "собираюсь"
                    )
                }),
            accusative_feminine: model.lang == Language::Ru
                && (matches!(recent[0], "эту" | "мою" | "нашу" | "вашу" | "одну" | "свою")
                    || recent[0].ends_with("ую")),
            phrases,
        }
    }
    fn lookup(a: usize, b: Option<usize>, c: usize) -> i32 {
        let data = include_bytes!("../../model/context.bin");
        let key = ((a as u64 + 1) << 32) | (b.map_or(0, |v| v as u64 + 1) << 16) | (c as u64 + 1);
        let (mut lo, mut hi) = (0, data.len() / 7);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let row = &data[7 * mid..];
            let entry = u64::from_be_bytes([0, 0, row[0], row[1], row[2], row[3], row[4], row[5]]);
            match entry.cmp(&key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return row[6] as i32,
            }
        }
        0
    }
    fn phrase(&self, word: &str) -> i32 {
        self.phrases
            .iter()
            .filter(|(w, _)| *w == word)
            .map(|p| p.1)
            .max()
            .unwrap_or(0)
    }
    // Weak agreement cues only rank alternatives. They cannot introduce
    // a word or count as an attested phrase on their own.
    fn grammar(&self, word: &str) -> i32 {
        if self.infinitive
            && (word.ends_with("ть") || word.ends_with("ться") || word.ends_with("ти"))
        {
            14
        } else if self.accusative_feminine && word.ends_with(['у', 'ю']) {
            10
        } else {
            0
        }
    }
    fn score(&self, model: &Model, id: usize) -> i32 {
        let adjacent = self.ids[0].map_or(0, |a| model.pair(a, id));
        if model.lang != Language::Ru {
            return adjacent;
        }
        let triple = match (self.ids[1], self.ids[0]) {
            (Some(a), Some(b)) => Self::lookup(a, Some(b), id),
            _ => 0,
        };
        let distant = self.ids[1..]
            .iter()
            .flatten()
            .map(|&a| Self::lookup(a, None, id))
            .max()
            .unwrap_or(0);
        let phrase = if self.phrases.is_empty() {
            0
        } else {
            self.phrase(&model.decode(model.at(id)))
        };
        let signal = if triple > 0 {
            triple + 20
        } else if distant >= 19 {
            distant / 2
        } else {
            0
        };
        (adjacent + signal).max(phrase)
    }
}

impl Model {
    pub fn new(lang: Language) -> Self {
        let (data, alphabet): (&[u8], &str) = match lang {
            Language::Ru => (
                include_bytes!("../../model/ru.bin"),
                "абвгдеёжзийклмнопрстуфхцчшщъыьэюя",
            ),
            Language::En => (
                include_bytes!("../../model/en.bin"),
                "abcdefghijklmnopqrstuvwxyz",
            ),
        };
        let (offsets, tail) = data[8..].split_at(number(data) * 4);
        let (words, pairs) = tail.split_at(number(&data[4..]));
        Self {
            lang,
            alphabet,
            offsets,
            words,
            pairs,
        }
    }

    fn count(&self) -> usize {
        self.offsets.len() / 4
    }

    fn encode(&self, word: &str) -> Option<Vec<u8>> {
        word.chars()
            .map(|c| {
                self.alphabet
                    .chars()
                    .position(|v| v == c)
                    .map(|p| p as u8 + 1)
            })
            .collect()
    }
    fn decode(&self, word: &[u8]) -> String {
        word.iter()
            .map(|&code| self.alphabet.chars().nth(code as usize - 1).unwrap())
            .collect()
    }
    fn at(&self, id: usize) -> &[u8] {
        let idx = &self.offsets[id * 4..];
        let first = number(idx) & 0x00ff_ffff;
        let end = if idx.len() > 4 {
            number(&idx[4..]) & 0x00ff_ffff
        } else {
            self.words.len()
        };
        &self.words[first..end]
    }
    fn freq(&self, id: usize) -> i32 {
        self.offsets[id * 4 + 3] as i32
    }
    fn find(&self, key: &[u8]) -> Option<usize> {
        let (mut l, mut r) = (0, self.count());
        while l < r {
            let m = (l + r) / 2;
            match self.at(m).cmp(key) {
                std::cmp::Ordering::Less => l = m + 1,
                std::cmp::Ordering::Greater => r = m,
                std::cmp::Ordering::Equal => return Some(m),
            }
        }
        None
    }
    fn id(&self, s: &str) -> Option<usize> {
        self.find(&self.encode(s)?)
    }
    pub fn frequency(&self, s: &str) -> i32 {
        self.id(s).map_or(0, |i| self.freq(i))
    }

    pub(super) fn technical(&self, word: &str, swapped: bool) -> Option<&'static str> {
        let n = word.chars().count();
        if self.lang != Language::Ru || !(6..=21).contains(&n) || self.frequency(word) > 0 {
            return None;
        }
        let input = self.encode(word)?;
        let keys = Keyboard::new(self.alphabet, self.lang);
        let mut best = i32::MAX;
        let mut second = i32::MAX;
        let mut result = None;
        // Encode once on first use, outside the per-keystroke candidate loop.
        type Entry = (&'static str, Vec<u8>);
        static TERMS: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
        let terms = TERMS.get_or_init(|| {
            super::TECH
                .split_ascii_whitespace()
                .chain(super::TERMS_RU.split_ascii_whitespace())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter_map(|term| self.encode(term).map(|codes| (term, codes)))
                .collect()
        });
        for &(term, ref candidate) in terms {
            let m = candidate.len();
            let limit = match n.min(m) {
                10.. if !swapped => 3,
                8.. => 2,
                _ => 1,
            };
            if n.abs_diff(m) > limit {
                continue;
            }

            let Some(cost) = distance(&input, candidate, &keys, limit) else {
                continue;
            };
            // Outside the specialist vocabulary only handle two omissions.
            // Leave substitutions and repeated letters to the general model.
            if !super::tech(term)
                && !(m >= 9
                    && n + 2 == m
                    && cost <= 2 * STEP + 40
                    && input.last() == candidate.last())
            {
                continue;
            }
            // Require a shared stem for multiple edits, and preserve case endings
            // when several forms of the same word are equally close.
            if cost >= 2 * STEP
                && input[..2] != candidate[..2]
                && !(input[0] == candidate[0]
                    && input.last() == candidate.last()
                    && cost <= 2 * STEP + 40
                    && m >= 9
                    && n + 2 == m)
            {
                continue;
            }
            if cost >= 3 * STEP && (cost > 3 * STEP + 72 || input.last() != candidate.last()) {
                continue;
            }
            let penalty = if input.last() == candidate.last() {
                0
            } else {
                45
            };
            let score = cost + penalty;
            if score < best {
                second = best;
                best = score;
                result = Some(term);
            } else {
                second = second.min(score);
            }
        }
        result.filter(|_| second - best >= 18)
    }

    pub fn near_word(&self, a: &str, b: &str) -> bool {
        let (Some(a), Some(b)) = (self.encode(a), self.encode(b)) else {
            return false;
        };
        let limit = if self.lang == Language::Ru && a.len() >= 9 && b.len() >= 10 {
            3
        } else if a.len().min(b.len()) >= 5 {
            2
        } else {
            1
        };
        distance(&a, &b, &Keyboard::new(self.alphabet, self.lang), limit).is_some()
    }

    fn pair(&self, a: usize, b: usize) -> i32 {
        let key = (a << 16) | b;
        let (mut l, mut r) = (0, self.pairs.len() / 5);
        while l < r {
            let m = (l + r) / 2;
            let edge = &self.pairs[m * 5..];
            match number(edge).cmp(&key) {
                std::cmp::Ordering::Less => l = m + 1,
                std::cmp::Ordering::Greater => r = m,
                std::cmp::Ordering::Equal => return edge[4] as i32,
            }
        }
        0
    }

    // Only split a run-on word when exactly one frequent pair explains it.
    fn split(&self, input: &[u8]) -> Option<String> {
        if input.len() < 7 {
            return None;
        }
        let mut found = None;
        for i in 2..input.len() - 1 {
            let (left, right) = input.split_at(i);
            if let (Some(a), Some(b)) = (self.find(left), self.find(right))
                && self.pair(a, b) >= 24
            {
                if found.is_some() {
                    return None;
                }
                found = Some(format!("{} {}", self.decode(left), self.decode(right)));
            }
        }
        found
    }

    // Search the compact dictionary for the inverse of one missed or
    // repeated key. The same candidate can arise at adjacent positions.
    fn russian_keys(&self, input: &[u8], ctx: &Context, db: &impl Dictionary) -> KeyMatch {
        if self.lang != Language::Ru || input.len() < 4 {
            return KeyMatch::Other;
        }
        let mut variants = Vec::new();
        let mut probe = input.to_vec();
        let mut add = |bytes: &[u8], repeated: bool| {
            if let Some(id) = self.find(bytes) {
                let context = ctx.score(self, id);
                let score = self.freq(id) + context.min(45) + if repeated { 18 } else { 0 };
                variants.push((score, id, repeated));
            }
        };
        for i in 0..=input.len() {
            if i > 0 && input.get(i) == input.get(i - 1) {
                probe.remove(i);
                add(&probe, true);
                probe.insert(i, input[i]);
            }
            if input.len() < MAX_WORD {
                probe.insert(i, 0);
                for k in 1..=33 {
                    probe[i] = k;
                    add(&probe, false);
                }
                probe.remove(i);
            }
        }
        variants.sort_unstable();
        variants.dedup();
        let Some((score, id, repeated)) = variants.pop() else {
            return KeyMatch::Other;
        };
        // A doubled vowel can also be the result of missing a consonant.
        // Do not guess if both readings are frequent and context is silent.
        if variants
            .iter()
            .any(|&(other, _, dup)| dup != repeated && other >= 80 && (score - other) < 34)
        {
            return KeyMatch::Ambiguous;
        }
        if !repeated {
            let bytes = self.at(id);
            if bytes.get(1..) == Some(input) && input.len() <= 5 && score < 91 {
                return KeyMatch::Other;
            }
            // Let the general model weigh a plausible adjacent transposition.
            for i in 1..input.len() {
                probe.swap(i - 1, i);
                let alternative = self.find(&probe).is_some_and(|j| self.freq(j) >= 65);
                probe.swap(i - 1, i);
                if alternative {
                    return KeyMatch::Other;
                }
            }
        }
        let margin = score - variants.last().map_or(0, |x| x.0);
        let short = input.len() == 4;
        if score < (if short { 85 } else { 58 }) || margin < (if short { 27 } else { 18 }) {
            return KeyMatch::Other;
        }
        let result = self.decode(self.at(id));
        if db.known(Language::Ru, &result) == Some(false)
            || (!repeated && self.frequency(&result) < 48)
        {
            return KeyMatch::Other;
        }
        KeyMatch::Unique(result)
    }

    pub fn suggest(&self, db: &impl Dictionary, s: &str, previous: &str) -> Option<String> {
        let input = self.encode(s)?;
        let n = input.len();
        if !(4..=MAX_WORD).contains(&n) {
            return None;
        }
        let ctx = Context::new(self, previous);
        // A wrong final vowel can hide two more edits in the stem.
        // Require independent evidence from the governing word and ending.
        if ctx.accusative_feminine && n >= 7 && s.ends_with(['а', 'я']) {
            let keys = Keyboard::new(self.alphabet, self.lang);
            let mut candidates = ctx.phrases.iter().filter_map(|&(target, strength)| {
                if strength < 36 || !target.ends_with(['у', 'ю']) || target.chars().count() < 8 {
                    return None;
                }
                let word = self.encode(target)?;
                let cost = distance(&input[..n - 1], &word[..word.len() - 1], &keys, 2)?;
                (cost % STEP <= 24 && s.chars().next() == target.chars().next()).then_some(target)
            });
            if let Some(first) = candidates.next()
                && candidates.all(|w| w == first)
            {
                return Some(first.to_owned());
            }
        }
        match self.russian_keys(&input, &ctx, db) {
            KeyMatch::Unique(word) => return Some(word),
            KeyMatch::Ambiguous => return None,
            KeyMatch::Other => {}
        }
        let russian = self.lang == Language::Ru;
        let limit = if russian && n >= 9 {
            3
        } else if n >= 6 || (russian && n == 5) {
            2
        } else {
            1
        };
        let keypad = Keyboard::new(self.alphabet, self.lang);
        let mut best: Option<Candidate> = None;
        let mut runner = i32::MIN / 2;
        let mut consider = |candidate: Candidate| {
            if best.as_ref().is_none_or(|b| candidate.score > b.score) {
                if let Some(old) = best.replace(candidate) {
                    runner = old.score;
                }
            } else {
                runner = runner.max(candidate.score);
            }
        };
        let suggested = db.suggestions(self.lang, s);
        let mut other = Vec::new();
        let mut system = Vec::new();
        // Include offline terminology in the same ranking, never twice.
        let mut terms = Vec::new();
        if russian && n >= 6 {
            for word in super::TERMS_RU.split_ascii_whitespace() {
                if word.chars().count().abs_diff(n) <= limit
                    && let Some(bytes) = self.encode(word)
                    && self.find(&bytes).is_none()
                {
                    terms.push(bytes);
                }
            }
        }
        for &(term, _) in &ctx.phrases {
            if let Some(bytes) = self.encode(term)
                && self.find(&bytes).is_none()
                && !terms.contains(&bytes)
            {
                terms.push(bytes);
            }
        }
        for word in &suggested {
            let word = word.to_lowercase();
            let Some(bytes) = self.encode(&word) else {
                continue;
            };
            if bytes.len() > MAX_WORD || bytes.len() < 3 {
                continue;
            }
            if let Some(i) = self.find(&bytes) {
                system.push(i);
            } else if !other.contains(&bytes) {
                other.push(bytes);
            }
        }

        // Scan only plausible lengths. Early termination and a narrow DP band keep the
        // working set small even for two independent typing errors.
        let mask = input.iter().fold(0u64, |m, &k| m | (1u64 << k));
        for id in 0..self.count() {
            let word = self.at(id);
            if word.len() < 3 || word.len().abs_diff(n) > limit {
                continue;
            }
            let extras = word
                .iter()
                .filter(|&&c| mask & (1u64 << c) == 0)
                .take(limit + 1)
                .count();
            if extras > limit {
                continue;
            }
            if let Some(cost) = distance(&input, word, &keypad, limit) {
                let context = ctx.score(self, id);
                let provider = system.contains(&id);
                let freq = self.freq(id);
                let bonus = if context > 0 { 18 + context.min(42) } else { 0 };
                // A duplicated letter plus a transposition has a distinctive
                // signature. Compare it to rare one-edit words before committing.
                let extra = match cost {
                    c if c < 2 * STEP => 0,
                    c if c >= 3 * STEP => 110,
                    c if c % STEP <= 9 && freq >= 70 => 25,
                    _ => 65,
                };
                // Preserve the final letter when several Russian inflections
                // compete for a damaged stem.
                let ending = if russian && cost >= 2 * STEP && input.last() == word.last() {
                    12
                } else {
                    0
                };
                let decoded = self.decode(word);
                let score = freq / 2
                    + bonus
                    + ending
                    + ctx.grammar(&decoded)
                    + if provider { 12 } else { 0 }
                    - cost % STEP
                    - extra;
                consider(Candidate {
                    word: decoded,
                    score,
                    cost,
                    provider,
                    context,
                    freq,
                });
            }
        }
        for term in &terms {
            if !other.contains(term) {
                other.push(term.clone());
            }
        }
        for word in other {
            if let Some(cost) = distance(&input, &word, &keypad, limit) {
                let term = terms.contains(&word);
                let decoded = self.decode(&word);
                let provider = !term || suggested.iter().any(|s| s.to_lowercase() == decoded);
                let ending = if russian && cost >= 2 * STEP && input.last() == word.last() {
                    12
                } else {
                    0
                };
                let context = ctx.phrase(&decoded);
                let score = 33
                    + ending
                    + ctx.grammar(&decoded)
                    + if context > 0 { 18 + context.min(42) } else { 0 }
                    - cost % STEP
                    - match cost / STEP {
                        1 => 0,
                        2 => 65,
                        _ => 110,
                    };
                consider(Candidate {
                    word: decoded,
                    score,
                    cost,
                    provider,
                    context,
                    freq: if term { 66 } else { 0 },
                });
            }
        }
        let split = self.split(&input);
        let Some(top) = best else { return split };
        let penalty = top.cost % STEP;
        let two = top.cost >= STEP * 2;
        if split.is_some() && two {
            return split;
        }
        let margin = top.score - runner;
        if russian && two {
            let length = top.word.chars().count();
            let trusted = top.freq >= 52 || top.provider;
            // With short input, only accept two edits for a frequent
            // mechanical explanation with no credible close rival.
            if n == 5 {
                return (trusted
                    && top.freq >= 80
                    && length >= 6
                    && margin >= 24
                    && (penalty <= 24 || (penalty == 40 && length == 7)))
                    .then_some(top.word);
            }
            // Two omissions leave the rest of the word in order. With a
            // third, repeated key, removing it restores the same pattern.
            if top.provider
                && top.freq >= 80
                && penalty == 40
                && length >= 8
                && margin >= 10
                && s.chars().next() == top.word.chars().next()
                && s.chars().next_back() == top.word.chars().next_back()
                && (length == n + 2
                    || (length == n + 1
                        && length >= 10
                        && top.cost >= 3 * STEP
                        && input.windows(2).any(|p| p[0] == p[1])))
            {
                return Some(top.word);
            }
            if trusted
                && top.context >= 30
                && margin >= 22
                && length >= 6
                && penalty <= 48
                && (top.cost < 3 * STEP || length >= 9 && n >= 9)
            {
                return Some(top.word);
            }
            // For a third edit require a long word and a strong mechanical
            // signal, with a larger margin over competing inflections.
            if top.cost >= 3 * STEP {
                return (length >= 10
                    && trusted
                    && margin
                        >= if top.provider && top.freq >= 75 && penalty <= 24 {
                            10
                        } else {
                            20
                        }
                    && penalty <= 44
                    && (penalty <= 29
                        || length.abs_diff(n) <= 1 && input.windows(2).any(|p| p[0] == p[1])))
                .then_some(top.word);
            }
            if trusted
                && length >= 7
                && n >= 6
                && margin
                    >= if top.provider && top.freq >= 64 && penalty <= 24 && length >= 8 {
                        10
                    } else {
                        16
                    }
                && (penalty <= 25 || (penalty == 40 && length == n + 2 && n >= 6))
            {
                return Some(top.word);
            }
        }
        // A short word with a single substitution may instead have a
        // transposed pair and one omitted letter. Abstain on conflicting evidence.
        if russian && !two && n <= 5 && matches!(penalty, 12 | 34) && top.context == 0 {
            let mut probe = input.clone();
            for i in 1..n {
                if input[i - 1] == input[i] {
                    continue;
                }
                probe.swap(i - 1, i);
                for pos in 0..=n {
                    probe.insert(pos, 0);
                    for key in 1..=33 {
                        probe[pos] = key;
                        if self
                            .find(&probe)
                            .is_some_and(|id| self.freq(id) >= 90 && self.freq(id) >= top.freq)
                        {
                            return None;
                        }
                    }
                    probe.remove(pos);
                }
                probe.swap(i - 1, i);
            }
        }
        if russian && !two && n <= 5 && penalty == 34 && top.context == 0 && top.freq < 90 {
            return None;
        }
        // A provider match plus a large frequency and a specific mechanical
        // error are independent evidence. Missing letters are harder to
        // distinguish, especially in four-letter words, so require a wider lead.
        if top.provider && !two && top.word.chars().count() >= 5 {
            let duplicate = penalty == 0 && n >= 5 && input[1..].windows(2).any(|p| p[0] == p[1]);
            let swap = penalty == 4 && n >= 5;
            if ((duplicate || swap) && top.freq >= 76 && margin >= 10)
                || (penalty == 20 && top.freq >= 88 && margin >= if n == 4 { 24 } else { 15 })
                || (penalty == 12 && n >= 8 && top.freq >= 45 && margin >= 15)
            {
                return Some(top.word);
            }
        }
        if two {
            // Require mechanical evidence and a clear lead for a two-edit change.
            if n >= 8 && top.provider && penalty <= 9 && margin >= 24 {
                return Some(top.word);
            }
            if (n == 6 && (penalty > 9 || top.freq < 70))
                || top.freq < 52
                || penalty > 40
                || margin < 24
                || (penalty > 24 && top.context == 0 && !top.provider)
            {
                return None;
            }
        } else {
            if n == 4
                && (top.freq < 60
                    || ((penalty > 8 || top.word.chars().count() < 4) && top.context == 0))
            {
                return None;
            }
            if !top.provider && top.context == 0 && (top.freq < 55 || penalty > 22) {
                return None;
            }
            if margin
                < if top.context > 0 {
                    13
                } else if penalty <= 6 {
                    16
                } else {
                    23
                }
            {
                return None;
            }
        }
        Some(top.word)
    }
}

struct Candidate {
    word: String,
    score: i32,
    cost: i32,
    provider: bool,
    context: i32,
    freq: i32,
}

struct Keyboard([(i32, i32); 34]);
impl Keyboard {
    fn new(alphabet: &str, lang: Language) -> Self {
        let rows = match lang {
            Language::En => ["qwertyuiop", "asdfghjkl", "zxcvbnm"],
            Language::Ru => ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"],
        };
        let mut map = [(-3, -1); 34];
        for (r, row) in rows.iter().enumerate() {
            for (col, c) in row.chars().enumerate() {
                let id = alphabet.chars().position(|v| v == c).unwrap() + 1;
                map[id] = (4 * col as i32 + [0, 1, 3][r], r as i32);
            }
        }
        Self(map)
    }
    fn near(&self, a: u8, b: u8) -> bool {
        let (x, y) = self.0[a as usize];
        let (u, v) = self.0[b as usize];
        (x - u).abs() <= 4 && (y - v).abs() <= 1
    }
}

// One large step per edit, with small tie breakers for keyboard proximity,
// duplicated letters and adjacent transpositions (optimal string alignment).
const STEP: i32 = 1024;
fn distance(a: &[u8], b: &[u8], keys: &Keyboard, limit: usize) -> Option<i32> {
    let n = a.len();
    let m = b.len();
    if n.abs_diff(m) > limit || n > MAX_WORD || m > MAX_WORD {
        return None;
    }
    let inf = STEP * 8;
    let bound = (limit as i32 + 1) * STEP;
    let mut rows = [[inf; MAX_WORD + 1]; 3];
    for (j, initial) in rows[0].iter_mut().enumerate().take(m.min(limit) + 1) {
        *initial = j as i32 * (STEP + 20);
    }
    for i in 1..=n {
        let (curr, prev, older) = (i % 3, (i + 2) % 3, (i + 1) % 3);
        let lo = i.saturating_sub(limit).max(1);
        let hi = (i + limit).min(m);
        rows[curr][lo - 1] = if i <= limit {
            i as i32 * (STEP + 25)
        } else {
            inf
        };
        let mut min = rows[curr][lo - 1];
        let deletion = if i >= 2 && a[i - 1] == a[i - 2] {
            STEP
        } else {
            STEP + 25
        };
        for j in lo..=hi {
            let sub = if a[i - 1] == b[j - 1] {
                0
            } else if keys.near(a[i - 1], b[j - 1]) {
                STEP + 12
            } else {
                STEP + 34
            };
            let add = if j >= 2 && b[j - 1] == b[j - 2] {
                STEP + 5
            } else {
                STEP + 20
            };
            let mut cost = (rows[prev][j - 1] + sub)
                .min(rows[prev][j] + deletion)
                .min(rows[curr][j - 1] + add);
            if i >= 2 && j >= 2 && a[i - 2] == b[j - 1] && a[i - 1] == b[j - 2] {
                cost = cost.min(rows[older][j - 2] + STEP + 4);
            }
            rows[curr][j] = cost;
            min = min.min(cost);
        }
        if min >= bound {
            return None;
        }
    }
    let cost = rows[n % 3][m];
    (cost > 0 && cost < bound).then_some(cost)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distance_respects_keyboard_and_edit_budget() {
        let m = Model::new(Language::En);
        let keys = Keyboard::new(m.alphabet, Language::En);
        let score = |a: &str, b: &str, limit| {
            distance(&m.encode(a).unwrap(), &m.encode(b).unwrap(), &keys, limit)
        };
        assert_eq!(score("wrold", "world", 1), Some(STEP + 4));
        assert_eq!(score("computerr", "computer", 1), Some(STEP));
        assert_eq!(score("letter", "letter", 1), None);
        assert_eq!(score("worrld", "world", 1), Some(STEP));
        assert_eq!(score("omrninng", "morning", 1), None);
        assert_eq!(score("omrninng", "morning", 2), Some(2 * STEP + 4));
        assert!(score("gello", "hello", 1).unwrap() < score("zello", "hello", 1).unwrap());
    }

    #[test]
    fn trained_russian_sentence_context_is_used() {
        let model = Model::new(Language::Ru);
        let id = |s| model.id(s).unwrap();
        let data = include_bytes!("../../model/context.bin");
        assert_eq!(data.len() % 7, 0);
        let mut last = None;
        for row in data.as_chunks::<7>().0 {
            assert!(last.is_none_or(|k: &[u8]| k < &row[..6]));
            last = Some(&row[..6]);
            for offset in [0, 2, 4] {
                let v = u16::from_be_bytes([row[offset], row[offset + 1]]) as usize;
                assert!((v != 0 || offset == 2) && v <= model.count());
            }
        }
        let triple = Context::new(&model, "рано или");
        assert!(
            triple.score(&model, id("поздно"))
                > Context::new(&model, "или").score(&model, id("поздно"))
        );
        assert!(
            Context::new(&model, "друг с").score(&model, id("другом"))
                > Context::new(&model, "с").score(&model, id("другом"))
        );
    }
    #[test]
    fn trained_tables_and_context_are_searchable() {
        for (lang, left, right) in [(Language::Ru, "я", "не"), (Language::En, "thank", "you")] {
            let m = Model::new(lang);
            assert!(m.pair(m.id(left).unwrap(), m.id(right).unwrap()) > 0);
            assert!((1..m.count()).all(|i| m.at(i - 1) < m.at(i)));
        }
    }
}
