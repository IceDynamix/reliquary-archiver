//! The logs sheet, for when something goes wrong: the latest lines, how much detail to log, and
//! the whole log to copy or save for a bug report.

use rune::{Cx, El, ScrollSpec, Span, Tx, col, rich, row, text};
use rune_kit::SegmentedControl;
use tracing::level_filters::LevelFilter;

use super::parts::{Pill, Sheet, kicker, pill, sheet};
use crate::gui::state::{LOG_TAIL, Panel, Ui};
use crate::gui::theme::{self, Theme};
use crate::i18n::format_message;

const LEVELS: [LevelFilter; 3] = [LevelFilter::INFO, LevelFilter::DEBUG, LevelFilter::TRACE];

pub fn dialog(s: &Ui, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) {
    if s.panel != Some(Panel::Logs) {
        return;
    }
    let intl = &s.intl;
    // In the order of `LEVELS`
    let labels = [
        format_message!(
            intl,
            id: "logs.level.info",
            default_message: "Info",
            description: "The least detailed of three levels in the choice \"Detail\". Log lines show it as INFO",
        ),
        format_message!(
            intl,
            id: "logs.level.debug",
            default_message: "Debug",
            description: "The middle one of three levels in the choice \"Detail\". Log lines show it as DEBUG",
        ),
        format_message!(
            intl,
            id: "logs.level.trace",
            default_message: "Trace",
            description: "The most detailed of three levels in the choice \"Detail\". Log lines show it as TRACE",
        ),
    ];
    let level = LEVELS.iter().position(|level| *level == s.log_level);
    let detail = format_message!(
        intl,
        id: "logs.detail",
        default_message: "Detail",
        description: "Label of the choice of how much the app writes to its log: Info, Debug or Trace. A noun",
    );
    let copy = format_message!(
        intl,
        id: "logs.copy",
        default_message: "Copy all",
        description: "Button that copies the full log",
    );
    let save = format_message!(
        intl,
        id: "logs.save",
        default_message: "Save…",
        description: "Button that asks where to save the full log",
    );

    let controls = row()
        .key("log-controls")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(kicker(&detail, t.muted))
        .child(
            SegmentedControl::new(&labels.each_ref().map(String::as_str), level)
                .label(&detail)
                .fit()
                .on_pick(|s: &mut Ui, i, _| s.set_log_level(LEVELS[i]))
                .build(&t.kit)
                .key("log-level"),
        )
        .child(col().grow(1.0))
        .child(pill("copy-logs", &copy, Pill::Secondary).build(t, |_, tx: &mut Tx| tx.copy(crate::logging::lines().join("\n"))))
        .child(pill("save-logs", &save, Pill::Secondary).build(t, |s: &mut Ui, tx: &mut Tx| s.save_logs(tx)));

    let lines = s.log_tail.iter().enumerate().map(|(i, line)| log_line(i, line, t));
    let log = col()
        .key("log-lines")
        .w_full()
        .h(340.0)
        .min_h(0.0)
        .padding(12.0)
        .gap(3.0)
        .fill(t.well)
        .border(1.0, t.line)
        .children(lines)
        .scroll(ScrollSpec { stick_bottom: true });

    let body = col()
        .w_full()
        .px(22.0)
        .pt(16.0)
        .pb(22.0)
        .gap(12.0)
        .child(controls)
        .child(log)
        .child(
            text(format_message!(
                intl,
                id: "logs.tail",
                default_message: "Last {count, plural, one {# line} other {# lines}}. Copy or save the full log for bug reports.",
                description: "Under the end of the log, which is all the window shows of it",
                values: { count: LOG_TAIL as u64 },
            ))
            .font(theme::SMALL)
            .color(t.faint)
            .wrap(),
        );
    let spec = Sheet {
        key: "logs",
        title: format_message!(intl, id: "logs.title", default_message: "Logs", description: "Title of the window with the app's log"),
        width: 680.0,
        close: |s| s.panel = None,
    };
    sheet(spec, body, intl, cx, t, layer);
}

/// A line with its time faded and its level colored, wrapping as one paragraph
fn log_line(i: usize, line: &str, t: &Theme) -> El {
    // One that isn't a time and a level, as it is
    let plain = || {
        text(line.to_string())
            .key(format!("line-{i}"))
            .font(theme::MONO)
            .color(t.muted)
            .wrap_anywhere()
    };
    let mut words = line.split_whitespace();
    let (Some(time), Some(level)) = (words.next(), words.next()) else {
        return plain();
    };
    let message = line[line.find(level).map_or(0, |at| at + level.len())..].trim_start();
    if !matches!(level, "ERROR" | "WARN" | "INFO" | "DEBUG" | "TRACE") {
        return plain();
    }
    // 2026-11-07T21:12:40.120Z shows as 21:12:40
    let time = time.split('T').nth(1).map_or(time, |clock| clock.get(..8).unwrap_or(clock));
    let level_color = match level {
        "ERROR" => t.bad,
        "WARN" => t.warn,
        "INFO" => t.accent,
        _ => t.faint,
    };

    let content = format!("{time}  {level:<5}  {message}");
    let level_start = time.len() + 2;
    let message_start = level_start + level.len().max(5) + 2;
    let spans = vec![
        Span::new(0, time.len()).color(t.faint),
        Span::new(level_start, level_start + level.len()).color(level_color),
        Span::new(message_start, content.len()).color(t.text),
    ];
    rich(content, spans)
        .key(format!("line-{i}"))
        .font(theme::MONO)
        .color(t.text)
        .wrap_anywhere()
        .selectable(true)
}
