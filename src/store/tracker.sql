-- SPDX-FileCopyrightText: 2026 ReMeow contributors
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE linked_task (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    data TEXT NOT NULL
) STRICT;

CREATE TABLE tracker_cache (
    query TEXT PRIMARY KEY NOT NULL,
    data TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
) STRICT;
