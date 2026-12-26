// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};

use super::{
    App, Pane, Update,
    caret::{Address, SourceRow},
    explore::MajorMode,
};
use crate::config::{
    Command,
    invocation::{Argument, Invocation},
};
use crate::review::Side;

#[derive(Clone, Debug)]
pub(crate) enum Hit {
    Pane(Pane),
    Divider(Pane, Rect),
    /// Between the columns of a side by side review in this area.
    Columns(Rect),
    Review {
        row: usize,
        is_code: bool,
        fold: bool,
        side: Option<Side>,
    },
    Source {
        row: SourceRow,
        side: Option<Side>,
        left: usize,
        code_start: u16,
    },
    Action(Invocation),
    Occluded,
    /// A button that is the same as a key.
    Key(KeyCode, KeyModifiers),
    /// Outside a popup, or its close control. Same as Escape.
    Dismiss,
}

#[derive(Default)]
pub(crate) struct HitMap {
    targets: Vec<(Rect, Hit)>,
}

impl HitMap {
    pub(crate) fn insert(&mut self, area: Rect, hit: Hit) {
        if area.width > 0 && area.height > 0 {
            self.targets.push((area, hit));
        }
    }

    /// Where the content of the open popup starts.
    pub(crate) fn popup_content(&self) -> Option<Position> {
        self.targets.iter().rev().find_map(|(area, hit)| {
            matches!(hit, Hit::Occluded).then(|| {
                Position::new(
                    area.x + 1.min(area.width - 1),
                    area.y + 1.min(area.height - 1),
                )
            })
        })
    }

    fn at(&self, x: u16, y: u16) -> Option<Hit> {
        let point = Position::new(x, y);
        self.targets
            .iter()
            .rev()
            .find_map(|(area, hit)| area.contains(point).then(|| hit.clone()))
    }

    pub(super) fn visible_source(&self, row: SourceRow, side: Side, column: usize) -> Option<bool> {
        let mut visible = None;
        for (rect, hit) in &self.targets {
            if let Hit::Source {
                row: target,
                side: target_side,
                left,
                code_start,
            } = hit
            {
                visible = Some(false);
                if *target == row && target_side.is_none_or(|value| value == side) {
                    let width = usize::from(rect.right().saturating_sub(*code_start));
                    if (*left..left + width).contains(&column) {
                        return Some(true);
                    }
                }
            }
        }
        visible
    }

    pub(super) fn clear_review_rows(&mut self) {
        self.targets.retain(|(_, hit)| {
            !matches!(
                hit,
                Hit::Review { .. }
                    | Hit::Source {
                        row: SourceRow::Review(_),
                        ..
                    }
            )
        });
    }
}

pub(super) enum Drag {
    Source(usize, Option<Side>),
    Text(Address),
    Divider(Pane, Rect),
    Columns(Rect),
}

impl App {
    pub(crate) fn set_hit_map(&mut self, hits: HitMap) {
        self.hits = hits;
    }

