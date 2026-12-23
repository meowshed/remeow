-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE thread_artifact (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES thread_message(id) ON DELETE CASCADE,
    metadata BLOB NOT NULL CHECK (length(metadata) BETWEEN 1 AND 16384),
    data BLOB CHECK (length(data) BETWEEN 1 AND 4194304)
) STRICT;
CREATE INDEX thread_artifact_message ON thread_artifact(message_id, id);
