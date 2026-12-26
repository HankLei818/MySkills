//! Translate application copy at the point of use. Values from user files,
//! identifiers, log text and model output are never passed through a catalog.
use std::{cell::Cell, collections::HashMap, fmt, fmt::Write, sync::LazyLock};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Zh,
    PtBr,
    Fr,
    Ko,
    Ja,
}

type Catalog = HashMap<String, String>;

macro_rules! catalog {
    ($name:ident, $path:literal) => {
        static $name: LazyLock<Catalog> = LazyLock::new(|| {
            serde_json::from_str(include_str!(concat!("../locales/", $path, ".json")))
                .expect("invalid bundled translations")
        });
    };
}

catalog!(EN, "en");
catalog!(PT_BR, "pt-BR");
catalog!(FR, "fr");
catalog!(KO, "ko");
catalog!(JA, "ja");

impl Locale {
    pub const ALL: [Self; 6] = [Self::En, Self::Zh, Self::PtBr, Self::Fr, Self::Ko, Self::Ja];

    pub fn from_code(code: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|loc| loc.code() == code)
            .unwrap_or_default()
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Zh => "zh-CN",
            Self::PtBr => "pt-BR",
            Self::Fr => "fr",
            Self::Ko => "ko",
            Self::Ja => "ja",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Zh => "简体中文",
            Self::PtBr => "Português (Brasil)",
            Self::Fr => "Français",
            Self::Ko => "한국어",
            Self::Ja => "日本語",
        }
    }

    fn catalog(self) -> Option<&'static Catalog> {
        match self {
            Self::En => Some(&EN),
            Self::Zh => None,
            Self::PtBr => Some(&PT_BR),
            Self::Fr => Some(&FR),
            Self::Ko => Some(&KO),
            Self::Ja => Some(&JA),
        }
    }
}

// Like the active palette, this is scoped to the current UI thread. Workers
// have no active locale and retain the original internal status strings.
thread_local! {
    static ACTIVE: Cell<Locale> = const { Cell::new(Locale::Zh) };
}

pub fn activate(locale: Locale) {
    ACTIVE.set(locale);
}

pub fn current() -> Locale {
    ACTIVE.get()
}

/// Legacy identifiers may contain labels from before localization. Compute
/// them in the source locale even when the UI is showing another language.
pub fn in_locale<T>(locale: Locale, f: impl FnOnce() -> T) -> T {
    struct Restore(Locale);
    impl Drop for Restore {
        fn drop(&mut self) {
            activate(self.0);
        }
    }
    let _restore = Restore(ACTIVE.replace(locale));
    f()
}

pub fn tr(source: &str) -> &str {
    current()
        .catalog()
        .and_then(|catalog| catalog.get(source))
        .map_or(source, String::as_str)
}

/// A missing project path has a fixed label in existing indexes. Never
/// translate the name of a project read from a client as a general UI string.
pub fn project(value: &str) -> &str {
    match value {
        "本地" | "本机会话" => tr(value),
        _ => value,
    }
}

/// Only walk the template. Text supplied for a slot is opaque, even when it
/// contains braces, UI labels or another person's language.
pub fn render(source: &str, args: &[fmt::Arguments<'_>]) -> String {
    let mut template = tr(source);
    let mut output = String::with_capacity(template.len() + args.len() * 8);
    for arg in args {
        let Some((prefix, rest)) = template.split_once('{') else {
            break;
        };
        let Some((_, next)) = rest.split_once('}') else {
            break;
        };
        output.push_str(prefix);
        output.write_fmt(*arg).expect("writing to a String");
        template = next;
    }
    output.push_str(template);
    output
}

#[macro_export]
macro_rules! msg {
    ($source:literal, $($arg:expr),+ $(,)?) => {
        $crate::i18n::render($source, &[$(format_args!("{}", $arg)),+])
    };
}

pub use crate::msg;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_ids_are_stable_and_unknown_preferences_use_english() {
        assert_eq!(Locale::from_code(""), Locale::En);
        assert_eq!(Locale::from_code("old-locale"), Locale::En);
        for locale in Locale::ALL {
            assert_eq!(Locale::from_code(locale.code()), locale);
        }
    }

    #[test]
    fn values_and_worker_threads_are_not_translated() {
        activate(Locale::En);
        let title = "{n} 技能 {x} / 名前";
        assert_eq!(msg!("{} {}!", title, 12), format!("{title} 12!"));
        assert_eq!(tr("语言"), "Language");
        assert_eq!(std::thread::spawn(|| tr("语言")).join().unwrap(), "语言");
        activate(Locale::Zh);
    }

    #[test]
    fn every_catalog_has_the_same_messages_and_preserves_slots() {
        fn slots(template: &str) -> Vec<&str> {
            template
                .split('{')
                .skip(1)
                .map(|s| s.split_once('}').expect("missing closing brace").0)
                .collect()
        }
        for locale in Locale::ALL {
            let Some(messages) = locale.catalog() else {
                continue;
            };
            assert_eq!(messages.len(), EN.len(), "{}", locale.code());
            for key in EN.keys() {
                let translated = messages
                    .get(key)
                    .unwrap_or_else(|| panic!("{} missing {key}", locale.code()));
                assert!(
                    !translated.trim().is_empty(),
                    "{} missing {key}",
                    locale.code()
                );
                assert_eq!(slots(key), slots(translated), "{} {key}", locale.code());
            }
        }
    }
}
