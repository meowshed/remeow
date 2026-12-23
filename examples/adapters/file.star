# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def prepare(packet, context):
    targets = [target for target in context["targets"] if target["kind"] == "file"]
    if len(targets) != 1:
        fail("supply exactly one approved output path")
    return {"steps": [{
        "kind": "publish_file",
        "target": targets[0]["id"],
        "label": "Publish review packet as JSON",
        "payload": json.encode(packet),
    }]}
