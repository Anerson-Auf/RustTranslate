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
#[derive(Clone, Copy)]
pub struct Settings {
    pub local: bool,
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
            .filter(|n| *n < 4 && (*n != 0 || target != Target::English))
            .unwrap_or(1) as usize;
        Self {
            local: match value["engine"].as_str() {
                Some("mymemory") => false,
                Some("local") => true,
                _ => crate::local::missing(crate::ui::LANGS[source], target) == 0,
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
                "engine": if self.local {"local"} else {"mymemory"}}),
        )?;
        tmp.persist(file)?;
        Ok(())
    }
}

#[test]
fn respects_explicit_language_and_rejects_bad_source() {
    assert_eq!(Settings::parse(Value::Null, true).target, Target::Russian);
    assert_eq!(Settings::parse(Value::Null, false).target, Target::English);
    let s = Settings::parse(json!({"interface":"en","target":"ru","source":999}), true);
    assert_eq!((s.interface, s.target, s.source), (1, Target::Russian, 1));
    assert!(Settings::parse(json!({"engine":"local"}), true).local);
    assert!(!Settings::parse(json!({"engine":"mymemory"}), false).local);
    let s = Settings::parse(json!({"source":0,"target":"en"}), true);
    assert_eq!((s.target, s.source), (Target::English, 1));
}

#[test]
fn language_preferences_round_trip_in_an_isolated_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("settings.json");
    for (interface, source, target) in [(1, 0, Target::Russian), (2, 3, Target::English)] {
        Settings {
            local: interface == 1,
            interface,
            source,
            target,
        }
        .save_to(file.clone())
        .unwrap();
        let value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let saved = Settings::parse(value, false);
        assert_eq!(saved.local, interface == 1);
        assert_eq!(
            (saved.interface, saved.source, saved.target),
            (interface, source, target)
        );
    }
}
