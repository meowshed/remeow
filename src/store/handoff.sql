-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE queued_handoff (
    packet_id TEXT PRIMARY KEY REFERENCES outbox_packet(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL REFERENCES session(id),
    iteration INTEGER NOT NULL CHECK (iteration > 0),
    consumer TEXT,
    acknowledged INTEGER NOT NULL DEFAULT 0 CHECK (acknowledged IN (0, 1)),
    UNIQUE (session_id, iteration),
    CHECK (acknowledged = 0 OR consumer IS NOT NULL)
) STRICT;
CREATE INDEX queued_handoff_session ON queued_handoff(session_id, iteration);
