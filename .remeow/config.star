# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

# Interactive agent sessions in the Rex session containing ReMeow. Loaded only
# with --trust-workspace-config. Requires the remeow-<agent> helpers on PATH.
common = ["HOME", "PATH", "TMPDIR", "REX_BLOCK", "REMEOW_BINARY", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"]
terminal = ["rex", "--autostart=false", "run", "-c", "{target.path}", "--focus=false", "--shell=none"]

def provider_profiles(provider, environment, label):
    helper = "remeow-" + provider
    start = [helper, "--workspace", "{target.path}"]
    focus = {
        "codex": ["--codex-home", "{target.home}", "focus", "{target.thread}"],
        "agy": ["focus", "{target.conversation}", "--transcript", "{target.transcript}"],
        "claude": ["--claude-home", "{target.home}", "focus", "{target.session}"],
    }
    forwarded = ["--env", "XDG_STATE_HOME", "--env", "XDG_CONFIG_HOME", "--env", "REMEOW_BINARY"]
    if provider == "codex":
        forwarded += ["--env", "CODEX_SQLITE_HOME"]
    if provider == "agy":
        forwarded += ["--env", "REMEOW_AGY_BINARY"]
    if provider == "pi":
        forwarded += ["--env", "REMEOW_PI_BINARY"]
    profiles = [
        command_profile(id = provider + "-discover", purpose = "discover", target_kind = "workspace", argv = start + ["discover"], env_allow = common + environment),
        command_profile(id = provider + "-launch", purpose = "launch", target_kind = "workspace", argv = start + ["launch", "--model", "{arg.model}", "--"] + terminal + forwarded + ["--label", label, "--"], env_allow = common + environment, parameters = {"model": "token"}),
        command_profile(id = provider + "-wake", purpose = "wake", target_kind = provider, parameters = {"delivery": "token"}, argv = [helper] + wake_targets[provider] + ["{arg.delivery}"], env_allow = common + environment),
    ]
    if provider in focus:
        profiles.append(command_profile(id = provider + "-focus", purpose = "focus", target_kind = provider, argv = [helper] + focus[provider], env_allow = common + environment))
    return profiles

# Start a turn in the bound session after publication, without terminal input.
wake_targets = {
    "codex": ["--codex-home", "{target.home}", "wake", "{target.thread}"],
    "claude": ["--claude-home", "{target.home}", "wake", "{target.session}"],
    "agy": ["wake", "{target.conversation}"],
    "pi": ["--agent-dir", "{target.agent_dir}", "--session-dir", "{target.session_dir}", "wake", "{target.session}"],
}

def provider_lifecycle(provider):
    result = {"discover": "discover", "launch": "launch", "profiles": [provider + "-discover", provider + "-launch"], "chat_wake_profile": provider + "-wake", "review_wake_profile": provider + "-wake", "wake_from_binding": True}
    if provider != "pi":
        # The Pi helper has no Rex focus operation.
        result.update({"focus_profile": provider + "-focus", "focus_from_binding": True})
    return result

def provider_adapter(provider, models):
    return adapter(id = provider, module = provider + ".star", review_delivery = False, agents = {provider: {"provider": provider, "models": models}}, lifecycle = provider_lifecycle(provider))

settings = config(
    command_profiles = provider_profiles("codex", ["CODEX_HOME", "CODEX_SQLITE_HOME", "REMEOW_CODEX_BINARY"], "Codex") + provider_profiles("agy", ["REMEOW_AGY_BINARY"], "Antigravity") + provider_profiles("claude", ["CLAUDE_CONFIG_DIR", "REMEOW_CLAUDE_BINARY"], "Claude Code") + provider_profiles("pi", ["PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR", "REMEOW_PI_BINARY"], "Pi") + [
        command_profile(id = "rex-focus", purpose = "focus", target_kind = "rex", argv = ["./rex-focus.sh", "{target.server}", "{target.session}", "{target.window}", "{target.block}"], env_allow = common),
        command_profile(id = "rex-send", purpose = "delivery", target_kind = "rex", argv = ["rex", "--autostart=false", "-S", "{target.server}", "send", "-s", "{target.session}", "-b", "{target.block}"], env_allow = common),
        command_profile(id = "rex-editor-tab", purpose = "editor", target_kind = "source", parameters = {"position": "token"}, argv = ["rex", "--autostart=false", "window", "new", "Editor", "--focus=false", "--shell=none", "-c", "{target.worktree}", "--", "nvim", "{arg.position}", "{target.path}"], env_allow = common),
    ],
    adapters = [
        provider_adapter("codex", ["default", "gpt-6.3-astra"]),
        provider_adapter("agy", ["default"]),
        provider_adapter("claude", ["default", "sonnet", "opus", "haiku"]),
        provider_adapter("pi", ["default"]),
        adapter(id = "rex", module = "rex.star", profiles = ["rex-send"], lifecycle = {"focus_profile": "rex-focus"}),
    ],
    editor = editor(module = "rex-editor.star", profiles = ["rex-editor-tab"]),
    agent_defaults = {"adapter": "codex", "agent": "codex", "model": "default"},
    theme = theme(nerd_fonts = True),
    language_servers = [
        language_server(
            id = "rust-analyzer",
            argv = ["rust-analyzer"],
            filetypes = ["rust"],
            root_markers = ["Cargo.toml"],
            workspace_opt_in = ["."],
            env_allow = [
                "PATH",
                "HOME",
                "USERPROFILE",
                "CARGO_HOME",
                "RUSTUP_HOME",
                "RUSTUP_TOOLCHAIN",
                "TMPDIR",
                "TMP",
                "TEMP",
                "SystemRoot",
            ],
        ),
    ],
)
