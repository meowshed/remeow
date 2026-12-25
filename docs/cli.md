# CLI reference

Generated from ReMeow 0.1.0-alpha. Use `--help` for the installed version.

Each section includes the exact public arguments and flags.

## `remeow`

```text
A local terminal workbench for reviewing changes made with coding agents

Usage: remeow [OPTIONS] [COMMAND]

Commands:
  adapter   Preview or execute a user-scripted delivery
  agent     Inspect or connect a concrete agent instance
  agents    Install or diagnose integration pieces for supported agents
  comments  Read and post review thread messages for a bound agent
  handoff   Preview, publish or consume a durable review handoff
  state     Capture and inspect durable worktree review state
  config    Validate or inspect the effective Starlark configuration
  vcs       Inspect or approve a configured repository backend
  daemon    Manage shared local reviewer services
  packet    Inspect portable review packets without a terminal UI
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
  -V, --version                 Print version
```

## `remeow adapter`

```text
Preview or execute a user-scripted delivery

Usage: remeow adapter [OPTIONS] <COMMAND>

Commands:
  preview   Evaluate the routing script and print the exact plan and approval token
  list      List configured agents, models and host capabilities
  discover  Preview or explicitly approve a provider-discovery operation
  launch    Preview or explicitly approve launching one agent in this worktree
  wake      Request pickup of an existing delivery through the bound adapter's wake profile
  execute   Recompute and execute an explicitly approved plan
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter preview`

```text
Evaluate the routing script and print the exact plan and approval token

Usage: remeow adapter preview [OPTIONS] --packet <PACKET> --targets <TARGETS> <ADAPTER>

Arguments:
  <ADAPTER>  Registered adapter ID

Options:
      --packet <PACKET>         Review packet JSON file, or - for stdin
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --targets <TARGETS>       JSON array of concrete caller-supplied recipients
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter list`

```text
List configured agents, models and host capabilities

Usage: remeow adapter list [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter discover`

```text
Preview or explicitly approve a provider-discovery operation

Usage: remeow adapter discover [OPTIONS] [ADAPTER]

Arguments:
  [ADAPTER]  Registered adapter ID. The project default is used when omitted

Options:
      --agent <AGENT>           Configured agent ID
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --model <MODEL>           Configured model ID
      --approve <APPROVE>       Approval token for exactly the previewed lifecycle operation
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter launch`

```text
Preview or explicitly approve launching one agent in this worktree

Usage: remeow adapter launch [OPTIONS] [ADAPTER]

Arguments:
  [ADAPTER]  Registered adapter ID. The project default is used when omitted

Options:
      --agent <AGENT>           Configured agent ID
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --model <MODEL>           Configured model ID
      --approve <APPROVE>       Approval token for exactly the previewed lifecycle operation
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter wake`

```text
Request pickup of an existing delivery through the bound adapter's wake profile

Usage: remeow adapter wake [OPTIONS] --binding <BINDING> --observed <OBSERVED> <DELIVERY>

Arguments:
  <DELIVERY>

Options:
      --binding <BINDING>
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --observed <OBSERVED>
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow adapter execute`

```text
Recompute and execute an explicitly approved plan

Usage: remeow adapter execute [OPTIONS] --packet <PACKET> --targets <TARGETS> --approve <APPROVE> <ADAPTER>

Arguments:
  <ADAPTER>  Registered adapter ID

Options:
      --packet <PACKET>         Review packet JSON file, or - for stdin
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --targets <TARGETS>       JSON array of concrete caller-supplied recipients
      --approve <APPROVE>       Approval token from the preview of this invocation
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agent`

```text
Inspect or connect a concrete agent instance

Usage: remeow agent [OPTIONS] <COMMAND>

Commands:
  connect     Connect a concrete running agent from a target document (or - for stdin)
  status      Print the saved agent identity and availability
  verify      Compare a fresh provider observation with the active binding
  activity    Record a fresh activity observation for the explicitly bound instance
  disconnect  Disconnect a binding after verifying its ID is still active
  help        Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Select a review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agent connect`

```text
Connect a concrete running agent from a target document (or - for stdin)

Usage: remeow agent connect [OPTIONS] <TARGET>

Arguments:
  <TARGET>

Options:
      --session <SESSION>       Select a review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agent status`

