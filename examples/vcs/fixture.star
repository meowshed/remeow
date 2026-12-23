# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def prepare(request, context):
    operation = request["operation"]
    args = request.get("args", {})
    return {
        "profile": "fixture-vcs",
        "args": {
            "operation": operation,
            "first": args.get("selector") or args.get("base") or args.get("revision") or "none",
            "second": args.get("path") or "none",
        },
    }

def decode(input, context):
    return json.decode(input["stdout"])
