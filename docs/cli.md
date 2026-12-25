# CLI reference

Generated from ReMeow 0.1.0-alpha. Use `--help` for the installed version.

Each section includes the exact public arguments and flags.

## `remeow`

```text
A local terminal workbench for reviewing changes made with coding agents

Usage: remeow [OPTIONS] [COMMAND]

Commands:
  adapter   Start agents and deliver reviews with your own scripts
  agent     Show or connect the agent of a worktree
  agents    Set up supported agents
  comments  Read and post messages in review threads, for agents
  handoff   Send a review, or take one as an agent
  state     Show the saved review and its checkpoints
  config    Check or show the settings
  vcs       Inspect or approve a configured repository backend
  daemon    Manage the shared background service
  packet    Check or show review files
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
  -V, --version                 Print version
```

## `remeow adapter`

```text
Start agents and deliver reviews with your own scripts

Usage: remeow adapter [OPTIONS] <COMMAND>

Commands:
  preview   Evaluate the routing script and print the exact plan and approval token
  list      List configured agents, models and host capabilities
  discover  Preview or explicitly approve a provider-discovery operation
  launch    Preview or explicitly approve launching one agent in this worktree
  wake      Tell the connected agent about a review that waits for it
  execute   Recompute and execute an explicitly approved plan
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --targets <TARGETS>       JSON array of concrete caller-supplied recipients
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow adapter list`

```text
List configured agents, models and host capabilities

Usage: remeow adapter list [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --model <MODEL>           Configured model ID
      --approve <APPROVE>       Approval token for exactly the previewed lifecycle operation
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --model <MODEL>           Configured model ID
      --approve <APPROVE>       Approval token for exactly the previewed lifecycle operation
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow adapter wake`

```text
Tell the connected agent about a review that waits for it

Usage: remeow adapter wake [OPTIONS] --binding <BINDING> --observed <OBSERVED> <DELIVERY>

Arguments:
  <DELIVERY>

Options:
      --binding <BINDING>
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --observed <OBSERVED>
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --targets <TARGETS>       JSON array of concrete caller-supplied recipients
      --approve <APPROVE>       Approval token from the preview of this invocation
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agent`

```text
Show or connect the agent of a worktree

Usage: remeow agent [OPTIONS] <COMMAND>

Commands:
  connect     Connect a running agent from a target file (or - for stdin)
  status      Show the connected agent and what it does
  verify      Check that a running agent is the connected one
  activity    Report what the connected agent does now
  disconnect  Disconnect the agent if this ID is still the active one
  help        Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agent connect`

```text
Connect a running agent from a target file (or - for stdin)

Usage: remeow agent connect [OPTIONS] <TARGET>

Arguments:
  <TARGET>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agent status`

```text
Show the connected agent and what it does

Usage: remeow agent status [OPTIONS]

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agent verify`

```text
Check that a running agent is the connected one

Usage: remeow agent verify [OPTIONS] --observed <OBSERVED> <BINDING>

Arguments:
  <BINDING>

Options:
      --observed <OBSERVED>
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agent activity`

```text
Report what the connected agent does now

Usage: remeow agent activity [OPTIONS] --observed <OBSERVED> --state <STATE> --sequence <SEQUENCE> --observed-at <OBSERVED_AT> <BINDING>

Arguments:
  <BINDING>

Options:
      --observed <OBSERVED>
      --session <SESSION>          Name of the review in this worktree [default: default]
      --view <VIEW>                Name of the view. Each one keeps its own place
      --config <CONFIG>            Path to a user config.star file
      --state <STATE>
      --worktree <WORKTREE>        Select an existing worktree of the current repository
      --directory <DIRECTORY>      Open PATH as a folder without Git
      --json                       Print machine-readable results
      --sequence <SEQUENCE>
      --observed-at <OBSERVED_AT>  Unix seconds when the agent was in this state
      --workspace <WORKSPACE>      Open this worktree
      --ttl <TTL>                  [default: 10]
      --vcs <BACKEND>              Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --detail <DETAIL>            What the agent does, or why it needs you
      --trust-workspace-config     Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>            Override the configured Leader key
      --keys <SET>                 Choose the key set: vim or classic
      --no-mouse                   Do not use the mouse
  -h, --help                       Print help
```

