-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE review_thread (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT REFERENCES session(id),
    directive_id TEXT,
    state TEXT NOT NULL CHECK (state IN ('open', 'resolved')),
    original_anchor BLOB,
    confirmed_anchor BLOB,
    UNIQUE (session_id, directive_id),
    CHECK (
        (id = 1 AND session_id IS NULL AND directive_id IS NULL AND original_anchor IS NULL AND confirmed_anchor IS NULL)
        OR (id <> 1 AND session_id IS NOT NULL AND original_anchor IS NOT NULL AND confirmed_anchor IS NOT NULL)
    )
) STRICT;
INSERT INTO review_thread (id, state) VALUES (1, 'open');

CREATE TABLE thread_message (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES review_thread(id),
    session_id TEXT NOT NULL REFERENCES session(id),
    agent_binding_id INTEGER,
    reply_to INTEGER,
    delivery_id TEXT,
    body TEXT NOT NULL,
    directive_body INTEGER NOT NULL DEFAULT 0 CHECK (directive_body IN (0, 1)),
    UNIQUE (thread_id, id),
    UNIQUE (session_id, id),
    FOREIGN KEY (thread_id, reply_to) REFERENCES thread_message(thread_id, id),
    FOREIGN KEY (session_id, agent_binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;
CREATE INDEX thread_message_thread ON thread_message(thread_id, id);
CREATE INDEX thread_directive_body ON thread_message(thread_id, id) WHERE directive_body = 1;

CREATE TABLE thread_publication (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    UNIQUE (message_id, binding_id),
    FOREIGN KEY (session_id, message_id) REFERENCES thread_message(session_id, id),
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;
CREATE INDEX thread_publication_recipient ON thread_publication(session_id, binding_id, sequence);

CREATE TABLE thread_read (
    thread_id INTEGER PRIMARY KEY REFERENCES review_thread(id),
    message_id INTEGER NOT NULL,
    FOREIGN KEY (thread_id, message_id) REFERENCES thread_message(thread_id, id)
) STRICT;