```text
Print the saved agent identity and availability

Usage: remeow agent status [OPTIONS]

Options:
      --session <SESSION>       Select a review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agent verify`

```text
Compare a fresh provider observation with the active binding

Usage: remeow agent verify [OPTIONS] --observed <OBSERVED> <BINDING>

Arguments:
  <BINDING>

Options:
      --observed <OBSERVED>
      --session <SESSION>       Select a review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agent activity`

```text
Record a fresh activity observation for the explicitly bound instance

Usage: remeow agent activity [OPTIONS] --observed <OBSERVED> --state <STATE> --sequence <SEQUENCE> --observed-at <OBSERVED_AT> <BINDING>

Arguments:
  <BINDING>

Options:
      --observed <OBSERVED>
      --session <SESSION>          Select a review session in this worktree [default: default]
      --view <VIEW>                Name an independent persistent reviewer view
      --config <CONFIG>            Path to a user config.star file
      --state <STATE>
      --worktree <WORKTREE>        Select an existing worktree of the current repository
      --directory <DIRECTORY>      Open PATH explicitly as a filesystem review workspace
      --json                       Print machine-readable results
      --sequence <SEQUENCE>
      --observed-at <OBSERVED_AT>  Unix seconds at which the provider observed the state
      --workspace <WORKSPACE>      Select a Git worktree explicitly for this invocation
      --ttl <TTL>                  [default: 10]
      --vcs <BACKEND>              Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --detail <DETAIL>            Provider-observed tool activity or a reason for needing attention
      --trust-workspace-config     Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>            Override the configured Leader key
      --keys <SET>                 Choose the key set: classic or vim
      --no-mouse                   Keep terminal mouse capture disabled
  -h, --help                       Print help
```

## `remeow agent disconnect`

```text
Disconnect a binding after verifying its ID is still active

Usage: remeow agent disconnect [OPTIONS] <BINDING>

Arguments:
  <BINDING>

Options:
      --session <SESSION>       Select a review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agents`

```text
Install or diagnose integration pieces for supported agents

Usage: remeow agents [OPTIONS] <COMMAND>

Commands:
  list       List current setup and ownership records for supported presets
  install    Install or reconcile the ReMeow pieces of an installed agent
  doctor     Inspect provider tooling, setup ownership and the current binding
  uninstall  Remove unchanged material owned by ReMeow
  help       Print this message or the help of the given subcommand(s)

Options:
      --json                    Emit one versioned JSON result
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agents list`

```text
List current setup and ownership records for supported presets

Usage: remeow agents list [OPTIONS]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [default: user] [possible values: user, project]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agents install`

```text
Install or reconcile the ReMeow pieces of an installed agent

Usage: remeow agents install [OPTIONS] --scope <SCOPE> <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [possible values: user, project]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --dry-run
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --server <SERVER>         OpenCode loopback endpoint used by its pickup command [default: http://127.0.0.1:4096]
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agents doctor`

```text
Inspect provider tooling, setup ownership and the current binding

Usage: remeow agents doctor [OPTIONS] <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [default: user] [possible values: user, project]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow agents uninstall`

```text
Remove unchanged material owned by ReMeow

Usage: remeow agents uninstall [OPTIONS] --scope <SCOPE> <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [possible values: user, project]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --dry-run
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments`

```text
Read and post review thread messages for a bound agent

Usage: remeow comments [OPTIONS] <COMMAND>

Commands:
  list          List visible activity across General and published code threads
  show          Read one visible thread using its own cursor scope
  post          Post a JSON document or a short reply from stdin
  delivery      Read one chat delivery by its exact ID without advancing a cursor
  ack           Acknowledge one queued conversation message
  import-reply  Import a bounded provider completion when a turn has no structured reply
  checkpoint    Persist a consumed cursor for an independent agent reader
  source        Return the current source version for an inline code comment
  help          Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments list`

```text
List visible activity across General and published code threads

Usage: remeow comments list [OPTIONS]

Options:
      --after <AFTER>           Return only events after this cursor
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --consumer <CONSUMER>     Resume this reader's saved checkpoint if no explicit cursor is provided
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --latest                  Return the current cursor without replaying the earlier events
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --limit <LIMIT>           [default: 32]
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments show`

