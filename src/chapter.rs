use crate::locale::{Provider, Target};
use std::collections::{HashSet, VecDeque};

pub type Key = (Provider, &'static str, Target, String);

struct Entry {
    key: Key,
    translation: String,
    terms: Vec<u64>,
}

#[derive(Default)]
pub struct Chapter {
    lines: VecDeque<Entry>,
    bytes: usize,
}

fn terms(text: &str) -> Vec<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut result = Vec::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if word.is_ascii() {
            if word.len() >= 4 {
                let mut hash = DefaultHasher::new();
                word.to_ascii_lowercase().hash(&mut hash);
                result.push(hash.finish());
            }
        } else {
            let mut prev = None;
            for ch in word.chars() {
                if let Some(p) = prev {
                    result.push((p as u64) << 32 | ch as u64);
                }
                prev = Some(ch);
            }
        }
    }
    result.sort_unstable();
    result.dedup();
    result
}

impl Chapter {
    pub fn remember(&mut self, key: &Key, translation: &str) {
        if self.lookup(key).is_some() {
            return;
        }
        let terms = terms(&key.3);
        self.bytes += key.3.len() + translation.len() + terms.len() * 8;
        self.lines.push_back(Entry {
            key: key.clone(),
            translation: translation.into(),
            terms,
        });
        while self.lines.len() > 4096 || self.bytes > 4 * 1024 * 1024 {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= old.key.3.len() + old.translation.len() + old.terms.len() * 8;
        }
    }

    pub fn lookup(&self, key: &Key) -> Option<&str> {
        self.lines
            .iter()
            .rev()
            .find(|e| e.key == *key)
            .map(|e| e.translation.as_str())
    }

    pub fn context(&self, source: &str, target: Target, page: &[&str]) -> String {
        let wanted: HashSet<_> = page.iter().flat_map(|s| terms(s)).collect();
        let mut scores: Vec<_> = self
            .lines
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, e)| e.key.0 == Provider::Qwen && e.key.1 == source && e.key.2 == target)
            .filter(|(_, e)| !page.contains(&e.key.3.as_str()))
            .enumerate()
            .filter_map(|(age, (index, e))| {
                let shared = e.terms.iter().filter(|t| wanted.contains(*t)).count();
                (age < 3 || shared > 0).then_some((shared, index))
            })
            .collect();
        scores.sort_unstable_by(|a, b| b.cmp(a));
        let mut picks = Vec::new();
        let mut remaining = 480;
        for (_, index) in scores {
            let e = &self.lines[index];
            let len = e.key.3.chars().count() + e.translation.chars().count() + 4;
            if len <= remaining && len <= 210 {
                picks.push(index);
                remaining -= len;
                if picks.len() == 7 {
                    break;
                }
            }
        }
        picks.sort_unstable();
        picks
            .into_iter()
            .map(|i| {
                let e = &self.lines[i];
                format!("{} → {}", e.key.3, e.translation)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[test]
fn retrieves_names_from_the_start_without_mixing_providers_or_languages() {
    let mut book = Chapter::default();
    let first = (Provider::Qwen, "ja", Target::Russian, "佐藤さんです".into());
    book.remember(&first, "Это Сато");
    for n in 0..1200 {
        book.remember(
            &(
                Provider::Qwen,
                "ja",
                Target::Russian,
                format!("次のページ{n}"),
            ),
            "Вперёд",
        );
    }
    book.remember(
        &(Provider::Opus, "ja", Target::Russian, "佐藤くん".into()),
        "Чужой перевод",
    );
    book.remember(
        &(Provider::Qwen, "ja", Target::English, "佐藤くん".into()),
        "Other language",
    );
    let prompt = book.context("ja", Target::Russian, &["佐藤が来た！"]);
    assert!(prompt.contains("Сато"));
    assert!(!prompt.contains("Чужой") && !prompt.contains("Other"));
    assert!(prompt.chars().count() <= 480);
    assert_eq!(book.lookup(&first), Some("Это Сато"));
}
