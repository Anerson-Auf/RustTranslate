use crate::{
    locale::{Provider, Target, tr},
    ocr::Language,
    regions::{Area, Frame},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
    pub provider: Provider,
    pub id: u64,
    pub frame: Frame,
    pub lang: Language,
    pub target: Target,
}

pub enum Progress {
    Source(Language),
    Caption(Caption),
    Done(Result<()>),
}

pub struct Worker {
    jobs: Option<mpsc::SyncSender<Option<Job>>>,
    threads: Vec<std::thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<(u64, Progress)>,
    epoch: Epoch,
    retry: Epoch,
    gpu: Arc<AtomicBool>,
    starting: Arc<AtomicBool>,
    commands: Option<mpsc::Sender<Work>>,
}

struct Page {
    provider: Provider,
    id: u64,
    lang: Language,
    target: Target,
    captions: Vec<Caption>,
}

enum Work {
    NewChapter,
    LoadGpu,
    Translate(Page),
}

impl Worker {
    #[cfg(test)]
    pub fn from_channels(
        jobs: mpsc::SyncSender<Option<Job>>,
        events: mpsc::Receiver<(u64, Progress)>,
    ) -> Self {
        Self {
            jobs: Some(jobs),
            threads: Vec::new(),
            events,
            epoch: Epoch::default(),
            retry: Epoch::default(),
            gpu: Arc::default(),
            starting: Arc::default(),
            commands: None,
        }
    }