```text
Read one visible thread using its own cursor scope

Usage: remeow comments show [OPTIONS] --thread <THREAD>

Options:
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --thread <THREAD>
      --view <VIEW>             Name an independent persistent reviewer view
      --after <AFTER>           Return only events after this cursor
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --consumer <CONSUMER>     Resume this reader's saved checkpoint if no explicit cursor is provided
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --latest                  Return the current cursor without replaying the earlier events
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --limit <LIMIT>           [default: 32]
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments post`

```text
Post a JSON document or a short reply from stdin

Usage: remeow comments post [OPTIONS]

Options:
      --input <INPUT>
          Read a JSON request from a file or '-' for stdin
      --session <SESSION>
          Address a review session in the current Git worktree [default: default]
      --view <VIEW>
          Name an independent persistent reviewer view
      --binding <BINDING>
          Verify the specific agent binding used by this invocation
      --config <CONFIG>
          Path to a user config.star file
      --stdin
          Read a plain-text message body from stdin
      --directory <DIRECTORY>
          Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>
          Read the provider's explicit target observation from a file
      --thread <THREAD>

      --id <ID>
          A caller-generated ID that remains stable when this request is retried
      --json
          Print the versioned JSON response
      --workspace <WORKSPACE>
          Select a Git worktree explicitly for this invocation
      --reply-to <REPLY_TO>

      --vcs <BACKEND>
          Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --delivery-id <DELIVERY_ID>
          Reference a delivered chat message or review packet
      --trust-workspace-config
          Load .remeow/config.star from this invocation's worktree
      --attach <ATTACHMENTS>
          Save a small local image or report. Repeat for multiple paths
      --leader <LEADER>
          Override the configured Leader key
      --artifact <ARTIFACTS>
          Reference a local output or an HTTPS or loopback HTTP address
      --keys <SET>
          Choose the key set: classic or vim
      --artifact-checkpoint <ARTIFACT_CHECKPOINT>
          Bind attached evidence to a specific retained checkpoint
      --no-mouse
          Keep terminal mouse capture disabled
  -h, --help
          Print help
```

## `remeow comments delivery`

```text
Read one chat delivery by its exact ID without advancing a cursor

Usage: remeow comments delivery [OPTIONS] <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments ack`

```text
Acknowledge one queued conversation message

Usage: remeow comments ack [OPTIONS] <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments import-reply`

```text
Import a bounded provider completion when a turn has no structured reply

Usage: remeow comments import-reply [OPTIONS] --delivery-id <DELIVERY_ID> --event-id <EVENT_ID>

Options:
      --delivery-id <DELIVERY_ID>
      --session <SESSION>          Address a review session in the current Git worktree [default: default]
      --view <VIEW>                Name an independent persistent reviewer view
      --binding <BINDING>          Verify the specific agent binding used by this invocation
      --config <CONFIG>            Path to a user config.star file
      --event-id <EVENT_ID>
      --directory <DIRECTORY>      Open PATH explicitly as a filesystem review workspace
      --input <INPUT>              [default: -]
      --observed <OBSERVED>        Read the provider's explicit target observation from a file
      --json                       Print the versioned JSON response
      --workspace <WORKSPACE>      Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>              Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config     Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>            Override the configured Leader key
      --keys <SET>                 Choose the key set: classic or vim
      --no-mouse                   Keep terminal mouse capture disabled
  -h, --help                       Print help
```

## `remeow comments checkpoint`

```text
Persist a consumed cursor for an independent agent reader

Usage: remeow comments checkpoint [OPTIONS] --consumer <CONSUMER> --cursor <CURSOR>

Options:
      --consumer <CONSUMER>
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --cursor <CURSOR>
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --thread <THREAD>
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow comments source`

```text
Return the current source version for an inline code comment

Usage: remeow comments source [OPTIONS] <PATH>

Arguments:
  <PATH>

Options:
      --session <SESSION>       Address a review session in the current Git worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --binding <BINDING>       Verify the specific agent binding used by this invocation
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --observed <OBSERVED>     Read the provider's explicit target observation from a file
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff`

```text
Preview, publish or consume a durable review handoff

Usage: remeow handoff [OPTIONS] <COMMAND>

Commands:
  preview  Preview context and the exact recipient before publication
  send     Capture the working tree and publish an approved handoff
  status   Inspect local queue publication and receiver acknowledgement
  list     List this agent binding's queued work
  claim    Claim one delivery and read its immutable packet
  ack      Acknowledge one previously claimed delivery
  help     Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff preview`

