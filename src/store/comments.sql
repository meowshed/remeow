-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE comment_event (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    thread_id INTEGER NOT NULL REFERENCES review_thread(id),
    message_id INTEGER,
    state TEXT NOT NULL,
    anchor BLOB,
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id),
    FOREIGN KEY (thread_id, message_id) REFERENCES thread_message(thread_id, id)
) STRICT;
CREATE INDEX comment_event_feed ON comment_event(session_id, binding_id, sequence);
CREATE INDEX comment_event_thread ON comment_event(session_id, binding_id, thread_id, sequence);

INSERT INTO comment_event (session_id, binding_id, thread_id, message_id, state, anchor)
SELECT p.session_id, p.binding_id, t.id, m.id, t.state, t.confirmed_anchor
FROM thread_publication p JOIN thread_message m ON m.id = p.message_id
JOIN review_thread t ON t.id = m.thread_id ORDER BY p.sequence;

CREATE TRIGGER comment_message_insert AFTER INSERT ON thread_publication
BEGIN
    INSERT INTO comment_event (session_id, binding_id, thread_id, message_id, state, anchor)
    SELECT NEW.session_id, NEW.binding_id, t.id, m.id, t.state, t.confirmed_anchor
    FROM thread_message m JOIN review_thread t ON t.id = m.thread_id WHERE m.id = NEW.message_id;
END;

CREATE TRIGGER comment_thread_update AFTER UPDATE OF state, confirmed_anchor ON review_thread
WHEN OLD.state <> NEW.state OR OLD.confirmed_anchor IS NOT NEW.confirmed_anchor
BEGIN
    INSERT INTO comment_event (session_id, binding_id, thread_id, state, anchor)
    SELECT DISTINCT p.session_id, p.binding_id, NEW.id, NEW.state, NEW.confirmed_anchor
    FROM thread_message m JOIN thread_publication p ON p.message_id = m.id WHERE m.thread_id = NEW.id;
END;

CREATE TABLE comment_consumer (
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    scope INTEGER NOT NULL,
    consumer TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    PRIMARY KEY (session_id, binding_id, scope, consumer),
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id)
) STRICT;

CREATE TABLE comment_request (
    session_id TEXT NOT NULL,
    binding_id INTEGER NOT NULL,
    client_id TEXT NOT NULL,
    request BLOB NOT NULL,
    thread_id INTEGER NOT NULL,
    message_id INTEGER NOT NULL,
    PRIMARY KEY (session_id, binding_id, client_id),
    FOREIGN KEY (session_id, binding_id) REFERENCES agent_binding(session_id, id),
    FOREIGN KEY (thread_id, message_id) REFERENCES thread_message(thread_id, id)
) STRICT;
