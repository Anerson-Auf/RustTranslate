use crate::{
    ocr::{Engine, Language},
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

pub struct Caption {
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
}

pub enum Progress {
    Caption(Caption),
    Done(Result<()>),
}

pub struct Worker {
    jobs: Option<mpsc::SyncSender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<(u64, Progress)>,
    pub epoch: Epoch,
}

impl Worker {
    pub fn spawn() -> Self {
        let (jobs, rx) = mpsc::sync_channel::<Job>(1);
        let (tx, events) = mpsc::channel();
        let epoch = Epoch::default();
        let current = epoch.clone();
        let thread = std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::*;
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let mut translator = Translator::new();
            let mut engine: Option<Engine> = None;
            for job in rx {
                let active = || current.load(Ordering::Relaxed) == job.id;
                if !active() {
                    continue;
                }
                let result = (|| {
                    if engine.as_ref().map(|e| e.lang) != Some(job.lang) {
                        engine = Some(Engine::new(job.lang)?);
                    }
                    let engine = engine.as_ref().unwrap();
                    let mut placed: Vec<Area> = Vec::new();
                    for b in job.frame.bubbles() {
                        if !active() {
                            break;
                        }
                        if job.lang == Language::Vertical && b.ink.w > b.ink.h * 2 {
                            continue;
                        }
                        let Some(original) = engine.recognize(&job.frame.crop(&b)) else {
                            continue;
                        };
                        if !active() {
                            break;
                        }
                        let mut rect = job.frame.panel(&b);
                        if placed.iter().any(|a| a.overlaps(rect) || a.overlaps(b.ink)) {
                            rect = b.ink
                        }
                        if placed.iter().any(|a| a.overlaps(rect)) {
                            continue;
                        }
                        let text = match translator.lookup(job.lang, &original) {
                            Err(e) if active() && e.is::<ureq::Error>() => {
                                std::thread::sleep(Duration::from_millis(350));
                                if !active() {
                                    break;
                                }
                                translator.lookup(job.lang, &original)?
                            }
                            result => result?,
                        };
                        placed.push(rect);
                        placed.push(b.ink);
                        let _ = tx.send((
                            job.id,
                            Progress::Caption(Caption {
                                ink: b.ink,
                                rect,
                                text,
                                dark: b.dark,
                            }),
                        ));
                    }
                    Ok(())
                })();
                let _ = tx.send((job.id, Progress::Done(result)));
            }
        });
        Self {
            jobs: Some(jobs),
            thread: Some(thread),
            events,
            epoch,
        }
    }
    pub fn cancel(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub fn submit(&self, job: Job) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|sender| sender.try_send(job).is_ok())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Translator {
    http: ureq::Agent,
    cache: HashMap<(Language, String), String>,
}
impl Translator {
    fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .http_status_as_error(false)
            .build();
        Self {
            http: config.into(),
            cache: HashMap::new(),
        }
    }
    fn lookup(&mut self, lang: Language, original: &str) -> Result<String> {
        let key = (lang, original.to_owned());
        if let Some(text) = self.cache.get(&key) {
            return Ok(text.clone());
        }
        let mut response = self
            .http
            .get("https://api.mymemory.translated.net/get")
            .query("langpair", format!("{}|ru", lang.code()))
            .query("q", original)
            .call()
            .context("Нет связи с MyMemory. Проверьте интернет")?;
        if response.status() == 429 {
            bail!("Лимит MyMemory исчерпан. Попробуйте завтра")
        }
        ensure!(
            response.status().is_success(),
            "MyMemory недоступен. Повторите позже"
        );
        let body = response
            .body_mut()
            .with_config()
            .limit(256 * 1024)
            .read_to_vec()
            .context("Не удалось получить перевод")?;
        let text = parse(&body)?;
        if self.cache.len() >= 1024 {
            self.cache.clear()
        }
        self.cache.insert(key, text.clone());
        Ok(text)
    }
}

fn parse(body: &[u8]) -> Result<String> {
    let data: Value = serde_json::from_slice(body).context("Неверный ответ MyMemory")?;
    if data["quotaFinished"] == true || data["responseStatus"] == 429 {
        bail!("Лимит MyMemory исчерпан. Попробуйте завтра")
    }
    ensure!(
        data["responseStatus"] == 200,
        "MyMemory не смог перевести реплику"
    );
    let text = data["responseData"]["translatedText"]
        .as_str()
        .unwrap_or("")
        .trim();
    ensure!(
        !text.is_empty() && text.len() <= 2048 && !text.contains('\0'),
        "Не удалось прочитать перевод"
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
    fn rejects_quota_and_empty_response() {
        assert!(parse(br#"{"responseStatus":200,"quotaFinished":true}"#).is_err());
        assert!(parse(br#"{"responseStatus":200,"responseData":{}}"#).is_err());
        assert!(parse(b"<html>").is_err());
    }
    #[test]
    #[ignore = "Uses MyMemory"]
    fn online() {
        let mut translator = Translator::new();
        for (lang, text) in [
            (Language::English, "Wait for me!"),
            (Language::Japanese, "初めまして！"),
            (Language::Korean, "안녕하세요"),
        ] {
            let translation = translator.lookup(lang, text).unwrap();
            println!("{translation}");
            assert!(translation.chars().any(|c| matches!(c, 'А'..='я')));
            assert_eq!(translator.lookup(lang, text).unwrap(), translation);
        }
        assert_eq!(translator.cache.len(), 3);
    }
}
