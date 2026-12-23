// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
};

use crate::{
    adapter::artifact::Preview,
    app::{App, artifacts::Dialog},
    config::{
        Command,
        invocation::{Argument, Invocation},
    },
    vcs::display_text,
};

pub(super) fn lines(
    app: &App,
    dialog: &Dialog,
    area: Rect,
    actions: &mut Vec<(usize, Invocation)>,
) -> (&'static str, Vec<Line<'static>>) {
    let mut lines = Vec::new();
    match dialog {
        Dialog::List { entries, selected } => {
            let count = usize::from(area.height.saturating_sub(4)).max(1);
            let start = selected.saturating_sub(count.saturating_sub(1));
            for (index, artifact) in entries.iter().enumerate().skip(start).take(count) {
                let marker = if index == *selected { ">" } else { " " };
                if let Ok(id) = usize::try_from(artifact.id) {
                    actions.push((
                        lines.len(),
                        Invocation {
                            command: Command::Artifact,
                            argument: Argument::Number(id),
                        },
                    ));
                }
                lines.push(Line::raw(format!(
                    "{marker} #{} · {} · {}",
                    artifact.id,
                    artifact.media().label(),
                    display_text(artifact.name())
                )));
            }
            lines.push(Line::raw("Enter inspect · j/k select · Esc thread"));
            ("Thread artifacts", lines)
        }
        Dialog::Detail { id } => {
            if let Some(view) = &app.artifacts.detail {
                let artifact = &view.artifact;
                lines.push(Line::raw(format!(
                    "#{} · {} · {}",
                    artifact.id,
                    artifact.media().label(),
                    display_text(artifact.name())
                )));
                lines.push(Line::raw(display_text(&artifact.location())));
                let mut scope = format!("Message #{}", artifact.message_id);
                if let Some(iteration) = artifact.iteration() {
                    scope.push_str(&format!(" · iteration {iteration}"));
                }
                if let Some(checkpoint) = artifact.checkpoint() {
                    scope.push_str(&format!(" · checkpoint #{checkpoint}"));
                }
                lines.push(Line::raw(scope));
                if let Some(preview) = &view.preview {
                    lines.extend(image_rows(
                        preview,
                        area.width.saturating_sub(24).min(72),
                        area.height.saturating_sub(10),
                    ));
                }
                actions.push((lines.len(), Invocation::plain(Command::Choose)));
                lines.push(Line::raw("[Open artifact] · Enter · Esc return"));
            } else {
                lines.push(Line::raw(format!("Artifact #{id}")));
            }
            if let Some(notice) = &app.artifacts.notice {
                lines.push(Line::raw(display_text(notice)));
            }
            ("Artifact", lines)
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
