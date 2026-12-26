use crate::{
    locale::{Target, tr},
    ocr::Language,
    regions::{Area, Frame},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Caption {
    pub style: crate::scan::Style,
    pub ink: Area,
    pub rect: Area,
    pub text: String,
    pub dark: bool,
}

pub type Epoch = Arc<AtomicU64>;
pub struct Job {
    pub id: u64,
    pub frame: Frame,
    pub lang: Language,
    pub target: Target,
}

pub enum Progress {
    Caption(Caption),
    Done(Result<()>),
}

pub struct Worker {
    jobs: Option<mpsc::SyncSender<Option<Job>>>,
    threads: Vec<std::thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<(u64, Progress)>,
    epoch: Epoch,
}

struct Page {
    id: u64,
    lang: Language,
    target: Target,
    captions: Vec<Caption>,
}

impl Worker {
    pub fn spawn() -> Self {
        let (jobs, rx) = mpsc::sync_channel::<Option<Job>>(1);
        let (tx, events) = mpsc::channel();
        let (pages, ready) = mpsc::channel::<Page>();
        let epoch = Epoch::default();
        let current = epoch.clone();
        let errors = tx.clone();
        let scan = std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::*;
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let mut scanner = crate::scan::Scanner::default();
            for job in rx {
                let Some(job) = job else {
                    let _ = scanner.prepare();
                    continue;
                };
                let active = || current.load(Ordering::Relaxed) == job.id;
                if !active() {
                    continue;
                }
                match scanner.scan(&job, active) {
                    Ok(captions) if active() => {
                        let _ = pages.send(Page {
                            id: job.id,
                            lang: job.lang,
                            target: job.target,
                            captions,
                        });
                    }
                    Err(e) => {
                        let _ = errors.send((
                            job.id,
                            Progress::Done(Err(e.context(tr(
                                "OCR unavailable. Reinstall RustTranslate",
                                "OCR недоступен. Переустановите RustTranslate",
                            )))),
                        ));
                    }
                    _ => {}
                }
            }
        });
        let current = epoch.clone();
        let network = std::thread::spawn(move || {
            let mut translator = Translator::new();
            for page in ready {
                let active = || current.load(Ordering::Relaxed) == page.id;
                if !active() {
                    continue;
                }
                let result = translator.translate(&page, active, |c| {
                    let _ = tx.send((page.id, Progress::Caption(c)));
                });
                if active() {
                    let _ = tx.send((page.id, Progress::Done(result)));
                }
            }
        });
        Self {
            jobs: Some(jobs),
            threads: vec![scan, network],
            events,
            epoch,
        }
    }
    pub fn cancel(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub fn prepare(&self) {
        if let Some(sender) = &self.jobs {
            let _ = sender.try_send(None);
        }
    }
    pub fn submit(&self, job: Job) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|sender| sender.try_send(Some(job)).is_ok())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs.take();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

struct Translator {
    http: ureq::Agent,
    cache: HashMap<(&'static str, Target, String), String>,
}
fn unpack(text: &str, count: usize) -> Option<Vec<String>> {
    let mut parts = text.split('⟦');
    if !parts.next()?.trim().is_empty() {
        return None;
    }
    let mut result = Vec::new();
    for (i, s) in parts.enumerate() {
        let (number, line) = s.split_once('⟧')?;
        if number.trim().parse::<usize>().ok()? != i + 1
            || line.trim().is_empty()
            || line.contains('⟧')
        {
            return None;
        }
        result.push(line.trim().to_owned());
    }
    (result.len() == count).then_some(result)
}
pub(crate) fn short_reply(lang: Language, target: Target, text: &str) -> Option<String> {
    if lang.code() != "ja" {
        return None;
    }
    let stem = text.trim_end_matches(['。', '！', '!', '?', '？', '…', '.', '・']);
    let ending = &text[stem.len()..];
    let (en, ru) = match stem {
        "はい" => ("Yes", "Да"),
        "ははい" | "は、はい" | "へへえ" | "へ、へえ" => ("Y-yes", "Д-да"),
        "うん" => ("Yeah", "Ага"),
        "ううん" => ("No", "Нет"),
        "えっ" | "え" if !ending.is_empty() => ("Huh", "А"),
        "あっ" => ("Ah", "Ах"),
        "へえ" | "へぇ" => ("Oh", "Ого"),
        "ありがとう" => ("Thank you", "Спасибо"),
        _ => return None,
    };
    let mut result = String::from(if target == Target::Russian { ru } else { en });
    if ending.contains('…') || ending.contains("..") || ending.contains("・・") {
        result.push('…')
    }
    if ending.contains(['？', '?']) {
        result.push('?')
    }
    if ending.contains(['！', '!']) {
        result.push('!')
    }
    if ending == "。" || ending == "." {
        result.push('.')
    }
    Some(result)
}

impl Translator {
    fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(6)))
            .http_status_as_error(false)
            .build();
        Self {
            http: config.into(),
            cache: HashMap::new(),
        }
    }

    fn translate(
        &mut self,
        page: &Page,
        active: impl Fn() -> bool,
        mut emit: impl FnMut(Caption),
    ) -> Result<()> {
        let key = |s: &str| (page.lang.code(), page.target, s.to_owned());
        let mut pending = Vec::<&str>::new();
        let deliver = |c: &Caption, text: &str| {
            let mut translated = c.clone();
            translated.text = text.to_owned();
            translated
        };
        for c in &page.captions {
            if let Some(text) = short_reply(page.lang, page.target, &c.text) {
                emit(deliver(c, &text))
            } else if let Some(text) = self.cache.get(&key(&c.text)) {
                emit(deliver(c, text))
            } else if !pending.contains(&c.text.as_str()) {
                pending.push(&c.text)
            }
        }
        let mut start = 0;
        while start < pending.len() && active() {
            let mut query = String::new();
            let mut end = start;
            for (i, text) in pending[start..].iter().take(12).enumerate() {
                let item = format!("⟦{}⟧ {text}\n", i + 1);
                if query.len() + item.len() > 500 || text.contains(['⟦', '⟧']) {
                    break;
                }
                query.push_str(&item);
                end += 1;
            }
            end = end.max(start + 1);
            let batch = if end - start > 1 {
                let translated = self.request(page.lang, page.target, query.trim_end())?;
                unpack(&translated, end - start)
            } else {
                None
            };
            for (i, original) in pending[start..end].iter().enumerate() {
                if !active() {
                    return Ok(());
                }
                let text = match &batch {
                    Some(lines) => lines[i].clone(),
                    None => self.request(page.lang, page.target, original)?,
                };
                if self.cache.len() >= 1024 {
                    self.cache.clear()
                }
                self.cache.insert(key(original), text.clone());
                if active() {
                    for c in page.captions.iter().filter(|c| c.text == *original) {
                        emit(deliver(c, &text));
                    }
                }
            }
            start = end;
        }
        Ok(())
    }

    fn request(&self, lang: Language, target: Target, original: &str) -> Result<String> {
        let mut response = self
            .http
            .get("https://api.mymemory.translated.net/get")
            .query("langpair", format!("{}|{}", lang.code(), target.code()))
            .query("q", original)
            .call()
            .context(tr(
                "MyMemory did not respond. Check your connection",
                "Нет связи с MyMemory. Проверьте интернет",
            ))?;
        if response.status() == 429 {
            bail!(tr(
                "Daily limit reached. Try again tomorrow",
                "Лимит MyMemory исчерпан. Попробуйте завтра"
            ))
        }
        ensure!(
            response.status().is_success(),
            tr(
                "MyMemory is unavailable. Try again later",
                "MyMemory недоступен. Повторите позже"
            )
        );
        let body = response
            .body_mut()
            .with_config()
            .limit(256 * 1024)
            .read_to_vec()
            .context(tr(
                "Could not read the translation",
                "Не удалось получить перевод",
            ))?;
        parse(&body)
    }
}

