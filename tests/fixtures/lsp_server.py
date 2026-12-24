"""A deterministic stdio language server used by Remeow's protocol tests."""

import json
from pathlib import Path
import sys


log = Path(sys.argv[1])
encoding = sys.argv[2]
stdin = sys.stdin.buffer
stdout = sys.stdout.buffer
held = None
uri = None
previous = None
semantic_calls = 0


def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    stdout.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    stdout.flush()


def reply(request, result):
    send({"id": request["id"], "result": result})


def receive():
    fields = {}
    while True:
        line = stdin.readline()
        if not line:
            return None
        if line == b"\r\n":
            break
        key, value = line.decode().split(":", 1)
        fields[key.lower()] = value.strip()
    return json.loads(stdin.read(int(fields["content-length"])))


def record(value):
    with log.open("a", encoding="utf-8") as file:
        file.write(json.dumps(value) + "\n")


range_at_start = {
    "start": {"line": 0, "character": 0},
    "end": {"line": 0, "character": 1},
}


def diagnose(version, text):
    send({
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "version": version,
            "diagnostics": [{"range": range_at_start, "severity": 2, "message": text}],
        },
    })


def hierarchy_item(name, source_uri, line=0, kind=12):
    start = {"line": line, "character": 0}
    selection = {"start": start, "end": {"line": line, "character": 5}}
    return {"name": name, "kind": kind, "uri": source_uri,
            "range": selection, "selectionRange": selection,
            "detail": "fixture", "data": {"opaque": name}}


def call_range(line, start, end):
    return {"start": {"line": line, "character": start}, "end": {"line": line, "character": end}}