    pub fn spawn() -> Self {
        Self::start(Translator::new())
    }
    fn start(mut translator: Translator) -> Self {
        let (jobs, rx) = mpsc::sync_channel::<Option<Job>>(1);
        let (tx, events) = mpsc::channel();
        let (pages, ready) = mpsc::channel();
        let commands = Some(pages.clone());
        let retry = Epoch::default();
        let force = retry.clone();
        let epoch = Epoch::default();
        let gpu = Arc::new(AtomicBool::new(false));
        let loading = gpu.clone();
        let starting = Arc::new(AtomicBool::new(false));
        let busy = starting.clone();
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
                let warmup = || {
                    if job.provider == Provider::Qwen {
                        let _ = pages.send(Work::LoadGpu);
                    }
                };
                let deep = force.load(Ordering::Acquire) == job.id;
                match scanner.scan_with(&job, active, warmup, deep) {
                    Ok((lang, mut captions)) if active() => {
                        if job.lang == Language::Auto && lang != Language::Auto {
                            let _ = errors.send((job.id, Progress::Source(lang)));
                            if lang == Language::English && job.target == Target::English {
                                let _ = errors.send((
                                    job.id,
                                    Progress::Done(Err(anyhow::anyhow!(tr(
                                        "Page already in English",
                                        "Страница уже на английском"
                                    )))),
                                ));
                                continue;
                            }
                            if job.provider == Provider::Opus
                                && crate::local::missing(job.provider, lang, job.target) > 0
                            {
                                let _ = errors.send((
                                    job.id,
                                    Progress::Done(Err(anyhow::anyhow!(tr(
                                        "Download this language pack in Settings",
                                        "Скачайте языковой пакет в настройках"
                                    )))),
                                ));
                                continue;
                            }
                        }
                        captions.retain(|c| {
                            let Some(text) = short_reply(lang, job.target, &c.text) else {
                                return true;
                            };
                            let mut reply = c.clone();
                            reply.text = text;
                            let _ = errors.send((job.id, Progress::Caption(reply)));
                            false
                        });
                        if captions.is_empty() {
                            let _ = errors.send((job.id, Progress::Done(Ok(()))));
                            continue;
                        }
                        let _ = pages.send(Work::Translate(Page {
                            provider: job.provider,
                            id: job.id,
                            lang,
                            target: job.target,
                            captions,
                        }));
                    }
                    Err(e) if active() => {
                        let _ = errors.send((
                            job.id,
                            Progress::Done(Err(e.context(tr(
                                "OCR failed. Retry with your translation shortcut",
                                "Сбой OCR. Нажмите клавишу перевода ещё раз",
                            )))),
                        ));
                    }
                    _ => {}
                }
            }
        });
        let current = epoch.clone();
        let translation = std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::*;
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            loop {
                let page = match ready.recv_timeout(Duration::from_secs(60)) {
                    Ok(Work::NewChapter) => {
                        translator.reset_chapter();
                        continue;
                    }
                    Ok(Work::LoadGpu) => {
                        let active = || loading.load(Ordering::Acquire);
                        if active() && translator.qwen.is_none() {
                            translator.models = Default::default();
                            busy.store(true, Ordering::Release);
                            let loaded = crate::qwen::Runner::start(&active);
                            busy.store(false, Ordering::Release);
                            if active() {
                                translator.qwen = Some(loaded);
                            }
                        }
                        continue;
                    }
                    Ok(Work::Translate(page)) => page,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        translator.models = Default::default();
                        translator.qwen = None;
                        continue;
                    }
                };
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
            threads: vec![scan, translation],
            events,
            epoch,
            retry,
            gpu,
            starting,
            commands,
        }
    }

    pub fn new_chapter(&self) {
        if let Some(sender) = &self.commands {
            let _ = sender.send(Work::NewChapter);
        }
    }
    pub fn reread(&self, id: u64) {
        self.retry.store(id, Ordering::Release);
    }
    #[cfg(test)]
    pub fn retry_epoch(&self) -> u64 {
        self.retry.load(Ordering::Acquire)
    }
    pub fn cancel(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub fn stopped(&self) -> bool {
        self.threads.iter().any(|t| t.is_finished())
    }
    pub fn stop_gpu_load(&self) {
        self.gpu.store(false, Ordering::Release);
    }
    pub fn starting_gpu(&self) -> bool {
        self.starting.load(Ordering::Acquire)
    }
    pub fn prepare(&self, provider: Provider) {
        self.gpu
            .store(provider == Provider::Qwen, Ordering::Release);
        if provider == Provider::Qwen
            && let Some(sender) = &self.commands
        {
            let _ = sender.send(Work::LoadGpu);
        }
        if let Some(sender) = &self.jobs {
            let _ = sender.try_send(None);
        }
    }
    #[cfg(test)]
    pub fn submit(&self, job: Job) -> bool {
        self.enqueue(job).is_ok()
    }

    pub fn enqueue(&self, job: Job) -> Result<(), Job> {
        self.gpu
            .store(job.provider == Provider::Qwen, Ordering::Release);
        let Some(sender) = self.jobs.as_ref() else {
            return Err(job);
        };
        match sender.try_send(Some(job)) {
            Ok(()) => Ok(()),
            Err(
                mpsc::TrySendError::Full(Some(job)) | mpsc::TrySendError::Disconnected(Some(job)),
            ) => Err(job),
            Err(_) => unreachable!(),
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop_gpu_load();
        self.cancel();
        self.jobs.take();
        self.commands.take();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

type CacheKey = crate::chapter::Key;

struct Translator {
    chapter: crate::chapter::Chapter,
    http: ureq::Agent,
    endpoint: String,
    cache: HashMap<CacheKey, String>,
    order: VecDeque<CacheKey>,
    models: crate::local::Pipeline,
    qwen: Option<Result<crate::qwen::Runner>>,
}

#[derive(Debug)]
pub(crate) struct InvalidLine;

impl std::fmt::Display for InvalidLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr(
            "Could not translate some lines",
            "Не удалось перевести часть реплик",
        ))
    }
}
impl std::error::Error for InvalidLine {}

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
    let stem = text.trim_end_matches(crate::ocr::REPLY_PUNCTUATION);
    let ending = &text[stem.len()..];
    let (en, ru) = match stem {
        "はい" => ("Yes", "Да"),
        "ははい" | "は、はい" | "へへえ" | "へ、へえ" => ("Y-yes", "Д-да"),
        "うん" => ("Yeah", "Ага"),
        "ううん" => ("No", "Нет"),
        "え〜" | "エ〜" | "え～" | "えー" => ("Whaaat?", "Э-э?"),
        "あ〜" | "ア〜" => ("Ahh", "А-а"),
        "お〜" | "オ〜" => ("Ohh", "О-о"),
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
    if ending.contains(['？', '?']) && !result.ends_with('?') {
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
            chapter: Default::default(),
            endpoint: "https://api.mymemory.translated.net/get".into(),
            models: Default::default(),
            qwen: None,
            cache: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn reset_chapter(&mut self) {
        self.chapter = Default::default();
        self.order.clear();
        self.cache.clear();
    }

    fn remember(&mut self, key: CacheKey, text: String) {
        self.chapter.remember(&key, &text);
        if self.order.len() == 1024
            && let Some(oldest) = self.order.pop_front()
        {
            self.cache.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.cache.insert(key, text);
    }

    fn translate(
        &mut self,
        page: &Page,
        active: impl Fn() -> bool + Sync,
        mut emit: impl FnMut(Caption),
    ) -> Result<()> {
        if page.provider != Provider::Opus {
            self.models = Default::default();
        }
        if page.provider != Provider::Qwen {
            self.qwen = None;
        }
        let key = |s: &str| (page.provider, page.lang.code(), page.target, s.to_owned());
        let mut pending = Vec::<&str>::new();
        let deliver = |c: &Caption, text: &str| {
            let mut translated = c.clone();
            translated.text = text.to_owned();
            translated
        };
        for c in &page.captions {
            if !active() {
                return Ok(());
            }
            if let Some(text) = short_reply(page.lang, page.target, &c.text) {
                emit(deliver(c, &text))
            } else if let Some(text) = self
                .cache
                .get(&key(&c.text))
                .map(String::as_str)
                .or_else(|| self.chapter.lookup(&key(&c.text)))
            {
                emit(deliver(c, text))
            } else if !pending.contains(&c.text.as_str()) {
                pending.push(&c.text)
            }
        }
        if page.provider == Provider::Opus {
            pending.sort_by_key(|s| s.chars().count());
        }
        let mut missed = false;
        if page.provider == Provider::Qwen {
            if pending.is_empty() || !active() {
                return Ok(());
            }
            let runner = self
                .qwen
                .take()
                .unwrap_or_else(|| crate::qwen::Runner::start(&active))
                .context(tr(
                    "Qwen3 failed. Check CUDA and the model files",
                    "Сбой Qwen3. Проверьте CUDA и файлы модели",
                ))?;
            let history = self
                .chapter
                .context(page.lang.code(), page.target, &pending);
            let result = runner.translate(
                page.lang,
                page.target,
                &pending,
                &history,
                &active,
                |original, result| {
                    if !active() {
                        return;
                    }
                    let Some(text) = result else {
                        missed = true;
                        return;
                    };
                    self.remember(key(original), text.clone());
                    for c in page.captions.iter().filter(|c| c.text == original) {
                        if active() {
                            emit(deliver(c, &text));
                        }
                    }
                },
            );
            if result.is_ok() {
                self.qwen = Some(Ok(runner));
            }
            result?;
            ensure!(!missed, InvalidLine);
            return Ok(());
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
            let batch = if page.provider == Provider::MyMemory && end - start > 1 {
                match self.request(page.lang, page.target, query.trim_end()) {
                    Ok(text) => unpack(&text, end - start),
                    Err(e) if e.is::<InvalidLine>() => None,
                    Err(e) => return Err(e),
                }
            } else {
                None
            };
            for (i, original) in pending[start..end].iter().enumerate() {
                if !active() {
                    return Ok(());
                }
                let result = match &batch {
                    Some(lines) => Ok(lines[i].clone()),
                    None if page.provider == Provider::Opus => {
                        self.models
                            .translate(page.lang, page.target, original, &active)
                    }
                    None => self.request(page.lang, page.target, original),
                };
                let text = match result {
                    Ok(text) => text,
                    Err(e) if e.is::<InvalidLine>() => {
                        missed = true;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                if !active() {
                    return Ok(());
                }
                self.remember(key(original), text.clone());
                for c in page.captions.iter().filter(|c| c.text == *original) {
                    if !active() {
                        return Ok(());
                    }
                    emit(deliver(c, &text));
                }
            }
            start = end;
        }
        ensure!(!missed, InvalidLine);
        Ok(())
    }

    fn request(&self, lang: Language, target: Target, original: &str) -> Result<String> {
        let mut response = self
            .http
            .get(self.endpoint.as_str())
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
            !matches!(response.status().as_u16(), 400 | 413 | 422),
            InvalidLine
        );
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
    let status = &data["responseStatus"];
    let status = status.as_u64().or_else(|| status.as_str()?.parse().ok());
    if data["quotaFinished"] == true || status == Some(429) {
        bail!(tr(
            "Daily limit reached. Try again tomorrow",
            "Лимит MyMemory исчерпан. Попробуйте завтра"
        ))
    }
    ensure!(!matches!(status, Some(400 | 413 | 422)), InvalidLine);
    ensure!(
        status == Some(200),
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
        InvalidLine
    );
    Ok(text
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::atomic::AtomicBool,
    };

    fn stub(
        requests: usize,
        mut reply: impl FnMut(&str) -> (u16, String) + Send + 'static,
    ) -> Translator {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/get", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for connection in listener.incoming().take(requests) {
                let mut stream = connection.unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut lines = BufReader::new(&stream).lines();
                let request = lines.next().unwrap().unwrap();
                for line in lines {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let (status, body) = reply(&request);
                write!(stream, "HTTP/1.1 {status} Stub\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        Translator {
            http: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(3)))
                .http_status_as_error(false)
                .build()
                .into(),
            endpoint,
            ..Translator::new()
        }
    }

    fn ok(text: &str) -> (u16, String) {
        (
            200,
            serde_json::json!({"responseStatus":200,"responseData":{"translatedText":text}})
                .to_string(),
        )
    }

    fn page(lines: &[&str]) -> Page {
        Page {
            provider: Provider::MyMemory,
            id: 1,
            lang: Language::Japanese,
            target: Target::Russian,
            captions: lines
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let rect = Area {
                        x: 100 * i as i32,
                        y: 0,
                        w: 90,
                        h: 60,
                    };
                    Caption {
                        ink: rect,
                        rect,
                        text: s.to_string(),
                        dark: false,
                        style: crate::scan::Style::Bubble,
                    }
                })
                .collect(),
        }
    }

    #[test]
    fn cancellation_during_request_does_not_seed_the_next_page() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let mut t = stub(2, move |_| {
            if !flag.swap(true, Ordering::SeqCst) {
                ok("Старая")
            } else {
                ok("Новая")
            }
        });
        let p = page(&["待って"]);
        let mut lines = Vec::new();
        t.translate(
            &p,
            || !cancelled.load(Ordering::SeqCst),
            |c| lines.push(c.text),
        )
        .unwrap();
        assert!(lines.is_empty());
        t.translate(&p, || true, |c| lines.push(c.text)).unwrap();
        assert_eq!(lines, ["Новая"]);
        t.translate(&p, || false, |_| panic!("cancelled cache hit"))
            .unwrap();
    }

    #[test]
    fn unreadable_line_does_not_hide_the_following_dialogue() {
        let mut replies = [ok("broken markers"), ok(" "), ok("Дальше"), ok("Снова")].into_iter();
        let mut t = stub(4, move |_| replies.next().unwrap());
        let p = page(&["一番", "二番"]);
        let mut lines = Vec::new();
        assert!(t.translate(&p, || true, |c| lines.push(c.text)).is_err());
        assert_eq!(lines, ["Дальше"]);
        t.translate(&p, || true, |c| lines.push(c.text)).unwrap();
        assert_eq!(lines, ["Дальше", "Дальше", "Снова"]);
    }

    #[test]
    fn string_statuses_preserve_line_recovery_and_cache_only_successes() {
        let mut replies = [
            r#"{"responseStatus":"413"}"#,
            r#"{"responseStatus":"400"}"#,
            r#"{"responseStatus":"200","responseData":{"translatedText":"Дальше"}}"#,
        ]
        .into_iter();
        let mut t = stub(3, move |_| (200, replies.next().unwrap().into()));
        let mut lines = Vec::new();
        let result = t.translate(&page(&["一番", "二番"]), || true, |c| lines.push(c.text));
        assert_eq!(lines, ["Дальше"]);
        assert!(result.unwrap_err().is::<InvalidLine>());
        assert_eq!(t.cache.len(), 1);
        t.translate(&page(&["二番"]), || true, |c| lines.push(c.text))
            .unwrap();
        assert_eq!(lines, ["Дальше", "Дальше"]);
    }

    #[test]
    fn caches_by_language_pair_and_reuses_text_at_new_positions() {
        let (send, requests) = mpsc::channel();
        let mut replies = [ok("⟦1⟧ Раз\n⟦2⟧ Два"), ok("One"), ok("하나")].into_iter();
        let mut t = stub(3, move |request| {
            send.send(request.to_owned()).unwrap();
            replies.next().unwrap()
        });
        let mut p = page(&["一番", "二番", "一番"]);
        let mut lines = Vec::new();
        t.translate(&p, || true, |c| lines.push((c.rect.x, c.text)))
            .unwrap();
        lines.sort();
        assert_eq!(
            lines,
            [(0, "Раз".into()), (100, "Два".into()), (200, "Раз".into())]
        );
        p.captions.truncate(1);
        p.captions[0].rect.y = 42;
        p.lang = Language::Vertical;
        t.translate(
            &p,
            || true,
            |c| assert_eq!((c.rect.y, c.text.as_str()), (42, "Раз")),
        )
        .unwrap();
        p.target = Target::English;
        t.translate(&p, || true, |c| assert_eq!(c.text, "One"))
            .unwrap();
        p.lang = Language::Korean;
        t.translate(&p, || true, |c| assert_eq!(c.text, "하나"))
            .unwrap();
        let queries = requests.try_iter().collect::<Vec<_>>();
        assert_eq!(queries.len(), 3);
        for (request, pair) in queries.iter().zip(["ja%7Cru", "ja%7Cen", "ko%7Cen"]) {
            assert!(request.contains(pair), "{request}");
            assert!(request.contains("&q="));
        }
        assert_eq!(t.cache.len(), 4);
    }

    #[test]
    fn cache_evicts_only_the_oldest_line_at_capacity() {
        let mut t = Translator::new();
        let key = |n: usize| (Provider::MyMemory, "ja", Target::English, n.to_string());
        for n in 0..1025 {
            t.remember(key(n), n.to_string());
        }
        assert_eq!(t.cache.len(), 1024);
        assert!(!t.cache.contains_key(&key(0)));
        assert_eq!(t.cache[&key(1)], "1");
        assert_eq!(t.cache[&key(1024)], "1024");
    }

    #[test]
    fn quota_keeps_local_and_cached_replies_available() {
        let (send, received) = mpsc::channel();
        let mut t = stub(1, move |request| {
            send.send(request.to_owned()).unwrap();
            (429, String::new())
        });
        t.remember(
            (Provider::MyMemory, "ja", Target::Russian, "一番".into()),
            "Первая".into(),
        );
        let p = page(&["二番", "はい！", "一番"]);
        let mut lines = Vec::new();
        assert!(t.translate(&p, || true, |c| lines.push(c.text)).is_err());
        assert_eq!(lines, ["Да!", "Первая"]);
        let request = received.try_recv().unwrap();
        assert!(request.contains("q=%E4%BA%8C%E7%95%AA "), "{request}");
        assert_eq!(t.cache.len(), 1);
        t.translate(&p, || false, |_| panic!("cancelled local reply"))
            .unwrap();
    }

    #[test]
    fn service_failures_stop_the_batch_without_caching_or_retrying() {
        for reply in [
            (429, String::new()),
            (503, String::new()),
            (200, r#"{"responseStatus":429}"#.into()),
            (200, r#"{"responseStatus":"429"}"#.into()),
            (200, r#"{"responseStatus":"503"}"#.into()),
            (200, r#"{"quotaFinished":true}"#.into()),
            (200, "bad JSON".into()),
        ] {
            let mut t = stub(1, move |_| reply.clone());
            let result = t.translate(
                &page(&["一番", "二番"]),
                || true,
                |_| panic!("unexpected caption"),
            );
            assert!(result.is_err());
            assert!(t.cache.is_empty());
        }
    }

    #[test]
    fn chapter_reset_clears_exact_matches_and_prompt_examples() {
        let mut t = Translator::new();
        let key = (
            Provider::Qwen,
            "ja",
            Target::Russian,
            "美和子ちゃん".to_owned(),
        );
        t.remember(key.clone(), "Мивако".to_owned());
        let context = |t: &Translator| t.chapter.context("ja", Target::Russian, &["美和子です"]);
        assert!(context(&t).contains("Мивако"));
        t.reset_chapter();
        assert!(context(&t).is_empty());
        assert!(t.chapter.lookup(&key).is_none() && t.cache.is_empty() && t.order.is_empty());
    }

    #[test]
    fn scrolling_keeps_the_gpu_load_until_reading_stops() {
        let (jobs, _rx) = mpsc::sync_channel(1);
        let (_tx, events) = mpsc::channel();
        let worker = Worker::from_channels(jobs, events);
        worker.prepare(Provider::Qwen);
        worker.cancel();
        worker.cancel();
        assert!(worker.gpu.load(Ordering::Acquire));
        worker.stop_gpu_load();
        assert!(!worker.gpu.load(Ordering::Acquire));
    }

    #[test]
    fn ocr_error_finishes_the_job_and_the_worker_accepts_the_next_frame() {
        let worker = Worker::start(stub(1, |_| ok("Жди")));
        let submit = |gray| {
            let id = worker.cancel();
            assert!(worker.submit(Job {
                provider: Provider::MyMemory,
                id,
                frame: Frame {
                    gray,
                    w: 350,
                    h: 120,
                    bgr: Vec::new()
                },
                lang: Language::English,
                target: Target::Russian,
            }));
            id
        };
        let next = || worker.events.recv_timeout(Duration::from_secs(8)).unwrap();
        let failed = submit(Vec::new());
        let (id, event) = next();
        assert_eq!(failed, id);
        let Progress::Done(Err(error)) = event else {
            panic!("expected an OCR error");
        };
        assert!(
            error.to_string().contains(tr("shortcut", "клавиш")),
            "{error}"
        );
        let new = submit(include_bytes!("../tests/fixtures/en.gray").to_vec());
        let (id, event) = next();
        assert_eq!(id, new);
        assert!(matches!(event, Progress::Caption(c) if c.text == "Жди"));
        assert!(matches!(next(), (id, Progress::Done(Ok(()))) if id == new));
    }

    #[test]
    fn short_replies_keep_punctuation_and_only_match_whole_lines() {
        let ru = |s| short_reply(Language::Vertical, Target::Russian, s);
        assert_eq!(ru("へへえ…!").as_deref(), Some("Д-да…!"));
        assert_eq!(ru("はい？").as_deref(), Some("Да?"));
        assert_eq!(ru("え〜？").as_deref(), Some("Э-э?"));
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
    #[ignore = "Needs the installed English to Russian model"]
    fn skip_invalid_local_line() {
        let _scene = crate::scene::Scene::new().unwrap();
        let mut translator = Translator::new();
        translator.endpoint = String::new();
        let mut page = page(&[" ", "Wait for me!"]);
        page.provider = Provider::Opus;
        page.lang = Language::English;
        let mut output = Vec::new();
        let err = translator
            .translate(&page, || true, |c| output.push(c.text))
            .unwrap_err();
        assert!(err.is::<InvalidLine>());
        assert_eq!(output.len(), 1);
        assert!(output[0].contains("меня"));
        assert_eq!(translator.cache.len(), 1);
    }

    #[test]
    #[ignore = "Requires wave.bgra, Qwen3 and an NVIDIA GPU"]
    fn measure_qwen() {
        let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
        let data = std::fs::read(dir.join("wave.bgra")).unwrap();
        let job = Job {
            id: 1,
            provider: Provider::Qwen,
            frame: Frame::from_pixels(1109, 799, &data, true),
            lang: Language::Vertical,
            target: Target::Russian,
        };
        let mut t = Translator::new();
        t.endpoint = String::new();
        for pass in 1..=2 {
            let start = std::time::Instant::now();
            let captions = crate::scan::Scanner::default().scan(&job, || true).unwrap();
            println!("Pass {pass}, OCR {:?}", start.elapsed());
            let p = Page {
                id: job.id,
                provider: job.provider,
                lang: job.lang,
                target: job.target,
                captions,
            };
            let mut shown = 0;
            t.translate(
                &p,
                || true,
                |c| {
                    let source = p
                        .captions
                        .iter()
                        .find(|line| line.ink.x == c.ink.x && line.ink.y == c.ink.y)
                        .unwrap();
                    println!("{:?} {} -> {}", start.elapsed(), source.text, c.text);
                    shown += 1;
                },
            )
            .unwrap();
            assert_eq!(shown, p.captions.len());
            t.reset_chapter();
        }
    }

    #[test]
    fn engines_do_not_share_translations() {
        let mut translator = Translator::new();
        let mut page = Page {
            id: 1,
            provider: Provider::Opus,
            lang: Language::English,
            target: Target::Russian,
            captions: vec![Caption {
                text: "Ready?".into(),
                ink: Area::default(),
                rect: Area::default(),
                dark: false,
                style: crate::scan::Style::Bubble,
            }],
        };
        for (engine, translation) in [
            (Provider::Opus, "Готов?"),
            (Provider::MyMemory, "Готовы?"),
            (Provider::Qwen, "Готова?"),
        ] {
            translator.cache.insert(
                (engine, "en", Target::Russian, "Ready?".into()),
                translation.to_owned(),
            );
        }
        let mut output = Vec::new();
        for provider in [Provider::Opus, Provider::MyMemory, Provider::Qwen] {
            page.provider = provider;
            translator
                .translate(&page, || true, |c| output.push(c.text))
                .unwrap();
        }
        assert_eq!(output, ["Готов?", "Готовы?", "Готова?"]);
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
        assert!(
            parse(br#"{"responseStatus":200,"responseData":{"translatedText":"a\u0000b"}}"#)
                .is_err()
        );
        assert_eq!(
            parse(br#"{"responseStatus":200,"responseData":{"translatedText":"A &amp; B"}}"#)
                .unwrap(),
            "A & B"
        );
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