## `remeow agent disconnect`

```text
Disconnect the agent if this ID is still the active one

Usage: remeow agent disconnect [OPTIONS] <BINDING>

Arguments:
  <BINDING>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --worktree <WORKTREE>     Select an existing worktree of the current repository
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --json                    Print machine-readable results
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agents`

```text
Set up supported agents

Usage: remeow agents [OPTIONS] <COMMAND>

Commands:
  list       List the supported agents and their setup
  install    Set up ReMeow for an installed agent
  doctor     Check the setup of an agent and its connection
  uninstall  Remove what ReMeow set up, if it was not changed
  help       Print this message or the help of the given subcommand(s)

Options:
      --json                    Emit one versioned JSON result
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agents list`

```text
List the supported agents and their setup

Usage: remeow agents list [OPTIONS]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [default: user] [possible values: user, project]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agents install`

```text
Set up ReMeow for an installed agent

Usage: remeow agents install [OPTIONS] --scope <SCOPE> <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [possible values: user, project]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --dry-run
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --server <SERVER>         Local address of the OpenCode server [default: http://127.0.0.1:4096]
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agents doctor`

```text
Check the setup of an agent and its connection

Usage: remeow agents doctor [OPTIONS] <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [default: user] [possible values: user, project]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow agents uninstall`

```text
Remove what ReMeow set up, if it was not changed

Usage: remeow agents uninstall [OPTIONS] --scope <SCOPE> <PRESET>

Arguments:
  <PRESET>  [possible values: codex, opencode]

Options:
      --json                    Emit one versioned JSON result
      --scope <SCOPE>           [possible values: user, project]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --dry-run
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments`

```text
Read and post messages in review threads, for agents

Usage: remeow comments [OPTIONS] <COMMAND>

Commands:
  list          List new messages in the main thread and in the sent threads
  show          Read one thread, with its own cursor
  post          Post a JSON document or a short reply from stdin
  delivery      Read one delivered message by its ID. The cursor stays
  ack           Confirm that one message was received
  import-reply  Import the last answer of an agent that posted no reply
  checkpoint    Save how far a reader has read
  source        Return the current source version for an inline code comment
  help          Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments list`

```text
List new messages in the main thread and in the sent threads

Usage: remeow comments list [OPTIONS]

Options:
      --after <AFTER>           Return only events after this cursor
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --consumer <CONSUMER>     Go on where this reader stopped
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --latest                  Return the current cursor without replaying the earlier events
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --limit <LIMIT>           [default: 32]
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments show`

```text
Read one thread, with its own cursor

Usage: remeow comments show [OPTIONS] --thread <THREAD>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --thread <THREAD>
      --view <VIEW>             Name of the view. Each one keeps its own place
      --after <AFTER>           Return only events after this cursor
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --consumer <CONSUMER>     Go on where this reader stopped
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --latest                  Return the current cursor without replaying the earlier events
      --workspace <WORKSPACE>   Open this worktree
      --limit <LIMIT>           [default: 32]
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
          Name of the review in this worktree [default: default]
      --view <VIEW>
          Name of the view. Each one keeps its own place
      --binding <BINDING>
          ID of the agent connection. It has to be the active one
      --config <CONFIG>
          Path to a user config.star file
      --stdin
          Read a plain-text message body from stdin
      --directory <DIRECTORY>
          Open PATH as a folder without Git
      --observed <OBSERVED>
          File that describes the running agent
      --thread <THREAD>

      --id <ID>
          A caller-generated ID that remains stable when this request is retried
      --json
          Print the versioned JSON response
      --workspace <WORKSPACE>
          Open this worktree
      --reply-to <REPLY_TO>

      --vcs <BACKEND>
          Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --delivery-id <DELIVERY_ID>
          The delivered message or review that this answers
      --trust-workspace-config
          Load .remeow/config.star from this invocation's worktree
      --attach <ATTACHMENTS>
          Save a small local image or report. Repeat for multiple paths
      --leader <LEADER>
          Override the configured Leader key
      --artifact <ARTIFACTS>
          Reference a local output or an HTTPS or loopback HTTP address
      --keys <SET>
          Choose the key set: vim or classic
      --artifact-checkpoint <ARTIFACT_CHECKPOINT>
          The checkpoint that the attached files belong to
      --no-mouse
          Do not use the mouse
  -h, --help
          Print help
```