fn parse(body: &[u8]) -> Result<String> {
    let data: Value = serde_json::from_slice(body)
        .context(tr("Invalid MyMemory response", "Неверный ответ MyMemory"))?;
    if data["quotaFinished"] == true || data["responseStatus"] == 429 {
        bail!(tr(
            "Daily limit reached. Try again tomorrow",
            "Лимит MyMemory исчерпан. Попробуйте завтра"
        ))
    }
    ensure!(
        data["responseStatus"] == 200,
        tr(
            "MyMemory could not translate this line",
            "MyMemory не смог перевести реплику"
        )
    );
    let text = data["responseData"]["translatedText"]
        .as_str()
        .unwrap_or("")
        .trim();
    ensure!(
        !text.is_empty() && text.len() <= 2048 && !text.contains('\0'),
        tr(
            "Unable to read the translation",
            "Не удалось прочитать перевод"
        )
    );
    Ok(text
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_replies_keep_punctuation_and_only_match_whole_lines() {
        let ru = |s| short_reply(Language::Vertical, Target::Russian, s);
        assert_eq!(ru("へへえ…!").as_deref(), Some("Д-да…!"));
        assert_eq!(ru("はい？").as_deref(), Some("Да?"));
        assert_eq!(ru("ありがとう。").as_deref(), Some("Спасибо."));
        assert_eq!(ru("はい、先生！"), None);
        assert_eq!(ru("へへへ"), None);
        assert_eq!(short_reply(Language::Korean, Target::Russian, "はい"), None);
        assert_eq!(
            short_reply(Language::Japanese, Target::English, "へへえ…！").as_deref(),
            Some("Y-yes…!")
        );
    }
    #[test]
    fn batches_preserve_order_and_count() {
        assert_eq!(unpack("⟦1⟧ One\n⟦2⟧ Two", 2).unwrap(), ["One", "Two"]);
        for malformed in ["⟦2⟧ B ⟦1⟧ A", "⟦1⟧ A", "⟦1⟧  ⟦2⟧ B", "⟦1⟧ A ⟦1⟧ B"]
        {
            assert!(unpack(malformed, 2).is_none());
        }
    }
    #[test]
    fn rejects_quota_and_empty_response() {
        assert!(parse(br#"{"responseStatus":200,"quotaFinished":true}"#).is_err());
        assert!(parse(br#"{"responseStatus":200,"responseData":{}}"#).is_err());
        assert!(parse(b"<html>").is_err());
    }
    #[test]
    #[ignore = "Uses MyMemory"]
    fn online() {
        let translator = Translator::new();
        for (lang, text) in [
            (Language::English, "Wait for me!"),
            (Language::Japanese, "初めまして！"),
            (Language::Korean, "안녕하세요"),
        ] {
            let translation = translator.request(lang, Target::Russian, text).unwrap();
            println!("{translation}");
            assert!(translation.chars().any(|c| matches!(c, 'А'..='я')));
        }
    }
}
