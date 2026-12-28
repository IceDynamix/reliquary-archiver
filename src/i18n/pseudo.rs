//! A pseudo-locale: English with accents, and longer, generated from `locales/en.json`. Text that
//! shows up without accents isn't translatable yet, or `locales/en.json` is out of date. Text that's
//! cut off or doesn't fit won't in some translation either

use std::collections::HashMap;

use formatjs_icu_messageformat_parser::{LiteralElement, MessageFormatElement, Parser, ParserOptions};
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
            let letters = accent(&mut message);
            message.push(MessageFormatElement::Literal(LiteralElement {
                value: padding(letters),
                raw_value: None,
                location: None,
            }));
            Some((id, message))
        })
        .collect()
}

/// Adds accents to a message's text, but not to its placeholders, and counts its letters: the most
/// of any of its options
fn accent(message: &mut [MessageFormatElement]) -> usize {
    let mut letters = 0;
    for element in message {
        letters += match element {
            MessageFormatElement::Literal(text) => {
                text.value = text.value.chars().map(accented).collect();
                text.value.chars().filter(|c| c.is_alphabetic()).count()
            }
            MessageFormatElement::Plural(plural) => plural
                .options
                .values_mut()
                .map(|option| accent(&mut option.value))
                .max()
                .unwrap_or(0),
            MessageFormatElement::Select(select) => select
                .options
                .values_mut()
                .map(|option| accent(&mut option.value))
                .max()
                .unwrap_or(0),
            MessageFormatElement::Tag(tag) => accent(&mut tag.children),
            _ => 0,
        };
    }
    letters
}

/// About a third more than `letters`, as translations of English tend to need, with spaces to wrap at
fn padding(letters: usize) -> String {
    (0..(letters * 35).div_ceil(100))
        .map(|i| if i % 6 == 0 { " ~" } else { "~" })
        .collect()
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
