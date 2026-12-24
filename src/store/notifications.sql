-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE receiver_notification (
    id INTEGER PRIMARY KEY,
    packet_id TEXT UNIQUE REFERENCES queued_handoff(packet_id) ON DELETE CASCADE,
    message_id INTEGER UNIQUE REFERENCES conversation_delivery(message_id) ON DELETE CASCADE,
    generation INTEGER NOT NULL CHECK (generation > 0),
    state TEXT NOT NULL CHECK (state IN ('sending', 'requested', 'failed')),
    detail TEXT,
    observed_at INTEGER NOT NULL,
    CHECK ((packet_id IS NULL) != (message_id IS NULL))
) STRICT;
