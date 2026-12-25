// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
};

use super::{
    popup,
    window::{BACK, Window, enter},
};
use crate::{
    adapter::artifact::Preview,
    app::{App, HitMap, artifacts::Dialog},
    config::{Command, invocation::Argument},
    vcs::display_text,
};

/// The files that came with the messages of a thread, or one of them.
pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    dialog: &Dialog,
    area: Rect,
    hits: &mut HitMap,
) -> Option<Position> {
    match dialog {
        Dialog::List { entries, selected } => {
            let mut window = Window::new(app, area, "Files in this thread", popup::MEDIUM);
            let room = window.room(0);
            let first = (selected + 1).saturating_sub(room);
            for (index, file) in entries.iter().enumerate().skip(first).take(room) {
                if let Ok(id) = usize::try_from(file.id) {
                    window.click(Command::Artifact, Argument::Number(id));
                }
                let pointer = if index == *selected { ">" } else { " " };
                window.row(&format!(
                    "{pointer} {:<6} {}",
                    file.media().label(),
                    display_text(file.name())
                ));
            }
            window.draw(frame, &[enter("Details"), BACK], area, hits)
        }
        Dialog::Detail { id } => {
            let mut window = Window::new(app, area, "File", popup::MEDIUM);
            let mut buttons = Vec::new();
            if let Some(view) = &app.artifacts.detail {
                let file = &view.artifact;
                window.row(&format!(
                    "{} · {}",
                    display_text(file.name()),
                    file.media().label()
                ));
                window.row(&display_text(&file.location()));
                let mut facts = format!("Message {}", file.message_id);
                if let Some(iteration) = file.iteration() {
                    facts.push_str(&format!(" · review {iteration}"));
                }
                if let Some(checkpoint) = file.checkpoint() {
                    facts.push_str(&format!(" · checkpoint {checkpoint}"));
                }
                window.row(&facts);
                if let Some(preview) = &view.preview {
                    let room = u16::try_from(window.room(2)).unwrap_or(u16::MAX);
                    window
                        .rows
                        .extend(image_rows(preview, window.columns.min(72), room));
                }
                buttons.push(enter("Open it"));
            } else {
                window.row(&format!("File {id}"));
            }
            window.notice(app.artifacts.notice.as_deref());
            buttons.push(BACK);
            window.draw(frame, &buttons, area, hits)
        }
    }
}

fn image_rows(preview: &Preview, width: u16, height: u16) -> Vec<Line<'static>> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let pixel_height = u32::from(height) * 2;
    let width = u32::from(width)
        .min(preview.width)
        .min((pixel_height * preview.width / preview.height).max(1));
    let height = (preview.height * width / preview.width)
        .max(1)
        .min(pixel_height);
    let pixel = |x: u32, y: u32| {
        let i = ((y.min(height - 1) * preview.height / height * preview.width
            + x * preview.width / width)
            * 3) as usize;
        Color::Rgb(
            preview.pixels[i],
            preview.pixels[i + 1],
            preview.pixels[i + 2],
        )
    };
    (0..height)
        .step_by(2)
        .map(|row| {
            Line::from(
                (0..width)
                    .map(|column| {
                        Span::styled(
                            "▀",
                            Style::new()
                                .fg(pixel(column, row))
                                .bg(pixel(column, row + 1)),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_preview_uses_two_pixel_rows_per_terminal_cell() {
        let preview = Preview {
            width: 2,
            height: 2,
            pixels: vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255],
        };
        let rows = image_rows(&preview, 2, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spans[0].content, "▀");
        assert_eq!(rows[0].spans[0].style.fg, Some(Color::Rgb(255, 0, 0)));
        assert_eq!(rows[0].spans[0].style.bg, Some(Color::Rgb(0, 0, 255)));
    }
}
