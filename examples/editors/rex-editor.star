api_version = 1

def open_editor(location, context):
    return {
        "mode": "detached",
        "profile": "rex-editor-tab",
        "destination": "Rex tab Editor",
        "args": {"position": "+{}".format(location["line"])},
    }
