//! Collects the messages in the source and checks the files in `locales` against them.
//!
//! This scans the source's tokens instead of using FormatJS's own tool, which silently skips messages
//! inside other macros such as `vec![…]`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use formatjs_icu_messageformat_parser::types::{PluralType, ValidPluralRule};
use formatjs_icu_messageformat_parser::{ArgumentKind, MessageFormatElement, Parser, ParserOptions, message_arguments};
use icu::plurals::{PluralRuleType, PluralRules};
use proc_macro2::{TokenStream, TokenTree};

use super::*;

type Catalog = BTreeMap<String, Entry>;

/// The macros that define a message
const MACROS: [&str; 3] = ["format_message", "formatted_message", "message_descriptor"];

fn locales() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("locales")
}

/// Adds the messages in `source` to `found`, and any errors in them to `problems`
fn collect(source: TokenStream, file: &str, found: &mut Catalog, problems: &mut Vec<String>) {
    let tokens: Vec<TokenTree> = source.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else { continue };
        if let Some([TokenTree::Ident(name), TokenTree::Punct(bang)]) = i.checked_sub(2).map(|start| &tokens[start..i])
            && bang.as_char() == '!'
            && MACROS.iter().any(|m| name == m)
        {
            let at = format!("{file}:{}", name.span().start().line);
            let arguments: Vec<TokenTree> = group.stream().into_iter().collect();
            match (literal(&arguments, "id"), literal(&arguments, "default_message")) {
                (Some(id), Some(message)) => {
                    let description = literal(&arguments, "description");
                    problems.extend(problems_in_english(&message).map(|problem| format!("{at}: {id}: {problem}")));
                    let entry = Entry { message, description };
                    if found.get(&id).is_some_and(|other| *other != entry) {
                        problems.push(format!("{at}: {id} is another message's id too"));
                    }
                    found.insert(id, entry);
                }
                _ => problems.push(format!("{at}: a message needs its id and default_message written out")),
            }
        }
        collect(group.stream(), file, found, problems);
    }
}

/// The string given for `name: "…"` in a macro's arguments
fn literal(arguments: &[TokenTree], name: &str) -> Option<String> {
    arguments.windows(3).find_map(|window| match window {
        [TokenTree::Ident(ident), TokenTree::Punct(colon), TokenTree::Literal(value)] if ident == name && colon.as_char() == ':' => {
            Some(syn::parse_str::<syn::LitStr>(&value.to_string()).ok()?.value())
        }
        _ => None,
    })
}

fn parse(message: &str) -> Result<Vec<MessageFormatElement>, String> {
    if message.trim().is_empty() {
        return Err("is blank".into());
    }
    // An apostrophe before one of these escapes it, so a placeholder or number would show up as text
    if message
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\'' && b"{}#<>".contains(&pair[1]))
    {
        return Err("has ' right before one of {}#<>, which ICU takes for a quote. Use ’".into());
    }
    let options = ParserOptions {
        requires_other_clause: true,
        ..Default::default()
    };
    Parser::new(message, options)
        .parse()
        .map_err(|error| format!("isn't valid ICU: {error:?}"))
}

fn problems_in_english(message: &str) -> impl Iterator<Item = String> {
    // formatjs_intl trims and joins whitespace in the source, `locales/en.json` has to match
    let spaces = (message.split_whitespace().collect::<Vec<_>>().join(" ") != message).then(|| "has extra whitespace".into());
    parse(message).err().into_iter().chain(spaces)
}

/// The plural forms `language` uses for a number up to 1000 that the message doesn't have. Rarer ones,
/// such as French's `many` for a million, can be left out
fn missing_plurals(message: &[MessageFormatElement], language: &Locale) -> BTreeSet<String> {
    let mut missing = BTreeSet::new();
    for element in message {
        match element {
            MessageFormatElement::Plural(plural) => {
                let kind = match plural.plural_type {
                    PluralType::Cardinal => PluralRuleType::Cardinal,
                    PluralType::Ordinal => PluralRuleType::Ordinal,
                };
                let rules = PluralRules::try_new(language.into(), kind.into()).expect("every language has plural rules");
                for n in 0..=1000 {
                    if plural.options.contains_key(&ValidPluralRule::Exact(format!("={n}"))) {
                        continue;
                    }
                    let form = format!("{:?}", rules.category_for(n - plural.offset)).to_lowercase();
                    if !plural.options.contains_key(&ValidPluralRule::from_str(&form)) {
                        missing.insert(format!("{{{}}} needs the plural form `{form}`", plural.value));
                    }
                }
                missing.extend(plural.options.values().flat_map(|option| missing_plurals(&option.value, language)));
            }
            MessageFormatElement::Select(select) => {
                missing.extend(select.options.values().flat_map(|option| missing_plurals(&option.value, language)));
            }
            MessageFormatElement::Tag(tag) => missing.extend(missing_plurals(&tag.children, language)),
            _ => {}
        }
    }
    missing
}

