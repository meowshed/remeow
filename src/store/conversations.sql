-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE conversation_delivery (
    message_id INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    acknowledged INTEGER NOT NULL DEFAULT 0 CHECK (acknowledged IN (0, 1)),
    FOREIGN KEY (session_id, message_id) REFERENCES thread_message(session_id, id),
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;

CREATE TABLE provider_activity (
    session_id TEXT PRIMARY KEY,
    binding_id INTEGER NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    state TEXT NOT NULL,
    observed_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id),
    CHECK (expires_at > observed_at)
) STRICT;

CREATE TABLE provider_reply (
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    event_id TEXT NOT NULL,
    delivery_id TEXT NOT NULL,
    body TEXT NOT NULL,
    message_id INTEGER,
    PRIMARY KEY (session_id, binding_id, event_id),
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id),
    FOREIGN KEY (session_id, message_id) REFERENCES thread_message(session_id, id)
) STRICT;
CREATE INDEX unstructured_reply_message ON provider_reply(message_id);
