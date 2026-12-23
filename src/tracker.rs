// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::packet::MAX_INSTRUCTION_BYTES;

pub(crate) const MAX_ITEMS: usize = 30;
const MAX_DESCRIPTION: usize = 12 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub provider: String,
    pub project: String,
    pub issue: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub key: Key,
    pub title: String,
    pub url: String,
    pub status: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub shortened: bool,
}

impl Task {
    pub(crate) fn checked(mut self) -> Result<Self> {
        ensure!(
            atom(&self.key.provider, 128)
                && atom(&self.key.issue, 128)
                && !self.key.project.is_empty()
                && self.key.project.len() <= 256
                && self
                    .key
                    .project
                    .split('/')
                    .all(|segment| atom(segment, 128)),
            "invalid tracker task identity"
        );
        ensure!(
            self.url.starts_with("https://")
                && self.url.len() <= 2048
                && !self
                    .url
                    .chars()
                    .any(|ch| ch.is_control() || ch.is_whitespace()),
            "tracker task needs a valid HTTPS source URL"
        );
        self.title = cleaned(&self.title, 512, false);
        self.status = cleaned(&self.status, 64, false);
        let description = cleaned(&self.description, MAX_DESCRIPTION, true);
        self.shortened |= description.len() < self.description.trim().len();
        self.description = description;
        ensure!(
            !self.title.is_empty() && !self.status.is_empty(),
            "tracker task needs a title and status"
        );
        Ok(self)
    }

    pub(crate) fn instruction(&self, include_description: bool) -> String {
        let header = format!(
            "{} · {} #{}\n{}",
            self.title, self.key.project, self.key.issue, self.url
        );
        if include_description && !self.description.is_empty() {
            let allowance = MAX_INSTRUCTION_BYTES.saturating_sub(header.len() + 2);
            format!("{header}\n\n{}", truncate(&self.description, allowance))
        } else {
            header
        }
    }

    pub(crate) fn branch_suffix(&self) -> String {
        let slug = self
            .title
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>()
            .join("-");
        let slug = truncate(&slug, 48).trim_end_matches('-');
        if slug.is_empty() {
            self.key.issue.clone()
        } else {
            format!("{}-{slug}", self.key.issue)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LinkedTask {
    pub task: Task,
    pub fetched_at: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub tasks: Vec<Task>,
    pub fetched_at: i64,
}

impl Page {
    pub(crate) fn into_detail(self) -> Result<LinkedTask> {
        let [task]: [Task; 1] = self
            .tasks
            .try_into()
            .map_err(|_| anyhow::anyhow!("tracker did not return one issue"))?;
        Ok(LinkedTask {
            task,
            fetched_at: self.fetched_at,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Query {
    pub provider: String,
    pub project: String,
    pub selection: Selection,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", content = "value", rename_all = "snake_case")]
pub(crate) enum Selection {
    List(String),
    View(String),
}

impl Query {
    pub(crate) fn for_key(key: &Key) -> Self {
        Self {
            provider: key.provider.clone(),
            project: key.project.clone(),
            selection: Selection::View(key.issue.clone()),
        }
    }

    pub(crate) fn from_input(provider: &str, project: &str, input: &str) -> Result<Self> {
        let input = input.trim();
        ensure!(
            input.len() <= 512 && !input.chars().any(char::is_control),
            "search needs at most 512 bytes of single-line text"
        );
        let project = project.trim();
        if input.starts_with("https://") || input.starts_with("http://") {
            ensure!(provider == "github", "use a task ID for this tracker");
            let (project, issue) = github_issue_url(input)?;
            return Ok(Self {
                provider: provider.into(),
                project,
                selection: Selection::View(issue),
            });
        }
        let project = if provider == "github" {
            github_project(project)?
        } else {
            ensure!(
                !project.is_empty()
                    && project.len() <= 256
                    && project.split('/').all(|part| atom(part, 128)),
                "enter a tracker project",
            );
            project.into()
        };
        let selection = if provider == "github"
            && (input.starts_with('#')
                || (!input.is_empty() && input.bytes().all(|ch| ch.is_ascii_digit())))
        {
            Selection::View(issue_number(input.trim_start_matches('#'))?)
        } else if provider != "github"
            && let Some(key) = input.strip_prefix('=')
        {
            ensure!(atom(key, 128), "enter a valid task ID after =");
            Selection::View(key.into())
        } else {
            Selection::List(input.into())
        };
        Ok(Self {
            provider: provider.into(),
            project,
            selection,
        })
    }
}

pub(crate) fn github_issue_url(value: &str) -> Result<(String, String)> {
    let path = value
        .strip_prefix("https://github.com/")
        .context("enter a GitHub issue URL or issue number")?;
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let (project, issue) = path
        .split_once("/issues/")
        .context("enter a GitHub issue URL ending in /issues/NUMBER")?;
    Ok((
        github_project(project)?,
        issue_number(issue.trim_end_matches('/'))?,
    ))
}

pub(crate) fn github_remote(value: &str) -> Option<String> {
    let value = value.trim();
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .into_iter()
    .find_map(|prefix| value.strip_prefix(prefix))?;
    let path = path.trim_end_matches('/');
    github_project(path.strip_suffix(".git").unwrap_or(path)).ok()
}

fn github_project(value: &str) -> Result<String> {
    let (owner, repo) = value
        .split_once('/')
        .context("enter a GitHub repository as OWNER/REPO")?;
    ensure!(
        atom(owner, 100) && atom(repo, 100),
        "enter a GitHub repository as OWNER/REPO"
    );
    Ok(value.to_ascii_lowercase())
}

fn issue_number(value: &str) -> Result<String> {
    let number: u64 = value.parse().context("enter a positive issue number")?;
    ensure!(
        number > 0 && value.bytes().all(|ch| ch.is_ascii_digit()),
        "enter a positive issue number"
    );
    Ok(number.to_string())
}

fn atom(value: &str, limit: usize) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && value.len() <= limit
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.'))
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or_default()
}

fn truncate(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit.min(text.len()))]
}

fn cleaned(text: &str, limit: usize, multiline: bool) -> String {
    let mut result = String::new();
    for ch in text.trim().chars() {
        let ch = if ch.is_control() && !(multiline && matches!(ch, '\n' | '\t')) {
            ' '
        } else {
            ch
        };
        if result.len() + ch.len_utf8() > limit {
            break;
        }
        result.push(ch);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_includes_only_the_selected_issue_content() {
        let task = Task {
            key: Key {
                provider: "github".into(),
                project: "example/project".into(),
                issue: "42".into(),
            },
            title: "Check router retries".into(),
            url: "https://github.com/example/project/issues/42".into(),
            status: "OPEN".into(),
            description: format!("Issue criteria\n{}", "é".repeat(MAX_DESCRIPTION)),
            shortened: false,
        }
        .checked()
        .unwrap();
        assert!(task.shortened);
        assert!(task.description.len() <= MAX_DESCRIPTION);
        let header = "Check router retries · example/project #42\nhttps://github.com/example/project/issues/42";
        assert_eq!(task.instruction(false), header);
        let with_description = task.instruction(true);
        assert_eq!(
            with_description,
            format!("{header}\n\n{}", task.description)
        );
        assert!(with_description.len() <= MAX_INSTRUCTION_BYTES);
    }
}
