---
artifact: requirements
topic: review
revised: 2026-12-22
---

# Review requirements

## REQ-0002

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/git_backend.rs, tests/pty.rs]

Remeow MUST identify the backend, workspace and exact comparison endpoints represented by each review view.

Verification and scope are specified in [#4](https://github.com/meowshed/remeow/issues/4).
The historical object reuse and release-mode probe are tracked in
[#117](https://github.com/meowshed/remeow/issues/117).

## REQ-0006

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/ui/review.rs, tests/pty.rs]

Remeow MUST preserve the logical review position across projections when its source location remains identifiable.

Verification and scope are specified in [#6](https://github.com/meowshed/remeow/issues/6).

## REQ-0008

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/review/anchor.rs, src/ui/review.rs, tests/pty.rs]

Remeow MUST keep an unresolved directive at the nearest place in its file when its target was rewritten, mark that the code changed, keep the earlier text, and let the reviewer move the directive.

Verification and scope are specified in [#12](https://github.com/meowshed/remeow/issues/12).

## REQ-0011

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/watch.rs, src/app/watch/reconcile.rs, src/ui/review.rs, tests/pty.rs]

Remeow MUST indicate invalidated worktree data before presenting a refreshed view.

Verification and scope are specified in [#11](https://github.com/meowshed/remeow/issues/11).

## REQ-0013

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/vcs/git/stage.rs, tests/pty.rs]

The Git backend MUST stage only explicitly selected accepted changes when the patch is compatible with its index.

Verification and scope are specified in [#16](https://github.com/meowshed/remeow/issues/16).

## REQ-0014

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/layout.rs, src/ui/review.rs, tests/shell.rs, tests/pty.rs]

Remeow MUST give the reviewer unified and side-by-side views of the same selected change in fixed semantic panes.

Verification and scope are specified in [#9](https://github.com/meowshed/remeow/issues/9).

## REQ-0018

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/review/risk.rs, src/app/risk.rs, src/ui/review.rs, tests/pty.rs]

Remeow MUST show the evidence or availability behind each risk tag presented to the reviewer.

Verification and scope are specified in [#20](https://github.com/meowshed/remeow/issues/20).

## REQ-0021

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/tests.rs, tests/pty.rs]

Remeow MUST expose context-appropriate commands through command and argument completion, hints for all incomplete chords, and equivalent pointer actions where useful. Feedback from a new action MUST be visible after a completed agent binding or handoff.

Popup actions MUST be reachable from the keyboard with visible focus and
selection at compact terminal sizes.

Verification and scope are specified in [#22](https://github.com/meowshed/remeow/issues/22), [#140](https://github.com/meowshed/remeow/issues/140) and [#187](https://github.com/meowshed/remeow/issues/187) and [#271](https://github.com/meowshed/remeow/issues/271).

## REQ-0036

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Owner follow-up
- tests: [tests/pty.rs, tests/packet.rs]

ReMeow MUST keep acceptance and explicit protection separate. It MUST
verify protected regions against observed source and include only verified
protections as preserve instructions in new handoffs. It MUST retain the
original excerpt and report uncertainty when the current target cannot be
identified.

Verification and scope are specified in [#55](https://github.com/meowshed/remeow/issues/55).

## REQ-0037

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Owner follow-up
- tests: [src/markdown.rs, src/app/directives/storage.rs, tests/pty.rs]

ReMeow MUST let reviewers read and navigate Markdown specifications, pin
sections, discuss source ranges and review changed sections through the
same handoff and checkpoint workflow as code. Rendered and raw views MUST
preserve source positions. Candidate reattachment MUST retain thread
history and require confirmation when source evidence is ambiguous.

Verification and scope are specified in [#57](https://github.com/meowshed/remeow/issues/57).

## REQ-0047

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Thread artifacts product decision
- tests: [tests/workflows.rs, tests/pty.rs, src/ui/artifacts.rs]

ReMeow MUST retain artifact metadata with the published thread message and
preserve artifact identity on replay. Small supported local attachments
MUST survive changes to the original file. Reviewers MUST be able to
inspect provenance and explicitly open or preview an attachment.

Verification and scope are specified in [#56](https://github.com/meowshed/remeow/issues/56).

## REQ-0063

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#209](https://github.com/meowshed/remeow/issues/209)
- tests: [src/app/layout.rs, src/ui/review.rs, tests/shell.rs, tests/pty.rs]

ReMeow MUST keep requested semantic panes and review actions reachable in
compact terminals, preserve focused source and draft state on resize, and
expose exact comparison identity when the main header is abbreviated.
Rendering and pointer targets MUST use the same visible geometry. Below the
supported minimum size the shell MUST explain how to restore the workspace
view and suspend invisible actions until the terminal is resized.

Verification and scope are specified in
[#209](https://github.com/meowshed/remeow/issues/209).

## REQ-0064

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#210](https://github.com/meowshed/remeow/issues/210)
- tests: [src/ui/review.rs, src/app/activity.rs, src/store/notifications.rs, tests/store.rs, tests/pty.rs]

ReMeow MUST expose review progress across the complete observed comparison,
including filtered, unavailable and pending work; it MUST expose fresh or
stale filesystem and binding-scoped delivery evidence alongside the current
review position. ReMeow MUST distinguish native notification attempts from
queue publication and receiver acknowledgement, retain failed or uncertain
notification evidence across process restarts, and provide access to the
associated receipts and recovery actions.

Verification and scope are specified in
[#210](https://github.com/meowshed/remeow/issues/210).

## REQ-0065

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#217](https://github.com/meowshed/remeow/issues/217)
- tests: [src/config/keys.rs, src/app/menu.rs, src/app/tests.rs, tests/shell.rs, tests/config.rs, tests/pty.rs]

ReMeow MUST expose searchable, executable contextual actions with effective
key bindings, argument entry, and capability explanations. First-use actions
MUST be reachable from empty workspace views through keyboard and pointer
input. The current interaction and source side MUST be identifiable. Escape
MUST restore the previous temporary view and keep unsaved drafts without a
question. Optional contextual hints MUST follow the layered keymap.

Verification and scope are specified in
[#217](https://github.com/meowshed/remeow/issues/217).

## REQ-0067

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#214](https://github.com/meowshed/remeow/issues/214)
- tests: [src/app/viewport.rs, src/ui/review.rs, tests/config.rs, tests/pty.rs]

ReMeow MUST keep independent horizontal viewport positions for source panes
and comparison sides, and provide configurable scroll margins, overflow
indicators, relative numbering and soft wrap. Visual continuation rows MUST
retain source byte coordinates for caret movement, selection, pointer
interaction, semantic navigation and review decisions. Changing a reading
preference MUST preserve the logical source position.

Verification and scope are specified in
[#214](https://github.com/meowshed/remeow/issues/214).

## REQ-0068

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#213](https://github.com/meowshed/remeow/issues/213)
- tests: [src/review/view.rs, src/ui/review.rs, tests/pty.rs]

ReMeow MUST expose omitted unchanged ranges as countable, expandable gap
rows and allow inspecting complete source at the selected comparison
coordinate. Expanded rows MUST keep exact source side and line identity
without changing the original hunks, review decisions, reverse patches or
staging. The projection MUST represent unexpanded ranges without allocating
a row for each omitted line.

Verification and scope are specified in
[#213](https://github.com/meowshed/remeow/issues/213).

## REQ-0069

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#211](https://github.com/meowshed/remeow/issues/211)
- tests: [src/app/conversations.rs, tests/store.rs, tests/pty.rs]

ReMeow MUST project open, unread and resolved code threads at their verified
source ranges and offer traversal, selection, creation and conversation
from the source caret. Thread lists MUST expose unbound anchors, original
source evidence, candidate locations and explicit reviewer reattachment.
Incoming replies MUST preserve source position and selection. Resolution
and confirmed anchor changes MUST preserve original evidence and messages
and reject conflicting concurrent changes.

Verification and scope are specified in
[#211](https://github.com/meowshed/remeow/issues/211).

## REQ-0070

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#212](https://github.com/meowshed/remeow/issues/212)
- tests: [src/app/composer.rs, src/ui/composer.rs, src/store/drafts.rs, tests/pty.rs]

ReMeow MUST provide a shared multiline composer for human directives,
conversation replies, task goals and review goals. The composer MUST preserve
grapheme boundaries, selection, cursor and suffix text during editing, paste,
undo and scrolling. It MUST distinguish local retention, local directive
save, handoff preview and publication. Kept drafts MUST survive restart and
concurrent draft changes MUST preserve the competing body. The configured
external editor MUST operate on a private draft document and import saved
UTF-8 text without changing the source workspace.

Verification and scope are specified in
[#212](https://github.com/meowshed/remeow/issues/212).

## REQ-0072

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#216](https://github.com/meowshed/remeow/issues/216)
- tests: [tests/git_backend.rs, tests/pty.rs]

ReMeow MUST support inspecting a Git commit against its selected parent and
comparing two immutable commit endpoints, including their unique merge base.
Historical comparison MUST exclude index and live working-copy changes,
preserve the previous review position and prevent working-copy mutations.
Historical target annotations MUST retain the exact revision and source
identity across comparison switches. Missing or ambiguous revisions MUST
preserve the prior usable comparison.

## REQ-0073

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#218](https://github.com/meowshed/remeow/issues/218)
- tests: [tests/pty.rs, src/store/rounds.rs, src/store/launches.rs]

ReMeow MUST expose task entry and review-round actions from the workspace
view, identify the exact comparison and latest delivery, and record a
reviewer-selected outcome with the reviewed source identity and decisions.
Recording MUST revalidate the comparison and durable decision version,
retain the review history, and leave open threads and Git state intact.
Interrupted agent launches MUST preserve a recovery record before the external
operation, resume the observed binding when available, and require explicit
reconciliation before repeating an uncertain launch.

## REQ-0074

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#224](https://github.com/meowshed/remeow/issues/224)
- tests: [src/markdown.rs, src/ui/syntax.rs, tests/pty.rs]

ReMeow MUST retain exact source cell coordinates when decorating Markdown
markup and switching between raw and formatted views. Caret, mouse, Flash,
Visual selection and wrapping MUST refer to those coordinates consistently.
Link navigation MUST use the parsed source range under the caret, preserving
explicit selection for ambiguous overlaps and exact revision identity for
historical references.

## REQ-0075

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#221](https://github.com/meowshed/remeow/issues/221)
- tests: [src/config/theme.rs, src/ui/syntax.rs, tests/config.rs, tests/store.rs, tests/pty.rs]

ReMeow MUST preserve review meaning, source positions and visible focus
through terminal color capabilities, monochrome presentation and optional
ASCII controls. Shipped RGB presets MUST provide readable text and caret
contrast. A headless review summary MUST expose comparison progress, pending
directives, unread thread counts and exact anchor evidence without requiring
a bound agent, terminal UI or implicit read acknowledgement.

## REQ-0076

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#219](https://github.com/meowshed/remeow/issues/219)
- tests: [src/review/structural.rs, src/ui/review.rs, tests/pty.rs]

ReMeow MUST expose bounded intra-line change emphasis and inspectable
matching-block evidence while retaining the complete canonical diff. Token
emphasis MUST preserve source coordinates and review decisions in both
projections. Uncertain pairs, ambiguous relocations and budget exclusions
MUST remain visible in the evidence counts, including whitespace-only edits.

## REQ-0080

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#246](https://github.com/meowshed/remeow/issues/246)
- tests: [src/config/theme.rs, tests/config.rs, src/ui/syntax.rs, src/app/theme_picker.rs]

ReMeow MUST embed an attributed catalog of named color schemes and variants,
allow Starlark layers to declare and select additional palettes, and provide
an interactive preview and selection that preserves independent terminal,
glyph and popup-frame preferences. Preview cancellation MUST restore the
previous effective palette. Syntax and review colors MUST be independently
configurable. The release archive MUST retain applicable palette notices.

## REQ-0084

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: [#252](https://github.com/meowshed/remeow/issues/252)
- tests: [src/review/view.rs, src/ui/review.rs, src/lsp/tests.rs]

ReMeow MUST let the reviewer move directly to the next or previous file
with pending review in the active file order, respecting risk filters and
preserving single-file presentation. Navigation MUST skip accepted files,
keep folded file headers reachable, and retain the prior source in jump
history. Implementation-provider navigation MUST retain verified source
locations through the language-server protocol.