while message := receive():
    method = message.get("method")
    if method == "initialize":
        record({"initialize": True})
        references = (message["params"].get("initializationOptions") or {}).get(
            "testReferences", False
        )
        semantic = (message["params"].get("initializationOptions") or {}).get("testSemantic", False)
        capabilities = {
            "positionEncoding": encoding,
            "textDocumentSync": {"openClose": True, "change": 2},
            "definitionProvider": True,
            "implementationProvider": True,
            "callHierarchyProvider": True,
            "typeHierarchyProvider": True,
            "referencesProvider": references,
            "hoverProvider": True,
            "workspaceSymbolProvider": True,
        }
        navigation = (message["params"].get("initializationOptions") or {}).get("testNavigation", False)
        hold_highlights = (message["params"].get("initializationOptions") or {}).get("testHoldHighlights", False)
        if navigation:
            capabilities.update({"declarationProvider": True, "typeDefinitionProvider": True, "documentSymbolProvider": True, "documentHighlightProvider": True})
            assert message["params"]["capabilities"]["textDocument"]["documentSymbol"]["hierarchicalDocumentSymbolSupport"]
            assert message["params"]["capabilities"]["textDocument"]["typeDefinition"]["linkSupport"]
        refresh_semantic = (message["params"].get("initializationOptions") or {}).get("testRefreshSemantic", False)
        if refresh_semantic:
            assert message["params"]["capabilities"]["workspace"]["semanticTokens"]["refreshSupport"]
        if semantic:
            assert message["params"]["capabilities"]["textDocument"]["semanticTokens"]["requests"]["full"]
            capabilities["semanticTokensProvider"] = {"full": True, "legend": {"tokenTypes": ["parameter"], "tokenModifiers": ["declaration"]}}
        reply(message, {"capabilities": capabilities})
    elif method == "initialized":
        send({"id": "edit-request", "method": "workspace/applyEdit", "params": {"edit": {}}})
    elif message.get("id") == "edit-request":
        record({"edit_error": message.get("error", {}).get("code")})
    elif method in {"textDocument/didOpen", "textDocument/didChange"}:
        params = message["params"]
        document = params["textDocument"]
        uri = document["uri"]
        version = document["version"]
        if previous is not None:
            diagnose(previous, "STALE_DIAGNOSTIC")
        diagnose(version + 5, "FUTURE_DIAGNOSTIC")
        diagnose(version, f"MOCK_DIAGNOSTIC_{version}")
        if "contentChanges" in params:
            record({"change": params["contentChanges"][0]["range"]})
        previous = version
    elif method == "textDocument/semanticTokens/full":
        record({"semantic": message["params"]["textDocument"]["uri"]})
        semantic_calls += 1
        if refresh_semantic and semantic_calls == 1:
            reply(message, None)
            send({"id": "refresh-test", "method": "workspace/semanticTokens/refresh", "params": None})
        else:
            reply(message, {"data": [0, 0, 5, 0, 1]})
    elif message.get("id") == "refresh-test":
        record({"refresh_ack": "result" in message and message["result"] is None})
    elif method in {"textDocument/prepareCallHierarchy", "textDocument/prepareTypeHierarchy"}:
        location = message["params"]["textDocument"]["uri"]
        kind = 12 if "Call" in method else 5
        name = "first" if kind == 12 else "RootType"
        reply(message, [hierarchy_item(name, location, kind=kind), hierarchy_item("alternative", location, kind=kind)])
    elif method in {"callHierarchy/incomingCalls", "callHierarchy/outgoingCalls", "typeHierarchy/supertypes", "typeHierarchy/subtypes"}:
        item = message["params"]["item"]
        assert item["data"] == {"opaque": item["name"]}
        record({"hierarchy_method": method, "item": item["name"]})
        location = item["uri"]
        if method == "callHierarchy/incomingCalls":
            reply(message, [{"from": hierarchy_item("caller", location, 1), "fromRanges": [call_range(1, 1, 3), call_range(1, 3, 5)]},
                            {"from": item, "fromRanges": [call_range(0, 0, 2)]},
                            {"from": hierarchy_item("external", "file:///outside-remeow.c"), "fromRanges": [call_range(0, 0, 2)]}])
        elif method == "callHierarchy/outgoingCalls":
            reply(message, [{"to": hierarchy_item("callee", location, 1), "fromRanges": [call_range(0, 1, 3)]}])
        else:
            reply(message, [hierarchy_item("BaseType" if method.endswith("supertypes") else "ChildType", location, 1, 5)])
    elif method == "textDocument/definition":
        uri = message["params"]["textDocument"]["uri"]
        record({"definition": message["params"]["position"]})
        reply(message, [
            {"uri": "file:///outside-remeow.txt", "range": range_at_start},
            {"targetUri": uri, "targetSelectionRange": range_at_start},
        ])
    elif method in {"textDocument/declaration", "textDocument/typeDefinition"}:
        uri = message["params"]["textDocument"]["uri"]
        record({method: message["params"]["position"]})
        if method.endswith("declaration"):
            reply(message, {"targetUri": uri, "targetSelectionRange": call_range(1, 0, 1)})
        else:
            reply(message, [{"uri": uri, "range": call_range(0, 0, 1)}, {"targetUri": uri, "targetSelectionRange": call_range(1, 0, 1)}])
    elif method == "textDocument/documentSymbol":
        uri = message["params"]["textDocument"]["uri"]
        record({"documentSymbol": uri})
        reply(message, [
            {"name": "Outer", "kind": 2, "range": call_range(0, 0, 5), "selectionRange": call_range(0, 0, 1),
             "children": [{"name": "inner", "kind": 12, "range": call_range(1, 0, 5), "selectionRange": call_range(1, 0, 1)}]},
            {"name": "flat", "kind": 13, "containerName": "Container", "location": {"uri": uri, "range": call_range(0, 0, 1)}}
        ])
    elif method == "textDocument/documentHighlight":
        record({"documentHighlight": message["params"]["position"]})
        if hold_highlights:
            record({"heldHighlight": True})
            continue
        reply(message, [{"range": call_range(0, 0, 5), "kind": 2}, {"range": call_range(1, 0, 5), "kind": 3}])
    elif method == "textDocument/implementation":
        record({"implementation": message["params"]["position"]})
        location = message["params"]["textDocument"]["uri"]
        reply(message, [{"uri": location, "range": range_at_start}, {"targetUri": location.rsplit("/", 1)[0] + "/extra.c", "targetSelectionRange": range_at_start}])
    elif method == "textDocument/hover":
        reply(message, {"contents": {"kind": "plaintext", "value": "MOCK_HOVER"}})
    elif method == "textDocument/references" and references:
        record({"references": message["params"]["context"]["includeDeclaration"]})
        location = {"uri": uri.rsplit("/", 1)[0] + "/extra.rs", "range": range_at_start}
        reply(message, [{"uri": uri, "range": range_at_start}, location, location])
    elif method == "workspace/symbol":
        query = message["params"]["query"]
        if query == "crash":
            sys.exit(3)
        if query == "hold":
            record({"held": message["id"]})
            held = message
        else:
            reply(message, [{"name": "MOCK_SYMBOL", "kind": 12, "location": {"uri": uri, "range": range_at_start}}])
    elif method == "$/cancelRequest":
        record({"cancel": message["params"]["id"]})
        if held is not None:
            reply(held, [])
            held = None
    elif method == "shutdown":
        record({"shutdown": True})
        reply(message, None)
    elif method == "exit":
        break
