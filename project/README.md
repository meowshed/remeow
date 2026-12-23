# Remeow project record

| Artifact                                   | Location                                                   | Purpose                                                 |
| ------------------------------------------ | ---------------------------------------------------------- | ------------------------------------------------------- |
| Vision                                     | [vision.md](vision.md)                                     | Audience, goals, boundaries, and risks                  |
| Requirements                               | `project/requirements/<topic>.md`                          | Obligations the product must meet                       |
| Specifications                             | `project/specs/SPC-NNNN-<topic>.md`                        | Behavior the system implements                          |
| Research, decisions, features, and defects | [GitHub Issues](https://github.com/meowshed/remeow/issues) | Evidence, rationale, acceptance criteria, and open work |
| Roadmap                                    | [roadmap.md](../roadmap.md)                                | Execution order and issue dependencies                  |

## Requirements

Group requirements by topic. The file has `artifact: requirements`, `topic`,
and `revised` in its front matter. Give each obligation a unique
`## REQ-NNNN` heading, a class, status, revision date, and verification method.
Link the issue or source that motivates the requirement in the text. After
implementation, add `- tests: [...]` with the repository paths of automated
verification. Describe the review method for requirements verified by judgment.

## Specifications

Use front matter with `id: SPC-NNNN`, `artifact: spec`, `status: live`,
`revised`, and `states` listing the requirements the specification covers.
Describe the scope, boundary, behavior, and failure paths. Put proposals and
decision rationale in the linked GitHub issue.

With Meowpaw installed, run `paw check` to validate the record, `paw index`
to browse artifacts, and `paw show <id>` to inspect one.