## `remeow comments delivery`

```text
Read one delivered message by its ID. The cursor stays

Usage: remeow comments delivery [OPTIONS] <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments ack`

```text
Confirm that one message was received

Usage: remeow comments ack [OPTIONS] <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments import-reply`

```text
Import the last answer of an agent that posted no reply

Usage: remeow comments import-reply [OPTIONS] --delivery-id <DELIVERY_ID> --event-id <EVENT_ID>

Options:
      --delivery-id <DELIVERY_ID>
      --session <SESSION>          Name of the review in this worktree [default: default]
      --view <VIEW>                Name of the view. Each one keeps its own place
      --binding <BINDING>          ID of the agent connection. It has to be the active one
      --config <CONFIG>            Path to a user config.star file
      --event-id <EVENT_ID>
      --directory <DIRECTORY>      Open PATH as a folder without Git
      --input <INPUT>              [default: -]
      --observed <OBSERVED>        File that describes the running agent
      --json                       Print the versioned JSON response
      --workspace <WORKSPACE>      Open this worktree
      --vcs <BACKEND>              Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config     Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>            Override the configured Leader key
      --keys <SET>                 Choose the key set: vim or classic
      --no-mouse                   Do not use the mouse
  -h, --help                       Print help
```

## `remeow comments checkpoint`

```text
Save how far a reader has read

Usage: remeow comments checkpoint [OPTIONS] --consumer <CONSUMER> --cursor <CURSOR>

Options:
      --consumer <CONSUMER>
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --cursor <CURSOR>
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --thread <THREAD>
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow comments source`

```text
Return the current source version for an inline code comment

Usage: remeow comments source [OPTIONS] <PATH>

Arguments:
  <PATH>

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --observed <OBSERVED>     File that describes the running agent
      --json                    Print the versioned JSON response
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff`

```text
Send a review, or take one as an agent

Usage: remeow handoff [OPTIONS] <COMMAND>

Commands:
  preview  Show the review and who gets it, without sending
  send     Send the review that was shown by preview
  status   Show the sent reviews and whether they were received
  list     List the reviews that wait for this agent
  claim    Take one review and read it
  ack      Confirm that a taken review was received
  help     Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff preview`

```text
Show the review and who gets it, without sending

Usage: remeow handoff preview [OPTIONS]

Options:
      --goal <GOAL>             The message for the agent
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --task                    Send a new task instead of a review
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --no-pins                 Leave out the pinned sections
      --no-directives           Leave out the comments
      --workspace <WORKSPACE>   Open this worktree
      --no-references           Leave out the links
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff send`

```text
Send the review that was shown by preview

Usage: remeow handoff send [OPTIONS] --approve <APPROVE>

Options:
      --goal <GOAL>             The message for the agent
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --task                    Send a new task instead of a review
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --no-pins                 Leave out the pinned sections
      --no-directives           Leave out the comments
      --workspace <WORKSPACE>   Open this worktree
      --no-references           Leave out the links
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --approve <APPROVE>       The token printed by handoff preview
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff status`

```text
Show the sent reviews and whether they were received

Usage: remeow handoff status [OPTIONS]

Options:
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff list`

