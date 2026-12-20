# Remeow review packet — Revision

```
Packet: packet-revision-002
Session: session-review
Backend: example-vcs
Workspace: workspace-demo
Baseline: immutable:change/27
Previous snapshot: iteration-012
Snapshot: iteration-013
```

## General instruction

```
Restore strict validation and keep the approved query behavior.
```

## Review directives

### Fix

```
ID: restore-assertion
Path: tests/query.rs
Side: baseline
Lines: 19–19
Symbol: strict_validation
Source generation: baseline-27
Untracked: false
Comparison incomplete: false
```

Reviewer instruction:

```
Restore the deleted assertion in the current test.
```

Source excerpt:

```
assert!(results.is_empty());
```

## Accepted regions

Please leave these reviewed regions unchanged.

```
ID: hunk-query
Path: src/query-\xff.rs
Side: current
Lines: 4–5
Source generation: scan-47
```

## Omitted context

```
Pins: selection disabled (2 excluded)
Directives: rename-argument — stale location
```
