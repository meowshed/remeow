# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def open_editor(location, context):
    return {
        "mode": "detached",
        "profile": "rex-editor-tab",
        "destination": "Rex tab Editor",
        "args": {"position": "+call cursor({},{})".format(location["line"], location["column"])},
    }
