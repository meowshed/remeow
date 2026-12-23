-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE workspace (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    backend TEXT NOT NULL,
    identity BLOB NOT NULL,
    root BLOB NOT NULL
) STRICT;

CREATE TABLE session (
    id TEXT PRIMARY KEY,
    baseline_label TEXT NOT NULL,
    baseline_revision TEXT,
    version INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL
) STRICT;

CREATE TABLE snapshot (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES session(id),
    baseline_revision TEXT,
    pinned INTEGER NOT NULL CHECK (pinned IN (0, 1)),
    UNIQUE (session_id, id)
) STRICT;

CREATE TABLE blob (
    digest BLOB PRIMARY KEY,
    bytes BLOB NOT NULL
) STRICT;

CREATE TABLE snapshot_file (
    snapshot_id INTEGER NOT NULL REFERENCES snapshot(id) ON DELETE CASCADE,
    path BLOB NOT NULL,
    kind TEXT NOT NULL,
    permissions INTEGER,
    blob_digest BLOB REFERENCES blob(digest),
    opaque_revision TEXT,
    PRIMARY KEY (snapshot_id, path),
    CHECK (
        (kind = 'absent' AND permissions IS NULL AND blob_digest IS NULL AND opaque_revision IS NULL)
        OR (kind = 'regular' AND permissions BETWEEN 0 AND 4095 AND permissions IS NOT NULL AND blob_digest IS NOT NULL AND opaque_revision IS NULL)
        OR (kind = 'symlink' AND permissions IS NULL AND blob_digest IS NOT NULL AND opaque_revision IS NULL)
        OR (kind IN ('gitlink', 'nested_repository') AND permissions IS NULL AND blob_digest IS NULL)
    )
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_file_blob ON snapshot_file(blob_digest) WHERE blob_digest IS NOT NULL;

CREATE TABLE mutation_journal (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES session(id),
    before_id INTEGER NOT NULL,
    after_id INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'applied', 'not_applied', 'needs_attention')),
    FOREIGN KEY (session_id, before_id) REFERENCES snapshot(session_id, id),
    FOREIGN KEY (session_id, after_id) REFERENCES snapshot(session_id, id),
    CHECK (before_id <> after_id)
) STRICT;
CREATE INDEX mutation_before ON mutation_journal(before_id);
CREATE INDEX mutation_after ON mutation_journal(after_id);

CREATE TABLE outbox_packet (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES session(id),
    snapshot_id INTEGER NOT NULL UNIQUE,
    packet BLOB NOT NULL,
    FOREIGN KEY (session_id, snapshot_id) REFERENCES snapshot(session_id, id)
) STRICT;

CREATE TABLE delivery_attempt (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    packet_id TEXT NOT NULL REFERENCES outbox_packet(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('in_progress', 'succeeded', 'failed', 'interrupted')),
    detail TEXT
) STRICT;
CREATE INDEX delivery_attempt_packet ON delivery_attempt(packet_id, id);
CREATE UNIQUE INDEX one_active_attempt ON delivery_attempt(packet_id)
    WHERE state IN ('in_progress', 'succeeded');
