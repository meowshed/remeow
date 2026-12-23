-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE checkpoint_metadata (
    snapshot_id INTEGER PRIMARY KEY REFERENCES snapshot(id) ON DELETE CASCADE,
    metadata BLOB NOT NULL
) STRICT;

CREATE TABLE editor_window (
    before_id INTEGER PRIMARY KEY,
    after_id INTEGER NOT NULL,
    session_id TEXT NOT NULL REFERENCES session(id),
    path BLOB NOT NULL,
    FOREIGN KEY (session_id, before_id) REFERENCES snapshot(session_id, id) ON DELETE CASCADE,
    FOREIGN KEY (session_id, after_id) REFERENCES snapshot(session_id, id) ON DELETE CASCADE,
    CHECK (before_id <> after_id)
) STRICT;
