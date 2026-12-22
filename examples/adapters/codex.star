api_version = 1

def discover(request, context):
    return {"profile": "codex-discover", "timeout_ms": 15000}

def launch(request, context):
    return {
        "profile": "codex-launch",
        "args": {"model": request["model"] or "default"},
        "timeout_ms": 30000,
    }