```text
List the reviews that wait for this agent

Usage: remeow handoff list [OPTIONS] --binding <BINDING> --observed <OBSERVED>

Options:
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --observed <OBSERVED>     File that describes the running agent
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff claim`

```text
Take one review and read it

Usage: remeow handoff claim [OPTIONS] --binding <BINDING> --observed <OBSERVED> --consumer <CONSUMER> <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --observed <OBSERVED>     File that describes the running agent
      --consumer <CONSUMER>     Name of the reader, to go on after a restart
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow handoff ack`

```text
Confirm that a taken review was received

Usage: remeow handoff ack [OPTIONS] --binding <BINDING> --observed <OBSERVED> --consumer <CONSUMER> <DELIVERY_ID>

Arguments:
  <DELIVERY_ID>

Options:
      --binding <BINDING>       ID of the agent connection. It has to be the active one
      --session <SESSION>       Name of the review in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print the versioned JSON result
      --observed <OBSERVED>     File that describes the running agent
      --consumer <CONSUMER>
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state`

```text
Show the saved review and its checkpoints

Usage: remeow state [OPTIONS] <COMMAND>

Commands:
  status          Show the saved review, its checkpoints and the storage they use
  review          Read the review progress, comments and unread threads without the interface
  capture         Save a checkpoint of the files without sending a review
  diff            Compare a checkpoint with the files on disk
  scope           Show which files a checkpoint includes
  editor-windows  List file changes seen while an editor was open
  pin             Keep a checkpoint when old ones are removed
  unpin           Let a checkpoint be removed again
  references      Show or change the links of this review
  prune           Remove old checkpoints down to these limits
  help            Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state status`

```text
Show the saved review, its checkpoints and the storage they use

Usage: remeow state status [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state review`

```text
Read the review progress, comments and unread threads without the interface

Usage: remeow state review [OPTIONS]

Options:
      --base <BASE>
      --session <SESSION>        Select a named review session in this worktree [default: default]
      --view <VIEW>              Name of the view. Each one keeps its own place
      --checkpoint <CHECKPOINT>
      --config <CONFIG>          Path to a user config.star file
      --json                     Print a versioned JSON result
      --directory <DIRECTORY>    Open PATH as a folder without Git
      --thread <THREAD>          Show the saved lines and the messages of one thread
      --workspace <WORKSPACE>    Open this worktree
      --vcs <BACKEND>            Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config   Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>          Override the configured Leader key
      --keys <SET>               Choose the key set: vim or classic
      --no-mouse                 Do not use the mouse
  -h, --help                     Print help
```

## `remeow state capture`

```text
Save a checkpoint of the files without sending a review

Usage: remeow state capture [OPTIONS]

Options:
      --base <BASE>             Compare with this revision (default HEAD)
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --name <NAME>             Name of the checkpoint
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state diff`

```text
Compare a checkpoint with the files on disk

Usage: remeow state diff [OPTIONS] [ID]

Arguments:
  [ID]  Checkpoint ID. Without it, the last sent review

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state scope`

```text
Show which files a checkpoint includes

Usage: remeow state scope [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state editor-windows`

```text
List file changes seen while an editor was open

Usage: remeow state editor-windows [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state pin`

```text
Keep a checkpoint when old ones are removed

Usage: remeow state pin [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state unpin`

```text
Let a checkpoint be removed again

Usage: remeow state unpin [OPTIONS] <ID>

Arguments:
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state references`

```text
Show or change the links of this review

Usage: remeow state references [OPTIONS] <COMMAND>

Commands:
  list    List the saved links
  put     Add or replace one link from a JSON file (or - for stdin)
  remove  Remove one link by kind and ID
  help    Print this message or the help of the given subcommand(s)

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state references list`

```text
List the saved links

Usage: remeow state references list [OPTIONS]

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state references put`

```text
Add or replace one link from a JSON file (or - for stdin)

Usage: remeow state references put [OPTIONS] <FILE>

Arguments:
  <FILE>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state references remove`