    pub(super) fn pointer(&mut self, event: MouseEvent) -> Update {
        if event.modifiers.contains(KeyModifiers::SHIFT) {
            self.drag = None;
            return Update::Unchanged;
        }
        let MouseEvent {
            kind, column, row, ..
        } = event;
        let hit = self.hits.at(column, row);
        match kind {
            MouseEventKind::Up(MouseButton::Left) => {
                self.drag = None;
                Update::Unchanged
            }
            MouseEventKind::Drag(MouseButton::Left) => match &self.drag {
                Some(Drag::Source(start, side)) => {
                    if let Some(Hit::Review {
                        row: end,
                        is_code: true,
                        side: target,
                        ..
                    }) = hit
                        && target == *side
                    {
                        self.invoke(Invocation {
                            command: Command::ReviewRange,
                            argument: Argument::Range(*start, end),
                        })
                    } else {
                        Update::Unchanged
                    }
                }
                Some(Drag::Text(anchor)) => {
                    let anchor = anchor.clone();
                    if let Some(Hit::Source {
                        row,
                        side,
                        left,
                        code_start,
                    }) = hit
                        && let Some(address) = self.mouse_address(
                            row,
                            side,
                            left + usize::from(column.saturating_sub(code_start)),
                        )
                        && self.mouse_select(anchor, &address)
                    {
                        Update::Redraw
                    } else {
                        Update::Unchanged
                    }
                }
                Some(Drag::Divider(pane, area)) => {
                    let (command, size) = match pane {
                        Pane::Sidebar => {
                            (Command::ResizeSidebar, column.saturating_sub(area.x) + 1)
                        }
                        Pane::Context => {
                            (Command::ResizeContext, area.right().saturating_sub(column))
                        }
                        Pane::Drawer => (Command::ResizeDrawer, area.bottom().saturating_sub(row)),
                        Pane::Main => return Update::Unchanged,
                    };
                    self.invoke(Invocation {
                        command,
                        argument: Argument::Number(usize::from(size.max(1))),
                    })
                }
                Some(Drag::Columns(area)) => {
                    let left = column.saturating_sub(area.x);
                    self.set_left_column(left, area.width)
                }
                None => Update::Unchanged,
            },
            MouseEventKind::Down(MouseButton::Left) => {
                self.drag = None;
                match hit {
                    Some(Hit::Action(action)) => self.invoke(action),
                    Some(Hit::Pane(pane)) => self.invoke(Invocation::plain(match pane {
                        Pane::Main => Command::FocusMain,
                        Pane::Sidebar => Command::FocusSidebar,
                        Pane::Context => Command::FocusContext,
                        Pane::Drawer => Command::FocusDrawer,
                    })),
                    Some(Hit::Divider(pane, area)) => {
                        self.drag = Some(Drag::Divider(pane, area));
                        Update::Unchanged
                    }
                    Some(Hit::Columns(area)) => {
                        self.drag = Some(Drag::Columns(area));
                        Update::Unchanged
                    }
                    Some(Hit::Source {
                        row,
                        side,
                        left,
                        code_start,
                    }) => {
                        if let Some(address) = self.mouse_address(
                            row,
                            side,
                            left + usize::from(column.saturating_sub(code_start)),
                        ) {
                            self.clear_exact_selection();
                            self.go_address(&address);
                            self.drag = Some(Drag::Text(address));
                            Update::Redraw
                        } else {
                            Update::Unchanged
                        }
                    }
                    Some(Hit::Review {
                        row,
                        is_code,
                        fold,
                        side,
                    }) => {
                        if let Some(side) = side
                            && self.review.column() != side
                        {
                            self.review.choose_column(side);
                        }
                        let selected = self.invoke(Invocation {
                            command: Command::ReviewRow,
                            argument: Argument::Number(row),
                        });
                        if selected == Update::Unchanged {
                            return selected;
                        }
                        if is_code {
                            self.drag = Some(Drag::Source(row, side));
                        }
                        if fold {
                            self.invoke(Invocation::plain(Command::ReviewToggleFold))
                        } else {
                            selected
                        }
                    }
                    Some(Hit::Key(code, modifiers)) => {
                        self.handle(Event::Key(KeyEvent::new(code, modifiers)))
                    }
                    Some(Hit::Dismiss) => {
                        self.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)))
                    }
                    None | Some(Hit::Occluded) => Update::Unchanged,
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                if self.modal.is_none() && !matches!(hit, Some(Hit::Occluded)) =>
            {
                let layout = self.layout();
                let point = Position::new(column, row);
                let Some(pane) = [Pane::Main, Pane::Sidebar, Pane::Context, Pane::Drawer]
                    .into_iter()
                    .find(|pane| layout.pane(*pane).contains(point))
                else {
                    return Update::Unchanged;
                };
                let lines = isize::from(self.settings.mouse.scroll_lines);
                let delta = if kind == MouseEventKind::ScrollUp {
                    -lines
                } else {
                    lines
                };
                self.drag = None;
                // The wheel scrolls what is under it and leaves the focus.
                match pane {
                    Pane::Main if self.explore.mode == MajorMode::Review => {
                        return self.invoke(Invocation {
                            command: Command::ReviewScroll,
                            argument: Argument::Signed(delta),
                        });
                    }
                    Pane::Main | Pane::Context => self.scroll_source_vertical(pane, delta),
                    Pane::Sidebar | Pane::Drawer => self.scroll_list(pane, delta),
                }
                self.hits = HitMap::default();
                Update::Redraw
            }
            _ => Update::Unchanged,
        }
    }
}
