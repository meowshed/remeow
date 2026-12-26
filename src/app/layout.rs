// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use ratatui::{layout::Rect, widgets::Borders};

use super::{App, HitMap, Pane, Update, explore::MajorMode};
use crate::{config::Command, review::Side};

pub(crate) const MIN_WIDTH: u16 = 20;
pub(crate) const MIN_HEIGHT: u16 = 8;
const MIN_SIDE_WIDTH: u16 = 80;
const MIN_DRAWER_HEIGHT: u16 = 14;
const MIN_MAIN_WIDTH: u16 = 32;
const MIN_SIDE: u16 = 12;
const MIN_COLUMN: u16 = 16;

/// The same geometry drives navigation, rendering and pointer targets.
#[derive(Debug, Default)]
pub(crate) struct PaneLayout {
    pub body: Rect,
    pub top: Rect,
    pub message: Rect,
    pub actions: Rect,
    pub main: Rect,
    pub sidebar: Rect,
    pub context: Rect,
    pub drawer: Rect,
    pub compact: bool,
}

impl PaneLayout {
    pub(crate) fn pane(&self, pane: Pane) -> Rect {
        match pane {
            Pane::Main => self.main,
            Pane::Sidebar => self.sidebar,
            Pane::Context => self.context,
            Pane::Drawer => self.drawer,
        }
    }

    /// Only shared internal edges are drawn. A pane title always reserves one row.
    pub(crate) fn borders(&self, pane: Pane) -> Borders {
        if self.main.is_empty() || self.pane(pane).is_empty() {
            return Borders::NONE;
        }
        match pane {
            Pane::Main => Borders::NONE,
            Pane::Sidebar => Borders::RIGHT,
            Pane::Context => Borders::LEFT,
            Pane::Drawer => Borders::TOP,
        }
    }

    pub(crate) fn content(&self, pane: Pane) -> Rect {
        let area = self.pane(pane);
        if area.is_empty() {
            return area;
        }
        let borders = self.borders(pane);
        let left = u16::from(borders.contains(Borders::LEFT));
        let right = u16::from(borders.contains(Borders::RIGHT));
        Rect::new(
            area.x + left,
            area.y + 1,
            area.width.saturating_sub(left + right),
            area.height.saturating_sub(1),
        )
    }

    pub(crate) fn divider(&self, pane: Pane) -> Option<Rect> {
        let area = self.pane(pane);
        Some(match self.borders(pane) {
            Borders::RIGHT => Rect::new(area.right() - 1, area.y, 1, area.height),
            Borders::LEFT => Rect::new(area.x, area.y, 1, area.height),
            Borders::TOP => Rect::new(area.x, area.y, area.width, 1),
            _ => return None,
        })
    }

    pub(crate) fn visible(&self, pane: Pane) -> bool {
        !self.pane(pane).is_empty()
    }
}

impl App {
    pub(crate) fn pane_requested(&self, pane: Pane) -> bool {
        match pane {
            Pane::Main => true,
            Pane::Sidebar => self.sidebar,
            Pane::Context => self.context,
            Pane::Drawer => self.drawer,
        }
    }

    pub(crate) fn layout(&self) -> PaneLayout {
        self.layout_for(Rect::new(0, 0, self.width, self.height))
    }

    pub(crate) fn layout_for(&self, area: Rect) -> PaneLayout {
        let top = Rect::new(area.x, area.y, area.width, area.height.min(1));
        let body = Rect::new(
            area.x,
            top.bottom(),
            area.width,
            area.height.saturating_sub(3),
        );
        let message = Rect::new(area.x, body.bottom(), area.width, area.height.min(1));
        let actions = Rect::new(area.x, message.bottom(), area.width, area.height.min(1));
        let mut layout = PaneLayout {
            body,
            top,
            message,
            actions,
            ..PaneLayout::default()
        };
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            return layout;
        }
        let mut sidebar = if self.sidebar && area.width >= MIN_SIDE_WIDTH {
            self.sidebar_size
                .unwrap_or((area.width / 4).min(26))
                .clamp(MIN_SIDE, area.width / 2)
        } else {
            0
        };
        let mut context = if self.context && area.width >= MIN_SIDE_WIDTH {
            self.context_size
                .unwrap_or(area.width / 3)
                .clamp(MIN_SIDE, area.width / 2)
        } else {
            0
        };
        // Keep enough space for a readable main pane. The side without the focus
        // gives up its space first.
        let room = area.width.saturating_sub(MIN_MAIN_WIDTH);
        let (kept, other) = if self.focus == Pane::Sidebar {
            (&mut sidebar, &mut context)
        } else {
            (&mut context, &mut sidebar)
        };
        *other = (*other).min(room.saturating_sub(*kept).max(MIN_SIDE));
        *kept = (*kept).min(room.saturating_sub(*other));
        let drawer = if self.drawer && area.height >= MIN_DRAWER_HEIGHT {
            self.drawer_size
                .unwrap_or((body.height / 3).min(8))
                .clamp(3, body.height - 6)
        } else {
            0
        };
        let compact = match self.focus {
            Pane::Main => false,
            Pane::Sidebar => sidebar == 0,
            Pane::Context => context == 0,
            Pane::Drawer => drawer == 0,
        };
        // One pane, so that a row on the screen has one meaning.
        let single = self.settings.screen_reader;
        let compact = compact || (single && self.focus != Pane::Main);
        if self.zoom || compact || single {
            layout.compact = compact && !self.zoom;
            match self.focus {
                Pane::Main => layout.main = body,
                Pane::Sidebar => layout.sidebar = body,
                Pane::Context => layout.context = body,
                Pane::Drawer => layout.drawer = body,
            }
            return layout;
        }
        let top = body.height - drawer;
        layout.sidebar = Rect::new(body.x, body.y, sidebar, top);
        layout.main = Rect::new(
            body.x + sidebar,
            body.y,
            body.width - sidebar - context,
            top,
        );
        layout.context = Rect::new(layout.main.right(), body.y, context, top);
        layout.drawer = Rect::new(body.x, body.y + top, body.width, drawer);
        layout
    }
}

