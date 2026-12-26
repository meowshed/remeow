---
id: SPC-0011
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-0008, REQ-0070]
---

# Review directives and acceptance

## Scope

The local review session keeps directives from source or diff selections and
the reviewer's acceptance decisions. The session lives in the worktree's
SQLite database.

## Boundary

A directive records a stable ID, kind, body, delivery version, lifecycle and
source location. A line anchor records the raw selected text, source side,
document fingerprint and neighboring line fingerprints. A confirmed manual
reattachment retains the original location and excerpt. A directive on a whole
file has no lines and no excerpt. Attachment state is
derived separately from the lifecycle.

Acceptance records reviewed content in the active worktree and comparison
base. Its identity includes the path and hunk fingerprint. Repeated hunks
also require matching positions in the same source versions. A refreshed
comparison can retire a mark that has changed or vanished. An unavailable
source defers that retirement.

## Behaviour

- Press `c` on any row in Explore or Review. The place depends on the row:

  | Row                              | Place of the directive                                       |
  | -------------------------------- | ------------------------------------------------------------ |
  | Changed, unchanged or blank line | That line on the side shown                                  |
  | Selected lines                   | The selection                                                |
  | Hidden unchanged lines           | The hidden block on the current side                         |
  | Hunk header                      | The hunk on the current side, or the base side for a removal |
  | File header or description       | The whole file                                               |

  An excerpt has at most 16 KiB. A longer place is shortened at a line, and the
  composer says so. Protected regions need text and are never shortened. The
  editor opens beside the line, shows the code and names the place. Tab moves to
  the type: Fix, Question, Design or Rule. Left, Right, Space or a click chooses
  it, and any other letter goes on with the text. Enter saves the directive and
  ends the selection. Use the [shared composer](SPC-0056-multiline-composer.md)
  for multiline editing and external editor import. On a line with a draft `c`
  opens the draft and says so. On a line with an unsent directive it opens that
  one and names `:thread_new`, which writes another one. With several unsent
  directives, choose from a list. A selection or a whole hunk continues only the
  draft or directive of exactly the same lines, so select the line to add a
  separate one.

- Press `x` in Review to ask for a revert. It opens the same editor for the whole
  hunk, the selection or the file with "Revert this change." ReMeow does not
  change the file.

- `Space t` or `:comments` lists every directive and draft with the
  [threads](SPC-0017-worktree-conversations.md). A directive that was not sent
  opens for editing. A sent one opens its thread, where Tab offers **Edit the
  comment** and **Move to the cursor line**. `d` marks it done or opens it again.
  Named commands take an explicit directive ID, with argument completion. The
  list and the anchors stay available after restart.
- Use `:comment_history ID` to open the evidence of a directive's
  [thread](SPC-0013-review-threads.md). `:comment_move ID` moves the
  directive to the selected lines.
- The source range can follow a unique exact excerpt after line shifts or a
  backend-identified rename. Multiple candidates require unique context
  evidence for automatic attachment. A blank excerpt always requires unique
  context. A directive on a whole file follows its path and a detected rename.
  An open Fix labels its file or hunk
  and blocks acceptance of that affected region. A Fix on a whole file blocks
  accepting the file, but not its single hunks. The message about a blocked
  change has an **Open** button that leads to the Fix.
- The last line of an open comment shows the beginning of its newest message
  after the code, in the muted color. It takes only free space, and is left out
  when fewer than 12 cells are left. Several comments show the first one and how
  many more there are.
- Press `a` to accept the hunk at the cursor, every hunk that a selection
  touches, or all hunks of a file on its header. `A` accepts the file from
  anywhere in it. Neither asks first. Hunks with an open Fix are skipped, and the
  message says how many and that files are not changed. In a selection with Vim
  keys `a` begins a text object, so the line menu (Enter) offers accepting.
- `u` takes back the last accept, resolved directive or thread, removed pin,
  discarded draft or discarded reply, newest first, up to 32 steps. The message
  about each of them has an **Undo** button. Undo leaves alone what was accepted
  before the step. A resolved directive returns to its earlier status. The steps
  end with the program or a change of worktree. Sending cannot be taken back.
  Accepted changes leave the review and the list of changed files, and the
  cursor goes on to the next change. Leader `a` or `:show_accepted` shows them
  folded and hides them again. A jump shows the accepted change that it leads
  to. A change with a comment stays until it is accepted.
- Leader `A` or `:accept_all` accepts all changes that are left, after a question
  that lists them by file. Changes with an open Fix and files that cannot be
  read are left out. When everything is accepted, the review says so and offers
  to finish it.
- `a` and `A` work in Whole files too, on the changed lines at the cursor or in
  the selection. An accepted change has no mark there. Use `Alt-a` or `:review_reopen` to reopen a
  selected review decision. Acceptance writes only local review state.

## Failure paths

If the target was rewritten, the comment stays at the nearest place in its file,
as in [SPC-0013](SPC-0013-review-threads.md). It says that the code changed,
keeps the earlier text and can be moved. A delivery has the new place, the
earlier text and a note about it. A comment without a place, because its file is
gone, is left out of a delivery and stays in the list. The reviewer controls
resolution. A conflicting concurrent edit keeps the durable revision, retains
the draft and reports that the directive needs refreshing. A session holds up to
256 directives, and resolved ones count too. Saving one more fails and keeps the
draft. When the accepted content changes, a refreshed view reopens that review
decision without assigning an author or changing files or the index.

Closing a directive keeps its draft without a question. The message names the
place and has a **Continue** button. The lines of a draft are marked `~`. The mark
follows the text when lines move, also after a restart. A draft that was emptied
is discarded, and `u` brings it back.