```text
Preview context and the exact recipient before publication

Usage: remeow handoff preview [OPTIONS]

Options:
      --goal <GOAL>
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --task
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --no-pins
      --no-directives
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --no-references
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff send`

```text
Capture the working tree and publish an approved handoff

Usage: remeow handoff send [OPTIONS] --approve <APPROVE>

Options:
      --goal <GOAL>
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --task
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --no-pins
      --no-directives
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --no-references
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --approve <APPROVE>       Use the token printed by handoff preview
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff status`

```text
Inspect local queue publication and receiver acknowledgement

Usage: remeow handoff status [OPTIONS]

Options:
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff list`

```text
List this agent binding's queued work

Usage: remeow handoff list [OPTIONS] --binding <BINDING> --observed <OBSERVED>

Options:
      --binding <BINDING>
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --observed <OBSERVED>
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff claim`

```text
Claim one delivery and read its immutable packet

Usage: remeow handoff claim [OPTIONS] --binding <BINDING> --observed <OBSERVED> --consumer <CONSUMER> <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --binding <BINDING>
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --observed <OBSERVED>
      --consumer <CONSUMER>     Stable reader identity for restarting this claim
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow handoff ack`

```text
Acknowledge one previously claimed delivery

Usage: remeow handoff ack [OPTIONS] --binding <BINDING> --observed <OBSERVED> --consumer <CONSUMER> <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --binding <BINDING>
      --session <SESSION>       [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json
      --observed <OBSERVED>
      --consumer <CONSUMER>
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state`

```text
Capture and inspect durable worktree review state

Usage: remeow state [OPTIONS] <COMMAND>

Commands:
  status          Report session state, retained snapshots and storage use
  review          Read comparison progress, pending directives and unread threads without the TUI
  capture         Capture the current working tree without starting a handoff
  diff            Compare a retained snapshot with the current working tree
  scope           Show the scope and coverage stored with a checkpoint
  editor-windows  List file observations from configured foreground editor windows
  pin             Protect a retained snapshot from automatic pruning
  unpin           Remove explicit retention protection
  references      Inspect or edit references for the selected review session
  prune           Prune eligible history to the specified limits
  help            Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state status`

```text
Report session state, retained snapshots and storage use

Usage: remeow state status [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state review`

```text
Read comparison progress, pending directives and unread threads without the TUI

Usage: remeow state review [OPTIONS]

Options:
      --base <BASE>
      --session <SESSION>        Select a named review session in this worktree [default: default]
      --view <VIEW>              Name an independent persistent reviewer view
      --checkpoint <CHECKPOINT>
      --config <CONFIG>          Path to a user config.star file
      --json                     Print a versioned JSON result
      --directory <DIRECTORY>    Open PATH explicitly as a filesystem review workspace
      --thread <THREAD>          Show exact saved anchor and messages for a selected thread
      --workspace <WORKSPACE>    Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>            Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config   Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>          Override the configured Leader key
      --keys <SET>               Choose the key set: classic or vim
      --no-mouse                 Keep terminal mouse capture disabled
  -h, --help                     Print help
```

## `remeow state capture`

```text
Capture the current working tree without starting a handoff

Usage: remeow state capture [OPTIONS]

Options:
      --base <BASE>             Select the initial immutable baseline (default HEAD)
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --name <NAME>             Display name for the durable checkpoint
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state diff`

```text
Compare a retained snapshot with the current working tree

Usage: remeow state diff [OPTIONS] [ID]

Arguments:
  [ID]  Snapshot ID. Defaults to the latest successful handoff

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state scope`

```text
Show the scope and coverage stored with a checkpoint

Usage: remeow state scope [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state editor-windows`

```text
List file observations from configured foreground editor windows

Usage: remeow state editor-windows [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state pin`

```text
Protect a retained snapshot from automatic pruning

Usage: remeow state pin [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state unpin`

```text
Remove explicit retention protection

Usage: remeow state unpin [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state references`