impl App {
    /// The width of the base column side by side. One cell divides the columns.
    pub(crate) fn left_column(&self, width: u16) -> u16 {
        let both = width.saturating_sub(1);
        let least = MIN_COLUMN.min(both / 2);
        self.column_share
            .map_or(both / 2, |share| {
                ((u32::from(both) * share + 5000) / 10_000) as u16
            })
            .clamp(least, both - least)
    }

    pub(super) fn set_left_column(&mut self, left: u16, width: u16) -> Update {
        let both = u32::from(width.saturating_sub(1)).max(1);
        self.column_share = Some((u32::from(left) * 10_000 + both / 2) / both);
        // Limits apply now, so that the way back starts at once.
        let left = u32::from(self.left_column(width));
        self.column_share = Some((left * 10_000 + both / 2) / both);
        self.resized()
    }

    fn resized(&mut self) -> Update {
        self.hits = HitMap::default();
        self.fit_review();
        self.fit_explore();
        Update::Redraw
    }

    /// Change the size of the focused pane, as in Vim. Side by side the column
    /// of the cursor counts as a pane. The main pane grows at the cost of the
    /// pane beside it.
    pub(super) fn resize_pane(&mut self, command: Command) -> Update {
        const WIDTH: i16 = 4;
        const HEIGHT: i16 = 2;
        if command == Command::PanesReset {
            self.sidebar_size = None;
            self.context_size = None;
            self.drawer_size = None;
            self.column_share = None;
            return self.resized();
        }
        let layout = self.layout();
        let grow = matches!(command, Command::PaneWider | Command::PaneTaller);
        if matches!(command, Command::PaneTaller | Command::PaneShorter) {
            if layout.divider(Pane::Drawer).is_none() {
                self.key_notice = Some("No pane above or below.".into());
                return Update::Redraw;
            }
            let step = if grow == (self.focus == Pane::Drawer) {
                HEIGHT
            } else {
                -HEIGHT
            };
            self.drawer_size = Some(layout.drawer.height.saturating_add_signed(step));
            self.drawer_size = Some(self.layout().drawer.height);
            return self.resized();
        }
        let step = if grow { WIDTH } else { -WIDTH };
        if self.focus == Pane::Main
            && self.explore.mode == MajorMode::Review
            && self.review.paired()
        {
            let width = layout.content(Pane::Main).width;
            let step = if self.review.column() == Side::Base {
                step
            } else {
                -step
            };
            let left = self.left_column(width).saturating_add_signed(step);
            return self.set_left_column(left, width);
        }
        let side = match self.focus {
            Pane::Sidebar | Pane::Context => self.focus,
            _ if layout.divider(Pane::Sidebar).is_some() => Pane::Sidebar,
            _ => Pane::Context,
        };
        if layout.divider(side).is_none() {
            self.key_notice = Some("No pane beside this one.".into());
            return Update::Redraw;
        }
        let step = if self.focus == side { step } else { -step };
        let size = layout.pane(side).width.saturating_add_signed(step);
        if side == Pane::Sidebar {
            self.sidebar_size = Some(size);
            self.sidebar_size = Some(self.layout().sidebar.width);
        } else {
            self.context_size = Some(size);
            self.context_size = Some(self.layout().context.width);
        }
        self.resized()
    }
}

/// Split plain presentation text at terminal cell boundaries, keeping source text intact.
pub(crate) fn wrap_cells(text: &str, width: u16) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let mut result = Vec::new();
    let width = usize::from(width.max(1));
    for line in text.split('\n') {
        let mut row = String::new();
        let mut used = 0;
        for cluster in line.graphemes(true) {
            let cells = cluster.width();
            if used + cells > width && !row.is_empty() {
                result.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push_str(cluster);
            used += cells;
        }
        result.push(row);
    }
    result
}

