//! The words Rune shows by itself: the menu of a text field or selected text, and the names of the
//! window's buttons. They're English until the app names them.

use rune::Label;

use crate::i18n::{self, Intl, format_message};

/// Names Rune's words in `intl`'s language. The ones missing here aren't shown by this app
pub fn translate(intl: &Intl) {
    let tag = intl.locale().to_string();
    rune::labels::set_locale(&tag);
    // Rune keeps this, so it can't borrow the window's
    let intl = i18n::for_language(&tag);
    rune::set_labels(move |label| {
        let intl = &intl;
        Some(match label {
            Label::Cut => format_message!(
                intl,
                id: "menu.cut",
                default_message: "Cut",
                description: "In a text field's menu: moves the selected text to the clipboard",
            ),
            Label::Copy => format_message!(
                intl,
                id: "menu.copy",
                default_message: "Copy",
                description: "In the menu of selected text",
            ),
            Label::Paste => format_message!(
                intl,
                id: "menu.paste",
                default_message: "Paste",
                description: "In a text field's menu",
            ),
            Label::SelectAll => format_message!(
                intl,
                id: "menu.select-all",
                default_message: "Select All",
                description: "In the menu of a text field or selected text",
            ),
            Label::Minimize => format_message!(
                intl,
                id: "window.minimize",
                default_message: "Minimize",
                description: "The window's button, read out by screen readers",
            ),
            Label::Maximize => format_message!(
                intl,
                id: "window.maximize",
                default_message: "Maximize",
                description: "The window's button, read out by screen readers",
            ),
            Label::Restore => format_message!(
                intl,
                id: "window.restore",
                default_message: "Restore",
                description: "The window's button that makes a maximized window smaller again, read out by screen readers",
            ),
            Label::Close => format_message!(
                intl,
                id: "window.close",
                default_message: "Close",
                description: "The button that closes the window or a dialog, read out by screen readers",
            ),
            _ => return None,
        })
    });
}
