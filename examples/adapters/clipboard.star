# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def prepare(packet, context):
    destinations = [target for target in context["targets"] if target["kind"] == "clipboard"]
    if len(destinations) != 1 or destinations[0]["fields"].get("scope") != "local":
        fail("supply exactly one local clipboard target")
    return {"steps": [{
        "kind": "run_profile",
        "target": destinations[0]["id"],
        "label": "Copy review packet to the local clipboard",
        "profile": "local-clipboard",
        "stdin": json.encode(packet),
    }]}
