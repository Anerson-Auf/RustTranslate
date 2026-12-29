use crate::regions::Frame;
use anyhow::{Context, Result, ensure};
use libloading::os::windows::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, Library,
};
use std::ffi::{CStr, CString, c_char, c_void};

pub const REPLY_PUNCTUATION: [char; 8] = ['。', '！', '!', '?', '？', '…', '.', '・'];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Auto,
    English,
    Japanese,
    Vertical,
    Korean,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::English => "en",
            Self::Korean => "ko",
            _ => "ja",
        }
    }
    fn model(self) -> &'static CStr {
        match self {
            Self::Auto => c"eng+kor+jpn",
            Self::English => c"eng",
            Self::Japanese => c"jpn",
            Self::Vertical => c"jpn_vert",
            Self::Korean => c"kor",
        }
    }
    pub fn accepts(self, c: char) -> bool {
        match self {
            Self::Auto => {
                c.is_ascii_alphabetic() || Self::Japanese.accepts(c) || Self::Korean.accepts(c)
            }
            Self::English => c.is_ascii_alphabetic(),
            Self::Korean => matches!(c,'가'..='힣'|'ㄱ'..='ㅎ'|'ㅏ'..='ㅣ'),
            _ => matches!(c,'ぁ'..='ヿ'|'一'..='龯'),
        }
    }
    pub fn valid_text(self, text: &str, chars_per_letter: usize) -> bool {
        if text.len() > 500 {
            return false;
        }
        if self.code() == "ja" {
            let stem = text.trim_end_matches(REPLY_PUNCTUATION);
            // Wave dashes are outside the kana range. Keep the dictionary's one-kana replies.
            if (stem == "え" && stem != text)
                || matches!(
                    stem,
                    "え〜" | "エ〜" | "え～" | "あ〜" | "ア〜" | "お〜" | "オ〜"
                )
            {
                return true;
            }
        }
        let letters = text.chars().filter(|&c| self.accepts(c)).count();
        letters >= 2 && letters * chars_per_letter >= text.chars().count()
    }
}

type Api = *mut c_void;
pub struct Engine {
    _dll: Library,
    api: Api,
    pub lang: Language,
    image: unsafe extern "C" fn(Api, *const u8, i32, i32, i32, i32),
    read: unsafe extern "C" fn(Api) -> *mut c_char,
    confidence: unsafe extern "C" fn(Api) -> i32,
    free: unsafe extern "C" fn(*mut c_char),
    delete: unsafe extern "C" fn(Api),
}

impl Engine {
    pub fn new(lang: Language) -> Result<Self> {
        let path = if cfg!(debug_assertions) || cfg!(test) {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime")
        } else {
            std::env::current_exe()?.with_file_name("runtime")
        };
        Self::load(lang, &path, &path.join("tessdata"))
    }

    fn load(lang: Language, path: &std::path::Path, models: &std::path::Path) -> Result<Self> {
        let data = CString::new(models.to_string_lossy().as_bytes())?;
        unsafe {
            let dll = Library::load_with_flags(
                path.join("tesseract50.dll"),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .context("Переустановите компоненты OCR и Visual C++ x64")?;
            let create = *dll.get::<unsafe extern "C" fn() -> Api>(b"TessBaseAPICreate")?;
            let init = *dll.get::<unsafe extern "C" fn(Api, *const c_char, *const c_char) -> i32>(
                b"TessBaseAPIInit3",
            )?;
            let mode = *dll.get::<unsafe extern "C" fn(Api, i32)>(b"TessBaseAPISetPageSegMode")?;
            let engine = Self {
                image: *dll.get(b"TessBaseAPISetImage")?,
                read: *dll.get(b"TessBaseAPIGetUTF8Text")?,
                confidence: *dll.get(b"TessBaseAPIMeanTextConf")?,
                free: *dll.get(b"TessDeleteText")?,
                delete: *dll.get(b"TessBaseAPIDelete")?,
                api: create(),
                lang,
                _dll: dll,
            };
            ensure!(!engine.api.is_null(), "Не удалось запустить OCR");
            ensure!(
                init(engine.api, data.as_ptr(), lang.model().as_ptr()) == 0,
                "Переустановите языковые модели"
            );
            mode(engine.api, if lang == Language::Vertical { 5 } else { 6 });
            Ok(engine)
        }
    }

    pub fn recognize(&self, frame: &Frame) -> Result<Option<String>> {
        ensure!(
            frame.w != 0 && frame.h != 0 && frame.w.checked_mul(frame.h) == Some(frame.gray.len()),
            "Invalid OCR input"
        );
        unsafe {
            (self.image)(
                self.api,
                frame.gray.as_ptr(),
                frame.w as _,
                frame.h as _,
                1,
                frame.w as _,
            );
            let raw = (self.read)(self.api);
            ensure!(!raw.is_null(), "Tesseract failed to read the image");
            let text = CStr::from_ptr(raw).to_str().map(str::to_owned);
            (self.free)(raw);
            let score = (self.confidence)(self.api);
            let text = text?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(if self.lang.code() == "ja" { "" } else { " " });
            let text = if self.lang == Language::Vertical {
                let mut value = text
                    .replace(":::", "…")
                    .replace("リリ!", "!!")
                    .replace("リ!", "!!");
                if value.ends_with('リ') && value.chars().any(|c| matches!(c, 'ぁ'..='ん')) {
                    value.pop();
                    value.push('!');
                }
                let tail = value.trim_start_matches(['へ', 'ヘ']);
                if value.len() - tail.len() >= "へへ".len()
                    && tail.trim_end_matches(['…', '!', '！', '?', '？', '。']) == "え"
                {
                    value = format!("へへ{tail}");
                }
                value
            } else {
                text
            };
            Ok((score >= 45 && self.lang.valid_text(&text, 4)).then_some(text))
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        if !self.api.is_null() {
            unsafe { (self.delete)(self.api) }
        }
    }
}

#[cfg(test)]
#[test]
fn loads_a_model_from_a_unicode_directory() {
    let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime");
    let models = tempfile::Builder::new()
        .prefix("Модели 日本語 ")
        .tempdir()
        .unwrap();
    std::fs::copy(
        runtime.join("tessdata/eng.traineddata"),
        models.path().join("eng.traineddata"),
    )
    .unwrap();
    let engine = Engine::load(Language::English, &runtime, models.path()).unwrap();
    let frame = Frame {
        w: 350,
        h: 120,
        gray: include_bytes!("../tests/fixtures/en.gray").to_vec(),
        bgr: Vec::new(),
    };
    assert!(engine.recognize(&frame).unwrap().unwrap().contains("WAIT"));
}

#[cfg(test)]
#[test]
#[ignore = "Requires a directory with raw 1200x1698 grayscale pages"]
fn manga() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let engine = Engine::new(Language::Vertical).unwrap();
    let mut total = 0;
    for n in 12..=21 {
        let gray = std::fs::read(dir.join(format!("{n}.gray"))).unwrap();
        let frame = Frame {
            bgr: Vec::new(),
            w: 1200,
            h: gray.len() / 1200,
            gray,
        };
        let now = std::time::Instant::now();
        let bubbles = frame.bubbles();
        let mut count = 0;
        for b in &bubbles {
            if let Some(text) = engine.recognize(&frame.crop(b)).unwrap() {
                println!("{n} {:?} {text}", b.ink);
                count += 1;
            }
        }
        total += count;
        println!("Page {n}: {count}/{} {:?}", bubbles.len(), now.elapsed());
    }
    assert!(total >= 20);
}
