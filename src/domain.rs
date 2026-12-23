// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

/// The workspace and revision of its observed state that a request belongs to.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkspaceVersion {
    pub session: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ticket {
    pub workspace: WorkspaceVersion,
    pub request: u64,
}
