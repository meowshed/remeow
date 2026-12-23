-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE agent_binding (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES session(id),
    target BLOB NOT NULL,
    UNIQUE (session_id, id)
) STRICT;

CREATE TABLE active_agent (
    session_id TEXT PRIMARY KEY,
    binding_id INTEGER NOT NULL,
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;

CREATE TABLE outbox_binding (
    packet_id TEXT PRIMARY KEY REFERENCES outbox_packet(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;
