use ratatui::{
    style::{Modifier, Style},
    text::Line,
};

use crate::{app::App, vcs::display_path};

pub(super) fn lines(app: &App, width: u16, height: usize) -> Vec<Line<'static>> {
    let source = &app.explore;
    let Some(document) = &source.document else {
        return vec![
            Line::from(display_path(&app.workspace)),
            Line::from("Explore · read-only"),
            Line::from("Leader f or :open PATH opens a source file"),
        ];
    };
    let mut lines = vec![
        Line::from(display_path(&document.path)),
        Line::from(format!(
            "Explore · read-only · line {}/{}",
            source.line + 1,
            document.len()
        )),
    ];
    let rows = height.saturating_sub(2);
    let top = source.top.min(document.len().saturating_sub(rows.max(1)));
    let range = source.selection_range();
    let number_width = document.len().to_string().len();
    for index in top..document.len().min(top.saturating_add(rows)) {
        let marker = if index == source.line { "›" } else { " " };
        let mut row = format!("{marker}{:>number_width$} │ ", index + 1);
        let text = document
            .line(index)
            .strip_suffix('\n')
            .unwrap_or_else(|| document.line(index));
        super::review::append_source(&mut row, text, width);
        let mut line = Line::from(row);
        if index == source.line
            || range.is_some_and(|(first, last)| (first..=last).contains(&index))
        {
            line = line.style(Style::new().add_modifier(Modifier::REVERSED));
        }
        lines.push(line);
    }
    lines
}
