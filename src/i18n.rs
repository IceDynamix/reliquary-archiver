//! The window's text in the user's language, with [`formatjs_intl`].
//!
//! A message has an id and its English where it's used, and is written in ICU MessageFormat:
//!
//! ```ignore
//! format_message!(intl, id: "status.reading.title", default_message: "Reading UID {uid}…", values: { uid: u64::from(uid) })
//! ```
//!
//! `locales/en.json` lists them all for translators. It's written from the source, never by hand, by
//! `UPDATE_LOCALES=1 cargo test i18n`. The tests fail when it's out of date, and on a translation
//! that couldn't be shown.
//!
//! A message without a translation is shown in English. Logs are always in [`english`].

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

pub use formatjs_intl::{Intl, format_message};
use formatjs_intl::{IntlCache, MessageCatalog};
use icu::calendar::Gregorian;
use icu::datetime::FixedCalendarDateTimeFormatter;
use icu::datetime::fieldsets::MD;
use icu::datetime::input::Date;
use icu::decimal::DecimalFormatter;
use icu::decimal::input::Decimal;
use icu::list::options::{ListFormatterOptions, ListLength};
use icu::list::{ListFormatter, ListFormatterPreferences};

#[cfg(debug_assertions)]
mod pseudo;
#[cfg(test)]
mod tests;

/// The language the messages in the source are in
const SOURCE: &str = "en";

pub struct Language {
    /// Its BCP 47 tag, such as `zh-CN`
    pub tag: &'static str,
    /// What it calls itself
    pub name: &'static str,
    /// Its file in `locales`
    catalog: &'static str,
    /// Its file in `locales/names`, which `locales/names.py` writes
    items: &'static str,
}

#[allow(unused_macros)]
macro_rules! language {
    ($tag:literal, $name:literal) => {
        Language {
            tag: $tag,
            name: $name,
            catalog: include_str!(concat!("../locales/", $tag, ".json")),
            items: include_str!(concat!("../locales/names/", $tag, ".json")),
        }
    };
}

/// The languages there are translations to. Adding one takes its two files and a line here:
/// `language!("de", "Deutsch")`
const TRANSLATIONS: &[Language] = &[];

/// A message in a file in `locales`, in the format Crowdin calls Chrome JSON
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Entry {
    message: String,
    /// What a translator should know about it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

static CATALOG: LazyLock<Arc<MessageCatalog>> = LazyLock::new(|| {
    let mut catalog = MessageCatalog::new();
    // Empty: the English is in the source
    catalog.insert(SOURCE, HashMap::new()).expect("a valid tag");
    for language in TRANSLATIONS {
        let entries: HashMap<String, Entry> = serde_json::from_str(language.catalog).expect("the tests read every catalog");
        let messages = entries.into_iter().map(|(id, entry)| (id, entry.message)).collect();
        catalog.insert(language.tag, messages).expect("a valid tag");
    }
    #[cfg(debug_assertions)]
    catalog.insert_precompiled(pseudo::TAG, pseudo::messages()).expect("a valid tag");
    Arc::new(catalog)
});

/// Messages in the language closest to `tag` that there is, English if none is close
pub fn for_language(tag: &str) -> Intl {
    static CACHE: LazyLock<Arc<IntlCache>> = LazyLock::new(Arc::default);
    let intl = |tag| Intl::try_new([tag], SOURCE, CATALOG.clone(), CACHE.clone());
    intl(tag).or_else(|_| intl(SOURCE)).expect("English is always there")
}

/// Messages in English, for the logs
pub fn english() -> &'static Intl {
    static ENGLISH: LazyLock<Intl> = LazyLock::new(|| for_language(SOURCE));
    &ENGLISH
}

/// The language the system is in
pub fn system_language() -> String {
    sys_locale::get_locale().unwrap_or_else(|| SOURCE.into())
}

/// The languages to pick from, by tag and name. Debug builds have an accented English too, which
/// tells messages from text that isn't one yet
pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    let languages = std::iter::once((SOURCE, "English")).chain(TRANSLATIONS.iter().map(|language| (language.tag, language.name)));
    #[cfg(debug_assertions)]
    let languages = languages.chain([(pseudo::TAG, pseudo::NAME)]);
    languages
}

/// What the game calls a character or light cone in `intl`'s language, if that isn't English
pub fn item_name(intl: &Intl, item_id: u32) -> Option<&'static str> {
    static NAMES: LazyLock<HashMap<&str, HashMap<u32, String>>> = LazyLock::new(|| {
        let names = |language: &Language| serde_json::from_str(language.items).expect("the tests read every file of names");
        TRANSLATIONS.iter().map(|language| (language.tag, names(language))).collect()
    });
    NAMES.get(intl.locale().to_string().as_str())?.get(&item_id).map(String::as_str)
}

/// A whole number the way `intl`'s language groups its digits, 7418 as 7,418 in English
pub fn number(intl: &Intl, n: impl Into<Decimal>) -> String {
    let n = n.into();
    match DecimalFormatter::try_new(intl.locale().into(), Default::default()) {
        Ok(formatter) => formatter.format_to_string(&n),
        Err(_) => n.to_string(),
    }
}

/// A number to one decimal place, `71.3` in English
pub fn tenths(intl: &Intl, n: f64) -> String {
    let n = format!("{n:.1}");
    n.parse::<Decimal>().map_or(n, |n| number(intl, n))
}

/// A day without its year the way `intl`'s language writes it, `Mar 5` in English
pub fn month_day(intl: &Intl, day: jiff::civil::Date) -> String {
    let formatter = FixedCalendarDateTimeFormatter::<Gregorian, _>::try_new(intl.locale().into(), MD::medium());
    match (
        formatter,
        Date::try_new_gregorian(day.year().into(), day.month() as u8, day.day() as u8),
    ) {
        (Ok(formatter), Ok(date)) => formatter.format(&date).to_string(),
        _ => day.strftime("%m-%d").to_string(),
    }
}

/// `items` in a row the way `intl`'s language lists them, `a, b, c` in English
pub fn list(intl: &Intl, items: &[String]) -> String {
    let options = ListFormatterOptions::default().with_length(ListLength::Narrow);
    match ListFormatter::try_new_and(ListFormatterPreferences::from(intl.locale()), options) {
        Ok(formatter) => formatter.format_to_string(items.iter()),
        Err(_) => items.join(", "),
    }
}
