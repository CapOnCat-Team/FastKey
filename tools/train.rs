//! Standalone trainer: rustc --edition 2024 -O tools/train.rs -o target/train.exe
//! Inputs: FrequencyWords 2018 and Tatoeba CC0. See model/README.md.
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
};

fn bucket(n: u64) -> u8 {
    ((n as f64 + 1.).log2() * 8.).round() as u8
}

fn train(lang: &str, iso: &str, alphabet: &str, divisor: u64) -> std::io::Result<()> {
    let encode = |s: &str| -> Option<Vec<u8>> {
        if s.is_empty() || s.len() > 64 {
            return None;
        }
        let mut bytes = Vec::with_capacity(s.len());
        for c in s.chars() {
            bytes.push(alphabet.chars().position(|v| v == c)? as u8 + 1);
        }
        (bytes.len() <= 32).then_some(bytes)
    };
    let mut freq = BTreeMap::<Vec<u8>, u64>::new();
    let mut pairs = BTreeMap::<(Vec<u8>, Vec<u8>), u64>::new();
    let raw = fs::read_to_string(format!("target/corpora/{lang}.txt"))?;
    for line in raw.lines() {
        let Some((word, count)) = line.split_once(' ') else {
            continue;
        };
        if let Some(key) = encode(word) {
            let f = count.trim().parse::<u64>().unwrap() / divisor;
            *freq.entry(key).or_default() += f;
        }
    }

    let reader = BufReader::new(fs::File::open(format!(
        "target/corpora/{iso}_sentences_CC0.tsv"
    ))?);
    let mut sentences = 0;
    for line in reader.lines() {
        let line = line?;
        let Some(sentence) = line.split('\t').nth(2) else {
            continue;
        };
        sentences += 1;
        let mut prev = None;
        for token in sentence.to_lowercase().split_whitespace() {
            let cleaned = token.trim_matches(|c: char| !c.is_alphabetic());
            let Some(word) = encode(cleaned) else {
                prev = None;
                continue;
            };
            *freq.entry(word.clone()).or_default() += 24;
            if let Some(p) = prev.take() {
                *pairs.entry((p, word.clone())).or_default() += 1;
            }
            if token.ends_with(char::is_alphabetic) {
                prev = Some(word);
            }
        }
    }
    // A one-off name in a sentence should not become a replacement candidate.
    freq.retain(|_, f| *f >= 48);
    assert!(freq.len() < 65535);
    let mut ids = BTreeMap::new();
    let mut index = Vec::new();
    let mut blob = Vec::new();
    for (i, (word, f)) in freq.iter().enumerate() {
        ids.insert(word.clone(), i as u32);
        assert!(blob.len() < (1 << 24));
        index.extend_from_slice(&(blob.len() as u32).to_le_bytes()[..3]);
        index.push(bucket(*f));
        blob.extend_from_slice(word);
    }
    if lang == "ru" {
        // Use the same word IDs as the unigram table. Zero is reserved
        // for the wildcard in a non-adjacent word pair.
        let mut contexts = BTreeMap::<(u16, u16, u16), u32>::new();
        let data = fs::read_to_string("target/corpora/rus_sentences_CC0.tsv")?;
        for sentence in data.lines().filter_map(|line| line.split('\t').nth(2)) {
            let mut recent = [0_u16; 4];
            for token in sentence.to_lowercase().split_whitespace() {
                let cleaned = token.trim_matches(|c: char| !c.is_alphabetic());
                let current = encode(cleaned)
                    .and_then(|v| ids.get(&v).copied())
                    .map_or(0, |i| i as u16 + 1);
                if current != 0 && cleaned.chars().count() >= 4 {
                    if recent[0] != 0 && recent[1] != 0 {
                        *contexts.entry((recent[1], recent[0], current)).or_default() += 1;
                    }
                    for (i, &a) in recent.iter().enumerate().skip(1) {
                        if a != 0
                            && !recent[..i].contains(&a)
                            && index[(a as usize - 1) * 4 + 3] < 128
                        {
                            *contexts.entry((a, 0, current)).or_default() += 1;
                        }
                    }
                }
                recent.rotate_right(1);
                recent[0] = current;
                if token.ends_with(['.', '!', '?', '…', ';', ':']) {
                    recent = [0; 4];
                }
            }
        }
        let mut rows = Vec::new();
        let mut triples = 0;
        for ((a, b, c), count) in contexts {
            if count < 2 {
                continue;
            }
            if b != 0 {
                triples += 1;
            }
            rows.extend_from_slice(&a.to_be_bytes());
            rows.extend_from_slice(&b.to_be_bytes());
            rows.extend_from_slice(&c.to_be_bytes());
            rows.push(bucket(count.into()));
        }
        println!(
            "{} trigrams, {} non-adjacent pairs",
            triples,
            rows.len() / 7 - triples
        );
        fs::write("model/context.bin", rows)?;
    }
    let mut edges = Vec::new();
    for ((a, b), c) in pairs {
        if c < 2 {
            continue;
        }
        if let (Some(left), Some(right)) = (ids.get(&a), ids.get(&b)) {
            edges.extend_from_slice(&(left << 16 | right).to_le_bytes());
            edges.push(bucket(c));
        }
    }
    let mut out = fs::File::create(format!("model/{lang}.bin"))?;
    out.write_all(&(freq.len() as u32).to_le_bytes())?;
    out.write_all(&(blob.len() as u32).to_le_bytes())?;
    out.write_all(&index)?;
    out.write_all(&blob)?;
    out.write_all(&edges)?;
    println!(
        "{lang}: {sentences} sentences, {} words, {} pairs, {} bytes",
        freq.len(),
        edges.len() / 5,
        out.metadata()?.len()
    );
    Ok(())
}
fn main() -> std::io::Result<()> {
    fs::create_dir_all("model")?;
    train("ru", "rus", "абвгдеёжзийклмнопрстуфхцчшщъыьэюя", 4)?;
    train("en", "eng", "abcdefghijklmnopqrstuvwxyz", 16)
}
