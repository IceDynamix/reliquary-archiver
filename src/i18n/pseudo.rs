//! A pseudo-locale: English with accents, generated from `locales/en.json`. Text that shows up
//! without accents isn't translatable yet, or `locales/en.json` is out of date

use std::collections::HashMap;

use formatjs_icu_messageformat_parser::{MessageFormatElement, Parser, ParserOptions};
use formatjs_intl::PrecompiledMessages;

use super::Entry;

/// The pseudo-locale tag that Android and Chrome use as well
pub const TAG: &str = "en-XA";
pub const NAME: &str = "Áççéñtéd";

pub fn messages() -> PrecompiledMessages {
    let entries: HashMap<String, Entry> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("written by the tests from the source");
    entries
        .into_iter()
        .filter_map(|(id, entry)| {
            let mut message = Parser::new(entry.message.as_str(), ParserOptions::default()).parse().ok()?;
            accent(&mut message);
            Some((id, message))
        })
        .collect()
}

/// Adds accents to a message's text, but not to its placeholders
fn accent(message: &mut [MessageFormatElement]) {
    for element in message {
        match element {
            MessageFormatElement::Literal(text) => text.value = text.value.chars().map(accented).collect(),
            MessageFormatElement::Plural(plural) => plural.options.values_mut().for_each(|option| accent(&mut option.value)),
            MessageFormatElement::Select(select) => select.options.values_mut().for_each(|option| accent(&mut option.value)),
            MessageFormatElement::Tag(tag) => accent(&mut tag.children),
            _ => {}
        }
    }
}

fn accented(c: char) -> char {
    match c {
        'a' => 'á',
        'c' => 'ç',
        'e' => 'é',
        'i' => 'í',
        'n' => 'ñ',
        'o' => 'ö',
        'u' => 'ü',
        'y' => 'ý',
        'A' => 'Á',
        'C' => 'Ç',
        'E' => 'É',
        'I' => 'Í',
        'N' => 'Ñ',
        'O' => 'Ö',
        'U' => 'Ü',
        c => c,
    }
}
