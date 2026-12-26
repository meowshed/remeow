// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    io,
    pin::Pin,
    process::ExitStatus,
    time::Duration,
};

use tokio::{
    process::Command,
    task::{Id, JoinSet},
};
use tokio_util::sync::CancellationToken;

use crate::domain::{Ticket, WorkspaceVersion};

type Job<T> = Box<
    dyn FnOnce(CancellationToken) -> Pin<Box<dyn Future<Output = io::Result<T>> + Send>> + Send,
>;

const EFFECT_CAPACITY: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadKind {
    Refresh,
    Search,
    Picker,
    PickerPreview,
    LanguagePlan,
    Config,
    Conversation,
    Tracker,
    Dashboard,
    LiveStatus,
    Checks,
    References,
    Artifact,
    WorktreeFiles,
    AgentCheck,
    Colors,
}

impl ReadKind {
    const ALL: [Self; 16] = [
        Self::Refresh,
        Self::Search,
        Self::Config,
        Self::Conversation,
        Self::Picker,
        Self::PickerPreview,
        Self::LanguagePlan,
        Self::Tracker,
        Self::Dashboard,
        Self::LiveStatus,
        Self::Checks,
        Self::References,
        Self::Artifact,
        Self::WorktreeFiles,
        Self::AgentCheck,
        Self::Colors,
    ];

