# Changelog

## Unreleased

- Publish verified Linux and Windows downloads, checksums and a matching Docker image after both public npm install checks pass.
- Wait for npm to finish processing uploads before checking their integrity.

## 0.1.3

- Publish both native npm packages and the entry package after a verified push to `master`, with automatic patch numbering.

- Show open reviews before history and add a best-match view, full role details and contextual dashboard previews.
- Confirm dashboard decisions, check for stale approvals and preserve manual CAPTCHA handoffs.
- Honor either dry-run setting consistently in the delivery pipeline and status displays.

- Reduce CLI startup stack use, reserve 8 MiB for the MSVC executable and check startup before Windows integration tests.
- Document model setup, slash commands and shell workflows, and expand the console command picker.
- Moved the landing page into its own repository directory.
- Make npm the primary install path and retire the Linux and Windows source launchers.
- Verify the npm global install and an offline search on Linux and Windows in CI.
- Added a documentation index, contribution templates and dependency update checks.
- Updated source and future packages to Apache License 2.0.

## 0.1.2

- The public npm package selects the scoped Windows and Linux x64 binaries.
- Setup guides cover the offline demo, model selection and scheduled operation.

## 0.1.1

- Published the unscoped npm CLI wrapper and the Linux x64 package. The Windows binary expected by this wrapper was unavailable.

## 0.1.0

- Initial Rust workspace with the terminal workflow for finding opportunities, reviewing drafts and running the background worker.
