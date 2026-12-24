---
artifact: requirements
topic: explore
revised: 2026-12-22
---

# Explore requirements

## REQ-0007

- class: functional
- status: approved
- revised: 2026-12-21
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [tests/pty.rs]

Remeow MUST let the reviewer pin a repository source location from a read-only Explore view.

Verification and scope are specified in [#10](https://github.com/meowshed/remeow/issues/10).

## REQ-0015

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/syntax.rs, src/app/directives/storage.rs, tests/pty.rs]

Remeow MUST provide syntax-aware context for supported languages with a usable text fallback.

Verification and scope are specified in [#15](https://github.com/meowshed/remeow/issues/15).

## REQ-0016

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/app/search/provider.rs, tests/pty.rs]

Remeow MUST preserve an actionable source location for results exposed by its file, text, directive and symbol pickers.

Verification and scope are specified in [#18](https://github.com/meowshed/remeow/issues/18).

## REQ-0017

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: Product brief and owner follow-up
- tests: [src/lsp/source.rs, src/lsp/transport.rs, src/lsp/tests.rs, tests/pty.rs]

Remeow MUST apply configured language-server navigation and diagnostics to the document version and revision side they represent.

Verification and scope are specified in [#19](https://github.com/meowshed/remeow/issues/19), [#193](https://github.com/meowshed/remeow/issues/193) and [#196](https://github.com/meowshed/remeow/issues/196).
