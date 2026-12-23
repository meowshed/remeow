// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{future::pending, io, time::Duration};

use crossterm::event::Event;
use futures_util::{Stream, StreamExt};
use tokio::time::Instant;

use super::workers::{Completion, Workers};

const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

pub enum RuntimeEvent<T> {
    Input(Event),
    InputClosed,
    InputDeadline,
    WorktreeChanged,
    PollConversation,
    Worker(Completion<T>),
    Render,
}

pub struct Runtime<T: Send + 'static> {
    pub workers: Workers<T>,
    dirty: bool,
    next_frame: Instant,
}

impl<T: Send + 'static> Runtime<T> {
    pub fn new(workers: Workers<T>) -> Self {
        Self {
            workers,
            dirty: true,
            next_frame: Instant::now(),
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub async fn next<S>(&mut self, input: &mut S) -> io::Result<RuntimeEvent<T>>
    where
        S: Stream<Item = io::Result<Event>> + Unpin,
    {
        tokio::select! {
            event = input.next() => match event {
                Some(event) => event.map(RuntimeEvent::Input),
                None => Ok(RuntimeEvent::InputClosed),
            },
            completion = next_worker(&mut self.workers) => Ok(RuntimeEvent::Worker(completion)),
            () = tokio::time::sleep_until(self.next_frame), if self.dirty => {
                self.dirty = false;
                self.next_frame = Instant::now() + FRAME_INTERVAL;
                Ok(RuntimeEvent::Render)
            }
        }
    }
}

async fn next_worker<T: Send + 'static>(workers: &mut Workers<T>) -> Completion<T> {
    if workers.has_work()
        && let Some(completion) = workers.next_completion().await
    {
        return completion;
    }
    // Nothing to wake this branch until its caller submits another job.
    pending().await
}
