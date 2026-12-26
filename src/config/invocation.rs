// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{fmt, ops::Range};

use anyhow::{Context, Result, bail, ensure};

use super::Command;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Invocation {
    pub command: Command,
    pub argument: Argument,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Argument {
    None,
    Text(String),
    Number(usize),
    Signed(isize),
    Range(usize, usize),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ArgumentKind {
    None,
    Text,
    OptionalText,
    Number,
    Signed,
    Range,
}

impl Command {
    pub(crate) fn argument(self) -> ArgumentKind {
        match self {
            Self::ThemeSelect
            | Self::UseKeys
            | Self::Base
            | Self::Worktree
            | Self::WorkspaceAttach
            | Self::OpenSource
            | Self::OpenContext
            | Self::UseCheckpoint
            | Self::RetryMessage
            | Self::ExportReject
            | Self::SetJumpMark
            | Self::JumpMark => ArgumentKind::Text,
            Self::HistoryCommit
            | Self::HistoryRange
            | Self::HistoryMergeBase
            | Self::Help
            | Self::Directive
            | Self::DirectiveResolve
            | Self::DirectiveReattach
            | Self::ProtectionSource
            | Self::InspectProtection
            | Self::RestoreRegion
            | Self::Unprotect
            | Self::CreateCheckpoint
            | Self::OpenFolder
            | Self::NewWorktree
            | Self::NewTaskWorktree
            | Self::NewIssueWorktree
            | Self::LinkIssue
            | Self::SendAgentTask
            | Self::OpenAgentTerminal
            | Self::ThreadSource
            | Self::ThreadResolve
            | Self::ThreadAnchor
            | Self::ThreadReattach
            | Self::OpenThread
            | Self::DirectiveThread
            | Self::DashboardProfile
            | Self::DashboardRefresh
            | Self::Checks
            | Self::SaveWorkspace
            | Self::ResumeWorkspace
            | Self::AgentConnect
            | Self::ForgetLaunch => ArgumentKind::OptionalText,
            Self::HierarchyRow
            | Self::ThemeRow
            | Self::HistoryRow
            | Self::HistoryField
            | Self::PickerRow
            | Self::PickerMarkRow
            | Self::ThreadCandidate
            | Self::ReviewRow
            | Self::ResizeSidebar
            | Self::ResizeContext
            | Self::ResizeDrawer
            | Self::ChooseAgent
            | Self::WorktreeField
            | Self::TrackerField
            | Self::SidebarFile
            | Self::FileListRow
            | Self::DashboardRow
            | Self::CheckRow
            | Self::ShowReference
            | Self::Artifact
            | Self::DrawerItem
            | Self::ActivitySelect
            | Self::HelpSelect
            | Self::WorkspaceSessionRow => ArgumentKind::Number,
            Self::PickerMove | Self::ReviewScroll => ArgumentKind::Signed,
            Self::ReviewRange => ArgumentKind::Range,
            _ => ArgumentKind::None,
        }
    }

    pub(crate) fn usage(self) -> String {
        let suffix = match self.argument() {
            ArgumentKind::None => "",
            ArgumentKind::Text if self == Self::Base => " REV",
            ArgumentKind::Text if matches!(self, Self::SetJumpMark | Self::JumpMark) => " NAME",
            ArgumentKind::Text
                if matches!(
                    self,
                    Self::OpenSource
                        | Self::OpenContext
                        | Self::ExportReject
                        | Self::WorkspaceAttach
                ) =>
            {
                " PATH"
            }
            ArgumentKind::Text if self == Self::UseCheckpoint => " base|git|ID",
            ArgumentKind::Text if self == Self::RetryMessage => " chat-ID",
            ArgumentKind::Text => " NUMBER|PATH",
            ArgumentKind::OptionalText if self == Self::HistoryCommit => " [REV [PARENT]]",
            ArgumentKind::OptionalText
                if matches!(self, Self::HistoryRange | Self::HistoryMergeBase) =>
            {
                " [BASE TARGET]"
            }
            ArgumentKind::OptionalText if self == Self::ForgetLaunch => " confirm",
            ArgumentKind::OptionalText if self == Self::Help => " [QUERY]",
            ArgumentKind::OptionalText if self == Self::OpenFolder => " [PATH]",
            ArgumentKind::OptionalText
                if matches!(self, Self::AgentConnect | Self::OpenAgentTerminal) =>
            {
                " [TARGET_FILE]"
            }
            ArgumentKind::OptionalText
                if matches!(self, Self::NewWorktree | Self::NewTaskWorktree) =>
            {
                " [BRANCH]"
            }
            ArgumentKind::OptionalText if self == Self::SendAgentTask => " [WORKTREE]",
            ArgumentKind::OptionalText
                if matches!(self, Self::CreateCheckpoint | Self::SaveWorkspace) =>
            {
                " [NAME]"
            }
            ArgumentKind::OptionalText if self == Self::ResumeWorkspace => " [ID|NAME]",
            ArgumentKind::OptionalText if self == Self::Checks => " [PROVIDER]",
            ArgumentKind::OptionalText if self == Self::DashboardProfile => " [PROFILE]",
            ArgumentKind::OptionalText if self == Self::DashboardRefresh => " [WIDGET]",
            ArgumentKind::OptionalText if self == Self::OpenThread => " [general|ID]",
            ArgumentKind::OptionalText => " [ID]",
            ArgumentKind::Number
                if matches!(
                    self,
                    Self::ReviewRow
                        | Self::ChooseAgent
                        | Self::SidebarFile
                        | Self::FileListRow
                        | Self::DrawerItem
                        | Self::PickerRow
                        | Self::PickerMarkRow
                ) =>
            {
                " ROW"
            }
            ArgumentKind::Number if self == Self::ThreadCandidate => " INDEX",
            ArgumentKind::Number => " CELLS",
            ArgumentKind::Signed => " ROWS",
            ArgumentKind::Range => " START:END",
        };
        format!("{}{suffix}", self.name())
    }
}

impl Invocation {
    pub(crate) fn plain(command: Command) -> Self {
        Self {
            command,
            argument: Argument::None,
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let words = words(text, false)?;
        let name = &words.first().context("enter a command")?.value;
        let command = Command::parse(name)?;
        if matches!(
            command,
            Command::HistoryCommit | Command::HistoryRange | Command::HistoryMergeBase
        ) && words.len() > 1
        {
            ensure!(words.len() <= 3, "usage: :{}", command.usage());
            return Ok(Self {
                command,
                argument: Argument::Text(
                    words[1..]
                        .iter()
                        .map(|word| quote(&word.value))
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            });
        }
        ensure!(words.len() <= 2, "usage: :{}", command.usage());
        let value = words.get(1).map(|word| word.value.as_str());
        let argument = match (command.argument(), value) {
            (ArgumentKind::None | ArgumentKind::OptionalText, None) => Argument::None,
            (ArgumentKind::Text | ArgumentKind::OptionalText, Some(value)) if !value.is_empty() => {
                Argument::Text(value.into())
            }
            (ArgumentKind::Number, Some(value)) => Argument::Number(positive(value)?),
            (ArgumentKind::Signed, Some(value)) => {
                Argument::Signed(value.parse().context("expected a signed row count")?)
            }
            (ArgumentKind::Range, Some(value)) => {
                let (start, end) = value.split_once(':').context("expected START:END")?;
                Argument::Range(positive(start)?, positive(end)?)
            }
            _ => bail!("usage: :{}", command.usage()),
        };
        Ok(Self { command, argument })
    }
}

impl fmt::Display for Invocation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}", self.command.name())?;
        match &self.argument {
            Argument::None => Ok(()),
            Argument::Text(text) => write!(out, " {}", quote(text)),
            Argument::Number(value) => write!(out, " {value}"),
            Argument::Signed(value) => write!(out, " {value}"),
            Argument::Range(start, end) => write!(out, " {start}:{end}"),
        }
    }
}

fn positive(value: &str) -> Result<usize> {
    let count = value.parse().context("expected a positive integer")?;
    ensure!(count > 0, "expected a positive integer");
    Ok(count)
}

pub(crate) struct Word {
    pub span: Range<usize>,
    pub value: String,
}

pub(crate) fn words(text: &str, unfinished: bool) -> Result<Vec<Word>> {
    let mut result = Vec::new();
    let mut start = None;
    let mut active_quote = None;
    let mut escape = false;
    let mut value = String::new();
    for (index, ch) in text.char_indices() {
        ensure!(!ch.is_control(), "command contains a control character");
        if escape {
            value.push(ch);
            escape = false;
        } else if ch == '\\' && active_quote != Some('\'') {
            start.get_or_insert(index);
            escape = true;
        } else if let Some(quote) = active_quote {
            if ch == quote {
                active_quote = None;
            } else {
                value.push(ch);
            }
        } else if matches!(ch, '\'' | '"') {
            start.get_or_insert(index);
            active_quote = Some(ch);
        } else if ch.is_whitespace() {
            if let Some(start) = start.take() {
                result.push(Word {
                    span: start..index,
                    value: std::mem::take(&mut value),
                });
            }
        } else {
            start.get_or_insert(index);
            value.push(ch);
        }
    }
    ensure!(
        unfinished || (!escape && active_quote.is_none()),
        "unfinished quote or escape"
    );
    if let Some(start) = start {
        result.push(Word {
            span: start..text.len(),
            value,
        });
    }
    Ok(result)
}

pub(crate) fn quote(text: &str) -> String {
    if text.is_empty()
        || text
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '\'' | '"' | '\\'))
    {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        text.into()
    }
}
