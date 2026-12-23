# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def prepare_for(host, packet, context):
    candidates = [target for target in context["targets"] if target["kind"] == host]
    if len(candidates) != 1:
        fail("supply exactly one observed " + host + " destination")
    target = candidates[0]
    fields = target["fields"]
    for key in ["socket", "session", "pane", "workspace", "identity", "tag"]:
        if not fields.get(key):
            fail("observe the local pane before requesting delivery")
    if not fields["socket"].startswith("/") or not fields["tag"].startswith("remeow-"):
        fail("compatibility paste requires an explicit local receiver readiness tag")
    return {"steps": [{
        "kind": "run_profile",
        "target": target["id"],
        "label": "Paste into verified " + host + " receiver",
        "profile": host + "-paste",
        "stdin": json.encode(packet),
        "timeout_ms": 10000,
    }]}

def prepare_tmux(packet, context):
    return prepare_for("tmux", packet, context)

def prepare_zellij(packet, context):
    return prepare_for("zellij", packet, context)

def launch_tmux(request, context):
    return {"profile": "tmux-launch", "args": {"agent": request["agent"], "model": request["model"]}}

def launch_zellij(request, context):
    return {"profile": "zellij-launch", "args": {"agent": request["agent"], "model": request["model"]}}