/// The errors in the translation to `tag`, compared to the messages in the source
fn problems_in_translation(tag: &str, source: &Catalog, translation: &Catalog) -> Vec<String> {
    let language: Locale = tag.parse().expect("a valid tag");
    let mut problems = Vec::new();
    for (id, entry) in translation {
        let Some(english) = source.get(id) else {
            problems.push(format!("{id}: there's no such message"));
            continue;
        };
        let (Ok(expected), given) = (parse(&english.message), parse(&entry.message)) else {
            continue;
        };
        match given {
            Err(problem) => problems.push(format!("{id}: {problem}")),
            Ok(given) => {
                problems.extend(missing_plurals(&given, &language).iter().map(|problem| format!("{id}: {problem}")));
                let (expected, given) = (message_arguments(&expected), message_arguments(&given));
                for (name, kinds) in &given {
                    match expected.get(name) {
                        None => problems.push(format!("{id}: the English has no {{{name}}}")),
                        // Any value works as a plain placeholder, but only numbers can be pluralized
                        Some(expected) if kinds.iter().any(|kind| *kind != ArgumentKind::Value && !expected.contains(kind)) => {
                            problems.push(format!("{id}: {{{name}}} is something else in the English"));
                        }
                        Some(_) => {}
                    }
                }
                let missing = expected.keys().filter(|name| !given.contains_key(*name));
                problems.extend(missing.map(|name| format!("{id}: leaves out {{{name}}}")));
            }
        }
    }
    problems
}

fn messages_in_source() -> (Catalog, Vec<String>) {
    fn read(dir: &Path, found: &mut Catalog, problems: &mut Vec<String>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                read(&path, found, problems);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                let tokens = source
                    .parse()
                    .unwrap_or_else(|error| panic!("couldn't read {}: {error}", path.display()));
                collect(tokens, &path.display().to_string(), found, problems);
            }
        }
    }
    let (mut found, mut problems) = (Catalog::new(), Vec::new());
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found, &mut problems);
    (found, problems)
}

fn catalog(messages: &[(&str, &str)]) -> Catalog {
    let entry = |message: &str| Entry {
        message: message.into(),
        description: None,
    };
    messages.iter().map(|(id, message)| (id.to_string(), entry(message))).collect()
}

#[test]
fn the_english_catalog_matches_the_source() {
    let (found, problems) = messages_in_source();
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));

    let path = locales().join("en.json");
    if std::env::var_os("UPDATE_LOCALES").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&found).unwrap() + "\n").unwrap();
    }
    let written: Catalog = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        written == found,
        "locales/en.json is out of date, write it with `UPDATE_LOCALES=1 cargo test --features gui i18n`"
    );
}

#[test]
fn every_translation_can_be_shown() {
    let (source, _) = messages_in_source();
    let mut files: Vec<String> = std::fs::read_dir(locales())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|tag| tag != SOURCE)
        .collect();
    let mut listed: Vec<&str> = TRANSLATIONS.iter().map(|language| language.tag).collect();
    files.sort();
    listed.sort();
    assert_eq!(files, listed, "the files in locales and TRANSLATIONS differ");

    for language in TRANSLATIONS {
        let names: HashMap<u32, String> = serde_json::from_str(language.items).unwrap();
        assert!(!names.is_empty(), "{} has no names", language.tag);
        let translation: Catalog = serde_json::from_str(language.catalog).unwrap();
        let problems = problems_in_translation(language.tag, &source, &translation);
        assert!(problems.is_empty(), "{}:\n{}", language.tag, problems.join("\n"));

        // Only visible with `--nocapture`, which CI uses
        let missing: Vec<&String> = source.keys().filter(|id| !translation.contains_key(*id)).collect();
        println!("{}: {} of {} translated", language.tag, source.len() - missing.len(), source.len());
        for id in missing {
            println!("  missing {id}");
        }
        // Some are the same in both languages, but many can mean that untranslated text was exported
        for (id, entry) in &source {
            if translation.get(id).is_some_and(|translated| translated.message == entry.message) {
                println!("  same as the English {id}");
            }
        }
    }
}

#[test]
fn messages_are_found_wherever_they_are() {
    let source = r#"
        #[cfg(windows)]
        fn a() { vec![pill(format_message!(intl, id: "in.vec", default_message: "It's \"on\"", description: "A switch"))]; }
        const B: MessageDescriptor = formatjs_intl::message_descriptor!(id: "path", default_message: "B");
        fn c() { format_message!(intl, default_message: "No id"); }
        fn d() { format_message!(intl, id: "path", default_message: "Not B"); }
        fn e() { format_message!(intl, id: "no.other", default_message: "{n, plural, one {#}}", values: { n: 1i64 }); }
        macro_rules! m { ($text:literal) => { format_message!(intl, id: "from.macro", default_message: $text) } }
    "#;
    let (mut found, mut problems) = (Catalog::new(), Vec::new());
    collect(source.parse().unwrap(), "a.rs", &mut found, &mut problems);

    assert_eq!(found["in.vec"].message, "It's \"on\"");
    assert_eq!(found["in.vec"].description.as_deref(), Some("A switch"));
    assert!(found.contains_key("path"));
    let lines: Vec<&str> = problems.iter().map(|problem| problem.split(' ').next().unwrap()).collect();
    assert_eq!(lines, ["a.rs:5:", "a.rs:6:", "a.rs:7:", "a.rs:8:"], "{problems:#?}");
}

