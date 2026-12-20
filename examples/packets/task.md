# Remeow review packet — Task

```
Packet: packet-task-001
Session: session-demo
Backend: git
Workspace: worktree-demo
Baseline: 0123456789abcdef0123456789abcdef01234567
Snapshot: iteration-001
```

## General instruction

```
Добавь поддержку архивных записей в поиск. Garder les résultats existants.
```

## Pinned context

```
ID: pin-query
Path: src/query.rs
Side: current
Lines: 10–12
Symbol: build_query
Source generation: scan-41
```

Source excerpt:

```
fn build_query() -> Query {
    Query::active_only()
}
```

```
ID: pin-localized-test
Path: tests/résultats\t検索.rs
Side: current
Source generation: scan-41
Untracked: true
Comparison incomplete: false
```

## Omitted context

```
Pins: pin-cache — ignored (cache)
Pins: pin-fixture — oversize (archive.jsonl)
```
