use crate::locale::tr;
use windows_sys::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub mods: u32,
    pub key: u16,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self {
            mods: MOD_CONTROL | MOD_ALT,
            key: b'R' as u16,
        }
    }
}

fn key_name(key: u16) -> Option<String> {
    Some(match key {
        VK_F1..=VK_F24 => format!("F{}", key - VK_F1 + 1),
        VK_A..=VK_Z | VK_0..=VK_9 => (key as u8 as char).to_string(),
        VK_NUMPAD0..=VK_NUMPAD9 => format!("Num{}", key - VK_NUMPAD0),
        VK_ADD => "Num+".into(),
        VK_SUBTRACT => "Num-".into(),
        VK_MULTIPLY => "Num*".into(),
        VK_DIVIDE => "Num/".into(),
        VK_UP => "↑".into(),
        VK_DOWN => "↓".into(),
        VK_RIGHT => "→".into(),
        VK_LEFT => "←".into(),
        VK_HOME => "Home".into(),
        VK_END => "End".into(),
        VK_INSERT => "Ins".into(),
        VK_DELETE => "Del".into(),
        VK_PRIOR => "PgUp".into(),
        VK_NEXT => "PgDn".into(),
        VK_SPACE => "Space".into(),
        VK_OEM_COMMA => ",".into(),
        VK_OEM_PERIOD => ".".into(),
        VK_OEM_MINUS => "-".into(),
        VK_OEM_PLUS => "=".into(),
        VK_OEM_1 => ";".into(),
        VK_OEM_2 => "/".into(),
        VK_OEM_3 => "`".into(),
        VK_OEM_4 => "[".into(),
        VK_OEM_6 => "]".into(),
        _ => return None,
    })
}

impl Shortcut {
    pub fn chapter() -> Self {
        Self {
            mods: MOD_CONTROL | MOD_ALT,
            key: VK_N,
        }
    }
    pub fn new(mods: u32, key: u16) -> Option<Self> {
        if mods & !(MOD_CONTROL | MOD_ALT | MOD_SHIFT) != 0
            || key == VK_F12
            || (key == VK_F4 && mods & MOD_ALT != 0)
            || (mods & (MOD_CONTROL | MOD_ALT) == 0 && !(VK_F1..=VK_F24).contains(&key))
            || (mods == (MOD_CONTROL | MOD_ALT) && matches!(key, VK_S | VK_X | VK_Z))
        {
            return None;
        }
        key_name(key)?;
        Some(Self { mods, key })
    }

    pub fn current_modifiers() -> u32 {
        let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
        let mut mods = 0;
        if down(VK_CONTROL) {
            mods |= MOD_CONTROL;
        }
        if down(VK_MENU) {
            mods |= MOD_ALT;
        }
        if down(VK_SHIFT) {
            mods |= MOD_SHIFT;
        }
        if down(VK_LWIN) || down(VK_RWIN) {
            mods |= MOD_WIN;
        }
        mods
    }

    pub fn name(self) -> String {
        let mut name = String::new();
        for (modifier, label) in [
            (MOD_CONTROL, "Ctrl+"),
            (MOD_ALT, "Alt+"),
            (MOD_SHIFT, "Shift+"),
        ] {
            if self.mods & modifier != 0 {
                name.push_str(label);
            }
        }
        name.push_str(&key_name(self.key).unwrap_or_default());
        name
    }
}

pub struct Registration {
    window: HWND,
    id: i32,
}

pub const SLOT_A: usize = 400;
pub const SLOT_B: usize = 401;
pub const CHAPTER_A: usize = 402;
pub const CHAPTER_B: usize = 403;
pub const NEXT_PART: usize = 404;

impl Registration {
    pub fn parts(window: HWND) -> Option<(Self, String)> {
        for mods in [
            MOD_CONTROL | MOD_ALT,
            MOD_CONTROL | MOD_SHIFT,
            MOD_ALT | MOD_SHIFT,
        ] {
            let shortcut = Shortcut {
                mods,
                key: VK_SPACE,
            };
            if let Ok(binding) = Self::register(window, shortcut, None, NEXT_PART) {
                return Some((binding, shortcut.name()));
            }
        }
        None
    }
    pub fn bind(window: HWND, key: Shortcut, old: Option<&Self>) -> Result<Self, &'static str> {
        Self::register(window, key, old, SLOT_A)
    }
    pub fn chapter(window: HWND, key: Shortcut, old: Option<&Self>) -> Result<Self, &'static str> {
        Self::register(window, key, old, CHAPTER_A)
    }
    fn register(
        window: HWND,
        key: Shortcut,
        old: Option<&Self>,
        base: usize,
    ) -> Result<Self, &'static str> {
        let id = if old.is_some_and(|r| r.id == base as i32) {
            base + 1
        } else {
            base
        } as i32;
        if unsafe { RegisterHotKey(window, id, key.mods | MOD_NOREPEAT, key.key as u32) } == 0 {
            return Err(tr(
                "Shortcut unavailable. Choose another.",
                "Сочетание занято. Выберите другое.",
            ));
        }
        Ok(Self { window, id })
    }

    pub fn accepts(&self, id: usize) -> bool {
        self.id as usize == id
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            UnregisterHotKey(self.window, self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allows_function_keys_and_chords_without_swallowing_typing() {
        assert_eq!(Shortcut::default().name(), "Ctrl+Alt+R");
        assert_eq!(Shortcut::new(0, VK_F8).unwrap().name(), "F8");
        assert_eq!(
            Shortcut::new(MOD_CONTROL | MOD_SHIFT, VK_T).unwrap().name(),
            "Ctrl+Shift+T"
        );
        for (mods, key) in [
            (0, VK_A),
            (MOD_SHIFT, VK_SPACE),
            (MOD_ALT, VK_F4),
            (MOD_CONTROL | MOD_ALT, VK_S),
            (MOD_WIN, VK_T),
            (0, VK_F12),
        ] {
            assert!(Shortcut::new(mods, key).is_none());
        }
    }
}