    fn index(self) -> usize {
        match self {
            Self::Refresh => 0,
            Self::Search => 1,
            Self::Config => 2,
            Self::Conversation => 3,
            Self::Picker => 4,
            Self::PickerPreview => 5,
            Self::LanguagePlan => 6,
            Self::Tracker => 7,
            Self::Dashboard => 8,
            Self::LiveStatus => 9,
            Self::Checks => 10,
            Self::References => 11,
            Self::Artifact => 12,
            Self::WorktreeFiles => 13,
            Self::AgentCheck => 14,
            Self::Colors => 15,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lane {
    Read(ReadKind),
    Effect,
}

#[derive(Debug)]
pub struct Completion<T> {
    pub ticket: Ticket,
    pub lane: Lane,
    pub result: io::Result<T>,
}

struct Work<T> {
    ticket: Ticket,
    job: Job<T>,
}

struct Running {
    ticket: Ticket,
    lane: Lane,
    cancel: CancellationToken,
}

/// Coalescing read lanes and a FIFO lane for user effects. Submit work from
/// the application loop, inside a Tokio runtime.
pub struct Workers<T: Send + 'static> {
    workspace: WorkspaceVersion,
    request: u64,
    latest: [Option<Ticket>; ReadKind::ALL.len()],
    pending: [Option<Work<T>>; ReadKind::ALL.len()],
    effects: VecDeque<Work<T>>,
    tasks: JoinSet<io::Result<T>>,
    running: HashMap<Id, Running>,
}

impl<T: Send + 'static> Workers<T> {
    pub fn new(workspace: WorkspaceVersion) -> Self {
        Self {
            workspace,
            request: 0,
            latest: [None; ReadKind::ALL.len()],
            pending: std::array::from_fn(|_| None),
            effects: VecDeque::new(),
            tasks: JoinSet::new(),
            running: HashMap::new(),
        }
    }

    pub fn set_workspace(&mut self, workspace: WorkspaceVersion) {
        if self.workspace == workspace {
            return;
        }
        let session_changed = self.workspace.session != workspace.session;
        self.workspace = workspace;
        for kind in ReadKind::ALL {
            match kind {
                ReadKind::Config => {}
                ReadKind::Tracker if !session_changed => {}
                kind => self.cancel_read(kind),
            }
        }
    }

    pub fn cancel_read(&mut self, kind: ReadKind) {
        self.pending[kind.index()] = None;
        self.latest[kind.index()] = None;
        for running in self.running.values() {
            if running.lane == Lane::Read(kind) {
                running.cancel.cancel();
            }
        }
    }

    pub fn read<F, Fut>(&mut self, kind: ReadKind, job: F) -> Ticket
    where
        F: FnOnce(CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = io::Result<T>> + Send + 'static,
    {
        self.submit_read(kind, Box::new(|token| Box::pin(job(token))))
    }

    /// The closure runs on Tokio's blocking pool with the same per-lane bound.
    /// It should check its token between units of work and return promptly.
    pub fn read_blocking<F>(&mut self, kind: ReadKind, job: F) -> Ticket
    where
        F: FnOnce(CancellationToken) -> io::Result<T> + Send + 'static,
    {
        self.read(kind, move |token| async move {
            tokio::task::spawn_blocking(move || job(token))
                .await
                .map_err(io::Error::other)?
        })
    }

    fn submit_read(&mut self, kind: ReadKind, job: Job<T>) -> Ticket {
        let lane = Lane::Read(kind);
        for running in self.running.values() {
            if running.lane == lane {
                running.cancel.cancel();
            }
        }
        let ticket = self.ticket();
        self.latest[kind.index()] = Some(ticket);
        self.pending[kind.index()] = Some(Work { ticket, job });
        self.start_ready();
        ticket
    }

    /// Reserve capacity before accepting the action. A full lane returns
    /// `WouldBlock` without executing the supplied closure.
    pub fn effect<F, Fut>(&mut self, job: F) -> io::Result<Ticket>
    where
        F: FnOnce(CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = io::Result<T>> + Send + 'static,
    {
        let occupied = self.effects.len() + usize::from(self.is_running(Lane::Effect));
        if occupied >= EFFECT_CAPACITY {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "effect queue is full",
            ));
        }
        let ticket = self.ticket();
        self.effects.push_back(Work {
            ticket,
            job: Box::new(|token| Box::pin(job(token))),
        });
        self.start_ready();
        Ok(ticket)
    }

    fn ticket(&mut self) -> Ticket {
        self.request += 1;
        Ticket {
            workspace: self.workspace,
            request: self.request,
        }
    }

    fn is_running(&self, lane: Lane) -> bool {
        self.running.values().any(|work| work.lane == lane)
    }

    fn start_ready(&mut self) {
        for kind in ReadKind::ALL {
            let lane = Lane::Read(kind);
            if !self.is_running(lane)
                && let Some(work) = self.pending[kind.index()].take()
            {
                self.start(lane, work);
            }
        }
        if !self.is_running(Lane::Effect)
            && let Some(work) = self.effects.pop_front()
        {
            self.start(Lane::Effect, work);
        }
    }

    fn start(&mut self, lane: Lane, work: Work<T>) {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let id = self
            .tasks
            .spawn(async move { (work.job)(token).await })
            .id();
        self.running.insert(
            id,
            Running {
                ticket: work.ticket,
                lane,
                cancel,
            },
        );
    }

    pub(crate) fn reading(&self, kind: ReadKind) -> bool {
        self.pending[kind.index()].is_some()
            || self.running.values().any(|work| {
                work.lane == Lane::Read(kind) && Some(work.ticket) == self.latest[kind.index()]
            })
    }

    pub(super) fn has_work(&self) -> bool {
        !self.tasks.is_empty()
    }

    /// Obsolete read results are discarded. Effects report their result even
    /// after a workspace switch or a worker panic.
    pub async fn next_completion(&mut self) -> Option<Completion<T>> {
        while let Some(joined) = self.tasks.join_next_with_id().await {
            let (id, result) = match joined {
                Ok((id, result)) => (id, result),
                Err(error) => (error.id(), Err(io::Error::other(error))),
            };
            let running = self.running.remove(&id).expect("tracked worker");
            self.start_ready();
            if let Lane::Read(kind) = running.lane
                && self.latest[kind.index()] != Some(running.ticket)
            {
                continue;
            }
            return Some(Completion {
                ticket: running.ticket,
                lane: running.lane,
                result,
            });
        }
        None
    }

    /// Cancel obsolete reads and return each remaining accepted effect result.
    /// Effect jobs must have a finite lifetime so draining cannot hang.
    pub async fn shutdown(mut self) -> Vec<Completion<T>> {
        for kind in ReadKind::ALL {
            self.cancel_read(kind);
        }
        let mut completed = Vec::new();
        while let Some(result) = self.next_completion().await {
            completed.push(result);
        }
        completed
    }
}

/// Wait for a directly owned child. On cancellation or timeout, kill and reap
/// it before reporting completion. Callers configure the child's I/O.
pub async fn run_child(
    mut command: Command,
    cancel: CancellationToken,
    timeout: Duration,
) -> io::Result<ExitStatus> {
    if cancel.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut child = command.kill_on_drop(true).spawn()?;
    let kind = tokio::select! {
        biased;
        status = child.wait() => return status,
        () = cancel.cancelled() => io::ErrorKind::Interrupted,
        () = tokio::time::sleep(timeout) => io::ErrorKind::TimedOut,
    };
    child.start_kill()?;
    child.wait().await?;
    Err(kind.into())
}
