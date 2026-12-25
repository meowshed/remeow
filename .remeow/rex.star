# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def full_id(value, prefix):
    if not value.startswith(prefix):
        return False
    parts = value[len(prefix):].split("-")
    return [len(part) for part in parts] == [8, 4, 4, 4, 12] and all([
        char in "0123456789abcdef" for part in parts for char in part.elems()
    ])

def prepare(packet, context):
    targets = [target for target in context["targets"] if target["kind"] == "rex"]
    if len(targets) != 1:
        fail("supply exactly one explicit Rex destination")
    selected = targets[0]
    fields = selected["fields"]
    if not fields.get("server", "").startswith("unix:///"):
        fail("supply an explicit local Rex Unix address")
    if not full_id(fields.get("session", ""), "session:") or not full_id(fields.get("block", ""), "block:"):
        fail("supply full Rex session and block IDs")
    return {"steps": [{
        "kind": "run_profile",
        "target": selected["id"],
        "label": "Paste review packet into Rex",
        "profile": "rex-send",
        "stdin": json.encode(packet),
        "timeout_ms": 10000,
    }]}
