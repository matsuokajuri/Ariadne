//! Ariadne 里选过的语言、主题和玻璃，这里也照着来；没装过就都是默认的。只读，不写。

use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;

/// 名字和 `app/ariadne/src/settings.rs` 存下来的一样。
#[derive(Deserialize)]
#[serde(default)]
pub struct Settings {
    lang: String,
    theme: u8,
    pub mica: bool,
    pub panes: u8,
    pub moves: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            lang: String::new(),
            theme: 0,
            mica: true,
            panes: 0,
            moves: true,
        }
    }
}

impl Settings {
    pub fn language(&self) -> &'static ariadne_lang::Lang {
        ariadne_lang::by_tag(&self.lang).unwrap_or_else(ariadne_lang::system)
    }

    /// 浅色还是深色；跟着系统就是 `None`。
    pub fn light(&self) -> Option<bool> {
        match self.theme {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
}

static NOW: OnceLock<Settings> = OnceLock::new();

/// `data` 是 Ariadne 放设置的文件夹。
pub fn load(data: &Path) {
    let text = std::fs::read_to_string(data.join("settings.json")).unwrap_or_default();
    let _ = NOW.set(serde_json::from_str(&text).unwrap_or_default());
}

pub fn now() -> &'static Settings {
    NOW.get_or_init(Settings::default)
}