#[test]
fn translations_that_would_go_wrong_are_caught() {
    let source = catalog(&[("count", "{n, number} pulls"), ("uid", "UID {uid}")]);
    let problems_in = |tag, id, message| problems_in_translation(tag, &source, &catalog(&[(id, message)])).len();
    let problems = |id, message| problems_in("de", id, message);

    assert_eq!(problems("count", "{n, plural, one {# Zug} other {# Züge}}"), 0);
    assert_eq!(problems("uid", "UID : {uid}"), 0);

    assert_eq!(problems("gone", "Weg"), 1);
    assert_eq!(problems("count", "{n, plural, one {# Zug}}"), 1, "no other");
    assert_eq!(problems("count", "{n, plural, one {# Zug"), 1, "cut short");
    assert_eq!(problems("count", "Züge"), 1, "leaves out n");
    assert_eq!(problems("uid", "{id} {uid}"), 1, "a value the English doesn't have");
    assert_eq!(
        problems("uid", "{uid, plural, one {#} other {#}}"),
        1,
        "a plural of what isn't a number"
    );
    assert_eq!(problems("uid", "l'{uid}"), 1, "a quoted brace");
    assert_eq!(problems("count", "{n, plural, one {#} other {l'# d'essai}}"), 1, "a quoted number");
    assert_eq!(problems("uid", ""), 1, "empty");
    assert_eq!(problems("uid", "  "), 1, "only spaces");

    assert_eq!(
        problems("count", "{n, plural, =1 {ein Zug} other {# Züge}}"),
        0,
        "=1 is all of German's one"
    );
    assert_eq!(problems("count", "{n, plural, other {# Züge}}"), 1, "no one");
    assert_eq!(problems_in("ja", "count", "{n, plural, other {#回}}"), 0);
    assert_eq!(
        problems_in("fr", "count", "{n, plural, one {# saut} other {# sauts}}"),
        0,
        "many is for millions"
    );
    assert_eq!(
        problems_in(
            "ru",
            "count",
            "{n, plural, one {# прыжок} few {# прыжка} many {# прыжков} other {# прыжка}}"
        ),
        0
    );
    assert_eq!(
        problems_in("ru", "count", "{n, plural, one {# прыжок} other {# прыжков}}"),
        2,
        "no few, no many"
    );
    assert_eq!(
        problems_in("ru", "count", "{n, plural, =1 {#} few {#} many {#} other {#}}"),
        1,
        "one is also for 21"
    );
}

#[test]
fn languages_fall_back_to_english() {
    for tag in ["en", "en-US", "tlh", "C", ""] {
        assert_eq!(for_language(tag).locale().to_string(), "en", "{tag:?}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn the_first_available_language_is_used() {
    let chosen = |tags: &[&str]| for_languages(tags).locale().to_string();
    assert_eq!(chosen(&["tlh", "en-XA", "en"]), "en-XA");
    assert_eq!(chosen(&["C", "", "en-XA"]), "en-XA", "invalid tags are skipped");
    assert_eq!(chosen(&["en-US", "en-XA"]), "en");
    assert_eq!(chosen(&[]), "en");
}

#[cfg(debug_assertions)]
#[test]
fn the_pseudo_locale_is_accented_and_longer() {
    let intl = for_language(pseudo::TAG);
    let pulls = format_message!(
        &intl,
        id: "warps.status.kept.short",
        default_message: "{total, plural, one {# pull} other {# pulls}}",
        values: { total: 2u64 },
    );
    assert_eq!(pulls, "2 pülls ~~");
}

#[test]
fn lists_and_numbers_read_as_they_did() {
    let list = |items: &[&str]| super::list(english(), &items.iter().map(|item| item.to_string()).collect::<Vec<_>>());
    assert_eq!(list(&["a"]), "a");
    assert_eq!(list(&["a", "b"]), "a, b");
    assert_eq!(list(&["a", "b", "c"]), "a, b, c");
    assert_eq!(number(english(), 1234567), "1,234,567");
}

#[test]
fn days_read_as_each_language_writes_them() {
    let day = jiff::civil::date(2026, 3, 5);
    assert_eq!(month_day(english(), day), "Mar 5");
    assert_eq!(number(english(), 0u32), "0");
    assert_eq!(tenths(english(), 71.0), "71.0");
}
