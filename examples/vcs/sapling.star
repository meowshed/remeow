# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

api_version = 1

def prepare(request, context):
    operation = request["operation"]
    args = request.get("args", {})
    if operation == "probe":
        return {"profile": "sapling-probe"}
    if operation == "head":
        return {"profile": "sapling-parents"}
    if operation == "resolve":
        selector = args["selector"]
        if selector == "HEAD":
            return {"profile": "sapling-parents"}
        return {"profile": "sapling-revision", "args": {"revset": selector}}
    if operation == "inventory":
        if args["base"] == None:
            return {"profile": "sapling-inventory"}
        return {"profile": "sapling-comparison", "args": {"revision": args["base"]}}
    if operation in ["file", "file_info"]:
        return {
            "profile": "sapling-file" if operation == "file" else "sapling-file-info",
            "args": {"revision": args["revision"], "path": "path:" + args["path"]},
        }
    fail("unsupported Sapling read " + operation)

def revision(rows, request):
    operation = request["operation"]
    selector = request["args"]["selector"]
    if selector == "HEAD":
        if len(rows) == 0:
            return {"revision": "0000000000000000000000000000000000000000", "label": "empty"}
        if operation != "head" and len(rows) != 1:
            fail("Sapling working copy has multiple parents; choose one revision with :base REVSET")
        return {"revision": rows[0]["node"], "label": "."}
    if len(rows) != 1:
        fail("Sapling revset must select exactly one revision")
    return {"revision": rows[0]["node"], "label": selector}

def inventory(rows):
    states = {"M": "modified_or_added", "A": "added", "R": "removed", "!": "missing", "?": "untracked", "I": "ignored", "C": "clean"}
    removed = {row["path"]: True for row in rows if row["status"] in ["R", "!"]}
    copies = {}
    for row in rows:
        source = row.get("copy")
        if source:
            copies[source] = copies.get(source, 0) + 1
    entries = []
    for row in rows:
        source = row.get("copy")
        status = states.get(row["status"], "unavailable")
        entry = {"path": row["path"], "status": status}
        if source and status == "added":
            entry["source"] = source
            entry["status"] = "renamed" if source in removed and copies[source] == 1 else "copied"
        entries.append(entry)
    return {"entries": entries}

def file_info(rows, path):
    modes = {"": "regular", "x": "executable", "l": "symlink"}
    for row in rows:
        if row["path"] == path:
            return {"mode": modes.get(row["flags"], "unsupported"), "bytes": row["size"]}
    return {"mode": None}

def decode(input, context):
    request = input["request"]
    operation = request["operation"]
    stdout = input["stdout"]
    if operation == "probe":
        if "Sapling " not in stdout:
            fail("expected the Sapling SCM sl binary")
        return {"version": stdout.strip()}
    rows = json.decode(stdout)
    if operation in ["resolve", "head"]:
        return revision(rows, request)
    if operation == "inventory":
        return inventory(rows)
    if operation == "file_info":
        return file_info(rows, request["args"]["path"])
    fail("unsupported Sapling response " + operation)