impl App {
    /// Revisions have twelve characters here, unless somebody asks for all.
    pub(crate) fn comparison_details(&self, full: bool) -> String {
        use crate::vcs::{display_path, display_text};
        let id = |id: &str| {
            let end = if full { id.len() } else { 12 };
            display_text(id.get(..end).unwrap_or(id))
        };
        let Some(view) = &self.repository else {
            return String::new();
        };
        let comparison = &view.comparison;
        let mut details = format!(
            "Workspace\n{}\nBackend {}\n",
            display_path(&comparison.workspace.root),
            display_text(&comparison.workspace.id.backend.0)
        );
        use std::fmt::Write as _;
        if let Some(checkpoint) = &view.checkpoint {
            writeln!(
                details,
                "Baseline checkpoint #{}\n{}\n{} included · {} excluded · {} unavailable",
                checkpoint.id,
                display_text(&comparison.base.label),
                checkpoint.coverage.included,
                checkpoint.coverage.excluded,
                checkpoint.unavailable
            )
            .unwrap();
        } else {
            writeln!(
                details,
                "Baseline {}\n{}",
                display_text(&comparison.base.label),
                comparison
                    .base
                    .revision
                    .as_ref()
                    .map_or_else(|| "empty tree".into(), |revision| id(&revision.id))
            )
            .unwrap();
        }
        if let Some(target) = &comparison.target {
            write!(details, "Target: historical revision\n{}", id(&target.id)).unwrap();
            return details;
        }
        details.push_str("Target: current working files");
        if let Some(head) = &comparison.head {
            write!(details, "\nWorking-copy revision\n{}", id(&head.id)).unwrap();
        }
        details
    }

    pub(crate) fn comparison_info_rows(&self) -> Vec<String> {
        wrap_cells(
            &self.comparison_details(true),
            crate::ui::popup::content_width(self.width, crate::ui::popup::MEDIUM),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_and_shared_dividers_cover_only_the_visible_internal_edges() {
        let mut app = App::new("workspace", 120, 30);
        let full = app.layout();
        assert_eq!(full.content(Pane::Main), Rect::new(0, 2, 120, 26));
        assert!(full.divider(Pane::Main).is_none());
        app.sidebar = true;
        app.context = true;
        app.drawer = true;
        let split = app.layout();
        let left = split.divider(Pane::Sidebar).unwrap();
        let right = split.divider(Pane::Context).unwrap();
        let bottom = split.divider(Pane::Drawer).unwrap();
        assert_eq!(left.right(), split.content(Pane::Main).x);
        assert_eq!(right.x, split.content(Pane::Main).right());
        assert_eq!(bottom.y, split.content(Pane::Main).bottom());
        assert_eq!(left.width, 1);
        assert_eq!(right.width, 1);
        assert_eq!(bottom.height, 1);
        assert_eq!(split.content(Pane::Context).x, right.right());
        app.focus = Pane::Context;
        app.zoom = true;
        let zoom = app.layout();
        assert_eq!(zoom.content(Pane::Context), full.content(Pane::Main));
        assert!(zoom.divider(Pane::Context).is_none());
    }

    #[test]
    fn requested_panes_fit_or_take_the_focused_view_at_every_size() {
        let mut app = App::new("/demo", 120, 30);
        app.sidebar = true;
        app.context = true;
        app.drawer = true;
        for (width, height) in [(40, 12), (45, 16), (60, 20), (80, 24), (120, 30), (180, 50)] {
            app.width = width;
            app.height = height;
            for focus in [Pane::Main, Pane::Sidebar, Pane::Context, Pane::Drawer] {
                app.focus = focus;
                let layout = app.layout();
                assert!(layout.visible(focus));
                let panes = [layout.main, layout.sidebar, layout.context, layout.drawer];
                for (i, pane) in panes.iter().enumerate() {
                    if pane.is_empty() {
                        continue;
                    }
                    assert_eq!(pane.intersection(layout.body), *pane);
                    for other in panes.iter().skip(i + 1) {
                        assert!(pane.intersection(*other).is_empty());
                    }
                }
                if layout.compact {
                    assert_eq!(layout.pane(focus), layout.body);
                    assert_eq!(panes.iter().filter(|pane| !pane.is_empty()).count(), 1);
                }
                if layout.visible(Pane::Main) {
                    assert!(layout.main.width >= 32);
                }
            }
        }
        app.focus = Pane::Context;
        app.zoom = true;
        app.width = 45;
        app.height = 16;
        assert_eq!(app.layout().context, app.layout().body);
    }

    #[test]
    fn wrapping_retains_graphemes_and_terminal_cells() {
        assert_eq!(
            wrap_cells("abc界e\u{301}\nlast", 5),
            ["abc界", "e\u{301}", "last"]
        );
    }
}