```text
Remove one link by kind and ID

Usage: remeow state references remove [OPTIONS] <KIND> <ID>

Arguments:
  <KIND>
  <ID>

Options:
      --session <SESSION>       Select a named review session in this worktree [default: default]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --json                    Print a versioned JSON result
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow state prune`

```text
Remove old checkpoints down to these limits

Usage: remeow state prune [OPTIONS]

Options:
      --session <SESSION>        Select a named review session in this worktree [default: default]
      --snapshots <SNAPSHOTS>
      --view <VIEW>              Name of the view. Each one keeps its own place
      --blob-bytes <BLOB_BYTES>
      --config <CONFIG>          Path to a user config.star file
      --json                     Print a versioned JSON result
      --directory <DIRECTORY>    Open PATH as a folder without Git
      --workspace <WORKSPACE>    Open this worktree
      --vcs <BACKEND>            Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config   Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>          Override the configured Leader key
      --keys <SET>               Choose the key set: vim or classic
      --no-mouse                 Do not use the mouse
  -h, --help                     Print help
```

## `remeow config`

```text
Check or show the settings

Usage: remeow config [OPTIONS] <COMMAND>

Commands:
  check
  show
  project-path  Print the path to the user-owned configuration for the current project
  trust         Review and remember trust for the current .remeow contents
  untrust       Forget remembered trust for this project and its linked worktrees
  help          Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow config check`

```text
Usage: remeow config check [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow config show`

```text
Usage: remeow config show [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow config project-path`

```text
Print the path to the user-owned configuration for the current project

Usage: remeow config project-path [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow config trust`

```text
Review and remember trust for the current .remeow contents

Usage: remeow config trust [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow config untrust`

```text
Forget remembered trust for this project and its linked worktrees

Usage: remeow config untrust [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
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
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow daemon`

```text
Manage the shared background service

Usage: remeow daemon [OPTIONS] <COMMAND>

Commands:
  start   Start the shared daemon
  status  Show the daemon and current subscriptions
  stop    Stop the shared daemon
  help    Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow daemon start`

```text
Start the shared daemon

Usage: remeow daemon start [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow daemon status`

```text
Show the daemon and current subscriptions

Usage: remeow daemon status [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow daemon stop`

```text
Stop the shared daemon

Usage: remeow daemon stop [OPTIONS]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow packet`

```text
Check or show review files

Usage: remeow packet [OPTIONS] <COMMAND>

Commands:
  schema    Print the supported JSON Schema to stdout
  check     Validate a JSON packet read from a file or stdin
  markdown  Render a JSON packet read from a file or stdin as Markdown
  help      Print this message or the help of the given subcommand(s)

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow packet schema`

```text
Print the supported JSON Schema to stdout

Usage: remeow packet schema [OPTIONS]

Options:
      --version <VERSION>       Select the version written by the packet producer [default: 1]
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow packet check`

```text
Validate a JSON packet read from a file or stdin

Usage: remeow packet check [OPTIONS] [FILE]

Arguments:
  [FILE]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```

## `remeow packet markdown`

```text
Render a JSON packet read from a file or stdin as Markdown

Usage: remeow packet markdown [OPTIONS] [FILE]

Arguments:
  [FILE]

Options:
      --view <VIEW>             Name of the view. Each one keeps its own place
      --config <CONFIG>         Path to a user config.star file
      --directory <DIRECTORY>   Open PATH as a folder without Git
      --workspace <WORKSPACE>   Open this worktree
      --vcs <BACKEND>           Select a repository backend. Auto prefers Jujutsu in a colocated worktree [env: REMEOW_VCS=] [default: auto]
      --trust-workspace-config  Load .remeow/config.star from this invocation's worktree
      --leader <LEADER>         Override the configured Leader key
      --keys <SET>              Choose the key set: vim or classic
      --no-mouse                Do not use the mouse
  -h, --help                    Print help
```
