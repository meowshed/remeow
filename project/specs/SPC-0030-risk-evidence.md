---
id: SPC-0030
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0018]
---

# Review risk evidence

## Scope

Review presents three views of an active comparison. The full diff is the
normal reading surface. **Findings** lists the evidence below, available
reference estimates, open directives and moved code. The risk view filters the
diff to reported findings and hunks with open directives.

## Boundary

| Tag              | Evidence                                                                                                                                                                        |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Weaker test      | A Rust test gains `#[ignore]`, loses its test marker, has fewer recognized `assert!` variants or leaves the changed file. Assertion counts and a disappearing test need review. |
| Ignored error    | A Rust function gains an `Err` match arm with an empty block or unit result. The report says that the finding is likely, not certain.                                           |
| Public interface | A Rust declaration with plain `pub` is added, removed or changes its parsed signature.                                                                                          |
| Dependency       | A single-line version string in a supported Cargo dependency table changes.                                                                                                     |
| Not in Git       | Git reports a working file outside the index.                                                                                                                                   |

Rust syntax analysis uses the same bounded source parses as Review. Shared
Tree-sitter queries are prepared before the comparison's analysis deadline.
Ambiguous symbol names and unavailable sources limit evidence. Public interface
covers functions, structs, enums and traits. A test has `#[test]`,
`#[tokio::test]` or `#[async_std::test]`, and the counted macros are `assert!`,
`assert_eq!` and `assert_ne!`. UI labels distinguish supported Rust or Cargo
rules, incomplete source analysis and unsupported file types. Cargo coverage
includes simple quoted versions under `dependencies`, `dev-dependencies`,
`build-dependencies` and `workspace.dependencies`. Static test findings describe
source changes.

`Cargo.lock`, or `@generated` in a comment in the first six lines, supplies a
generated hint. A Rust edit
with the same tokens and non-whitespace bytes can supply a whitespace hint.
Findings and open directives keep priority over noise hints.

## Behaviour

- Leader `i` or `:risk_summary` opens **Findings**. Enter or a click selects
  the exact changed line where a finding has one. The list has the findings by
  rule, the measured uses, the open directives and the moved code, in this order.
  It ends with the two choices of what the review shows. It has at most 512 rows.
  `:risk_details` shows the evidence for the current file or hunk. In the Vim set
  `]r` and `[r` visit findings in the active file scope, with wraparound.
- `:risk_filter` shows risks and open directives. The comparison header
  reports shown and hidden hunk counts. Directives on unchanged files stay
  accessible in the summary and directive checklist. `:review_all` returns
  to the full diff. `:risk_resort` toggles priority order and turns the risk view
  on. These commands work in Review and not in Explore.
  Opening another view preserves the logical cursor where it can be shown.
- `:fold_review_noise` folds files with a noise hint and no visible evidence
  or open directive. Acceptance still requires the reviewer action.
- `:blast_radius` counts external references for a uniquely identified changed
  Rust symbol through an approved [language
  server](SPC-0029-language-server.md). The count removes duplicate source
  ranges and references in the declaration itself. It is scoped to the
  configured server, current comparison and in-workspace source catalog. The UI
  distinguishes unknown, pending, unavailable, partial and a measured zero. Up
  to 64 estimates remain until the next refresh. More than 200 references give a
  partial count, shown with a `+`. An arriving result updates the evidence while
  the cursor and sort order stay put.

Configure the initial summary threshold and adjust detection in Starlark. The
default threshold is zero, so Review opens the full diff. Set a positive
threshold to open **Findings** once per worktree when a comparison has at least
that many hunks. `disabled` takes `test_weakened`, `swallowed_error`,
`public_api`, `dependency` and `untracked`. `assertion_drop_min` is from 1 to
100 and defaults to 1.

```python
settings = config(risk = {
    "summary_hunks": 120,
    "disabled": ["swallowed_error"],
    "assertion_drop_min": 2,
})
```

## Failure paths

If a comparison has changed, reopen its summary to get fresh evidence.
Historical lines and ambiguous matches show why a reference estimate is
unavailable. The client indicates partial coverage when reference locations
exceed its limit, cannot be verified or filesystem activity makes the current
estimate provisional.
Full Review remains available even when a filtered view is empty.

The labeled fixture matrix in [risk.rs](../../src/review/risk.rs) contains
seven positive and eight negative cases for Rust or Cargo rules. It tests a
removed or debug-only assertion, an ignored test, an empty error arm, a public
API change, a generated file with a public change and a manifest version
change alongside corresponding non-findings. The matrix has zero observed
false positives and zero false negatives on those cases. Separate fixtures
cover incomplete parses, thresholds, unavailable references, duplicate
references and a 122-file comparison with exact jumps across both diff sides.
