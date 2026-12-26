use crate::hotkey::Shortcut;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

static RUSSIAN: AtomicBool = AtomicBool::new(false);
pub fn tr(en: &'static str, ru: &'static str) -> &'static str {
    if RUSSIAN.load(Ordering::Relaxed) {
        ru
    } else {
        en
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    English,
    Russian,
}
impl Target {
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    MyMemory,
    Opus,
    Qwen,
}

impl Provider {
    fn code(self) -> &'static str {
        match self {
            Self::Opus => "local",
            Self::Qwen => "qwen3-4b",
            Self::MyMemory => "mymemory",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Clean,
    Native,
    #[default]
    Overlay,
}
impl Mode {
    pub const ALL: [Self; 3] = [Self::Clean, Self::Native, Self::Overlay];
    pub fn name(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Native => "Native",
            Self::Overlay => "Overlay",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Face {
    #[default]
    Segoe,
    Comic,
    Georgia,
}
impl Face {
    pub const ALL: [Self; 3] = [Self::Segoe, Self::Comic, Self::Georgia];
    pub fn name(self) -> &'static str {
        match self {
            Self::Segoe => "Segoe UI",
            Self::Comic => "Comic Sans MS",
            Self::Georgia => "Georgia",
        }
    }
}
#[derive(Clone, Copy)]
pub struct Settings {
    pub manual: bool,
    pub shortcut: Shortcut,
    pub chapter_key: Shortcut,
    pub mode: Mode,
    pub font: Face,
    pub provider: Provider,
    pub interface: usize,
    pub target: Target,
    pub source: usize,
}
fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"RustTranslate\settings.json"))
}
fn system_ru() -> bool {
    unsafe { GetUserDefaultUILanguage() & 0x3ff == 0x19 }
}
impl Settings {
    fn parse(value: Value, ru: bool) -> Self {
        let target = match value["target"].as_str() {
            Some("ru") => Target::Russian,
            Some("en") => Target::English,
            _ if ru => Target::Russian,
            _ => Target::English,
        };
        let interface = match value["interface"].as_str() {
            Some("en") => 1,
            Some("ru") => 2,
            _ => 0,
        };
        let source = value["source"]
            .as_u64()
            .filter(|n| *n < 5 && (*n != 0 || target != Target::English))
            .unwrap_or(4) as usize;
        let read_key = |name: &str| {
            Shortcut::new(
                u32::try_from(value[name]["modifiers"].as_u64()?).ok()?,
                u16::try_from(value[name]["key"].as_u64()?).ok()?,
            )
        };
        let shortcut = read_key("shortcut").unwrap_or_default();
        let chapter_key = read_key("chapter_key")
            .filter(|key| *key != shortcut)
            .unwrap_or_else(|| {
                if shortcut == Shortcut::chapter() {
                    Shortcut::default()
                } else {
                    Shortcut::chapter()
                }
            });
        Self {
            manual: value["manual"].as_bool().unwrap_or(false),
            shortcut,
            chapter_key,
            mode: Mode::ALL
                .into_iter()
                .find(|m| Some(m.name()) == value["mode"].as_str())
                .unwrap_or_default(),
            font: Face::ALL
                .into_iter()
                .find(|m| Some(m.name()) == value["font"].as_str())
                .unwrap_or_default(),
            provider: match value["engine"].as_str() {
                Some("mymemory") => Provider::MyMemory,
                Some("local") => Provider::Opus,
                Some("qwen3-4b") => Provider::Qwen,
                _ if crate::local::missing(Provider::Opus, crate::ui::LANGS[source], target)
                    == 0 =>
                {
                    Provider::Opus
                }
                _ => Provider::MyMemory,
            },
            interface,
            target,
            source,
        }
    }
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::parse(Value::Null, false);
        }
        let config = path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let settings = Self::parse(config, system_ru());
        settings.apply();
        settings
    }
    pub fn apply(self) {
        RUSSIAN.store(
            match self.interface {
                1 => false,
                2 => true,
                _ => system_ru(),
            },
            Ordering::Relaxed,
        );
    }
    pub fn save(self) -> anyhow::Result<()> {
        if cfg!(test) {
            return Ok(());
        }
        let file = path().ok_or_else(|| anyhow::anyhow!("LOCALAPPDATA"))?;
        self.save_to(file)
    }

    fn save_to(self, file: PathBuf) -> anyhow::Result<()> {
        let root = file.parent().unwrap();
        std::fs::create_dir_all(root)?;
        let tmp = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer_pretty(
            tmp.as_file(),
            &json!({"interface":(["system","en","ru"][self.interface]),"target":self.target.code(),"source":self.source,
                "manual":self.manual, "shortcut":{"modifiers":self.shortcut.mods,"key":self.shortcut.key},
                "chapter_key":{"modifiers":self.chapter_key.mods,"key":self.chapter_key.key},
                "mode":self.mode.name(),"font":self.font.name(),"engine": self.provider.code()}),
        )?;
        tmp.persist(file)?;
        Ok(())
    }
}

#[test]
fn respects_explicit_language_and_rejects_bad_source() {
    let legacy = Settings::parse(json!({"shortcut":{"modifiers":0,"key":65}}), false);
    assert!(!legacy.manual);
    assert_eq!(legacy.shortcut, Shortcut::default());
    assert_eq!(Settings::parse(Value::Null, true).target, Target::Russian);
    assert_eq!(Settings::parse(Value::Null, false).target, Target::English);
    let s = Settings::parse(json!({"interface":"en","target":"ru","source":999}), true);
    assert_eq!((s.interface, s.target, s.source), (1, Target::Russian, 4));
    assert_eq!(legacy.chapter_key, Shortcut::chapter());
    for (name, provider) in [
        ("local", Provider::Opus),
        ("mymemory", Provider::MyMemory),
        ("qwen3-4b", Provider::Qwen),
    ] {
        assert_eq!(
            Settings::parse(json!({"engine":name}), true).provider,
            provider
        );
    }
    let s = Settings::parse(json!({"source":0,"target":"en"}), true);
    assert_eq!((s.target, s.source), (Target::English, 4));
}

#[test]
fn language_preferences_round_trip_in_an_isolated_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("settings.json");
    for (interface, source, target) in [(1, 0, Target::Russian), (2, 3, Target::English)] {
        let provider = if interface == 1 {
            Provider::Qwen
        } else {
            Provider::Opus
        };
        Settings {
            manual: true,
            shortcut: Shortcut::new(0, 119).unwrap(),
            chapter_key: Shortcut::new(0, 120).unwrap(),
            mode: Mode::Native,
            font: Face::Comic,
            provider,
            interface,
            source,
            target,
        }
        .save_to(file.clone())
        .unwrap();
        let value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let saved = Settings::parse(value, false);
        assert!(saved.manual);
        assert_eq!(saved.shortcut.name(), "F8");
        assert_eq!(saved.chapter_key.name(), "F9");
        assert_eq!(saved.provider, provider);
        assert_eq!((saved.mode, saved.font), (Mode::Native, Face::Comic));
        assert_eq!(
            (saved.interface, saved.source, saved.target),
            (interface, source, target)
        );
    }
}
