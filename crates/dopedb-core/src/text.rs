//! Words shown to people, always written in both languages at once.
//!
//! Everything the core can say to a person carries Korean and English together,
//! so a sentence can never exist in only one of them. The app picks the language
//! of its settings; the command line and AI tools always read English.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Ko,
    #[default]
    En,
}

impl Lang {
    /// Pick the text for this language.
    pub fn pick<T>(self, ko: T, en: T) -> T {
        match self {
            Self::Ko => ko,
            Self::En => en,
        }
    }

    pub fn as_str(self) -> &'static str {
        self.pick("ko", "en")
    }

    /// `ko`, `ko-KR`, `ko_KR.UTF-8` are Korean; anything else reads English.
    pub fn from_locale(locale: &str) -> Self {
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("ko") {
            Self::Ko
        } else {
            Self::En
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Text {
    pub ko: String,
    pub en: String,
}

impl Text {
    pub fn new(ko: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            ko: ko.into(),
            en: en.into(),
        }
    }

    /// Text that reads the same in both languages, such as a server's own message.
    pub fn same(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            ko: text.clone(),
            en: text,
        }
    }

    /// This text with another sentence below it.
    pub fn then(&self, next: &Self) -> Self {
        Self::new(
            format!("{}\n{}", self.ko, next.ko),
            format!("{}\n{}", self.en, next.en),
        )
    }

    pub fn get(&self, lang: Lang) -> &str {
        lang.pick(&self.ko, &self.en)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.en)
    }
}

/// `text!("한국어 {name}", "English {name}")` with captured arguments.
#[macro_export]
macro_rules! text {
    ($ko:literal, $en:literal $(,)?) => {
        $crate::text::Text::new(format!($ko), format!($en))
    };
}
