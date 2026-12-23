# Contributing to ReMeow

Read the [code of conduct](CODE_OF_CONDUCT.md), the [development workflow](WORKFLOW.md), the [testing guidelines](TESTING_GUIDELINES.md), and the relevant part of the [project record](project/README.md).

Install [mise](https://mise.jdx.dev/getting-started.html), then from the repository root run:

```sh
mise trust
mise install
mise run hooks
```

Set up [verified commit signing](https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification). Contributors certify their own work under the [Developer Certificate of Origin](https://developercertificate.org/) by signing off with their approved Git identity. Use `git commit -S -s` for commits you certify.

Start from an issue and a branch based on `main`. Read the relevant requirement and specification before changing behavior. For new source files, add the SPDX headers described in the [workflow](WORKFLOW.md#source-attribution).

Use `mise run verify-fast` while iterating, `mise run verify` for the working change, and `mise run verify-push` before queueing. Report verification in a PR comment or link to its results. Use the PR title and description as the final squash message.