```text
Inspect or edit references for the selected review session

Usage: remeow state references [OPTIONS] <COMMAND>

Commands:
  list    List saved requirements, specifications, tasks, checks and artifacts
  put     Add or replace one typed reference from a JSON file (or - for stdin)
  remove  Remove one reference by kind and ID
  help    Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state references list`

```text
List saved requirements, specifications, tasks, checks and artifacts

Usage: remeow state references list [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state references put`

```text
Add or replace one typed reference from a JSON file (or - for stdin)

Usage: remeow state references put [OPTIONS] <FILE>

Arguments:
  <FILE>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state references remove`

```text
Remove one reference by kind and ID

Usage: remeow state references remove [OPTIONS] <KIND> <ID>

Arguments:
  <KIND>
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow state prune`

```text
Prune eligible history to the specified limits

Usage: remeow state prune [OPTIONS]

Options:
      --session <SESSION>        Select a named review session in this worktree [default: default]
      --snapshots <SNAPSHOTS>
      --view <VIEW>              Name an independent persistent reviewer view
      --blob-bytes <BLOB_BYTES>
      --config <CONFIG>          Path to a user config.star file
      --json                     Print a versioned JSON result
      --directory <DIRECTORY>    Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>    Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>            Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config   Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>          Override the configured Leader key
      --keys <SET>               Choose the key set: classic or vim
      --no-mouse                 Keep terminal mouse capture disabled
  -h, --help                     Print help
```

## `remeow config`

```text
Validate or inspect the effective Starlark configuration

Usage: remeow config [OPTIONS] <COMMAND>

Commands:
  check
  show
  project-path  Print the path to the user-owned configuration for the current project
  trust         Review and remember trust for the current .remeow contents
  untrust       Forget remembered trust for this project and its linked worktrees
  help          Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow config check`

```text
Usage: remeow config check [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow config show`

```text
Usage: remeow config show [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow config project-path`

```text
Print the path to the user-owned configuration for the current project

Usage: remeow config project-path [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow config trust`

```text
Review and remember trust for the current .remeow contents

Usage: remeow config trust [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow config untrust`

```text
Forget remembered trust for this project and its linked worktrees

Usage: remeow config untrust [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow vcs`

```text
Inspect or approve a configured repository backend

Usage: remeow vcs [OPTIONS] <COMMAND>

Commands:
  doctor  Validate the provider and inspect its workspace-scoped read profiles
  help    Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow vcs doctor`

```text
Validate the provider and inspect its workspace-scoped read profiles

Usage: remeow vcs doctor [OPTIONS] <BACKEND>

Arguments:
  <BACKEND>

Options:
      --approve <APPROVE>       Apply the approval token printed by a previous inspection
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow daemon`

```text
Manage shared local reviewer services

Usage: remeow daemon [OPTIONS] <COMMAND>

Commands:
  start   Start the shared daemon
  status  Show the daemon and current subscriptions
  stop    Stop the shared daemon
  help    Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow daemon start`

```text
Start the shared daemon

Usage: remeow daemon start [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow daemon status`

```text
Show the daemon and current subscriptions

Usage: remeow daemon status [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow daemon stop`

```text
Stop the shared daemon

Usage: remeow daemon stop [OPTIONS]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow packet`

```text
Inspect portable review packets without a terminal UI

Usage: remeow packet [OPTIONS] <COMMAND>

Commands:
  schema    Print the supported JSON Schema to stdout
  check     Validate a JSON packet read from a file or stdin
  markdown  Render a JSON packet read from a file or stdin as Markdown
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow packet schema`

```text
Print the supported JSON Schema to stdout

Usage: remeow packet schema [OPTIONS]

Options:
      --version <VERSION>       Select the version written by the packet producer [default: 1]
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow packet check`

```text
Validate a JSON packet read from a file or stdin

Usage: remeow packet check [OPTIONS] [FILE]

Arguments:
  [FILE]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```

## `remeow packet markdown`

```text
Render a JSON packet read from a file or stdin as Markdown

Usage: remeow packet markdown [OPTIONS] [FILE]

Arguments:
  [FILE]

Options:
      --view <VIEW>             Name an independent persistent reviewer view
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH explicitly as a filesystem review workspace
      --workspace <WORKSPACE>   Select a Git worktree explicitly for this invocation
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: classic or vim
      --no-mouse                Keep terminal mouse capture disabled
  -h, --help                    Print help
```
