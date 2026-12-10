# Lesson bundle: pin-spec-sync-ci-to-6-4-2-and-the-trust-job-to-ubuntu-24-04

Material for folding this change's lessons into each affected module's lesson file.
Synthesise from what actually happened below; do not restate the change description.

## What this change was

- **Title**: Pin Spec Sync CI to 6.4.2 and the trust job to Ubuntu 24.04
- **Kind**: BugFix
- **Paths**: .github/workflows/spec-sync.yml, .github/workflows/trust.yml
- **Acceptance**: The Spec Sync job installs SpecSync 6.4.2 and specsync change audit exits 0. The trust job runs on ubuntu-24.04, so the augur risk step starts instead of exiting 127 because libxml2.so.2 is missing.

## Evidence

- Verification commit: `f27b690330a300d7e62351a4a3029ce55e257382`
- Base commit: `821ebff409518261646dac0219a20198464208e9`
- Verified by: `specsync check (no spec in scope)`

## From the change's context.md

# Context

PR #92's Spec Sync job installs SpecSync 6.1.1. `specsync change audit` then refuses the archived change `cover-the-falcon-and-room-test-vector-index`, because that package is workflow version 3 and 6.1.1 tells the operator to upgrade. Local SpecSync 6.4.2 audits the same tree with 0 active changes.

The trust job's risk step runs the published augur 1.0.0 binary. On ubuntu-latest, now 26.04, that binary exits 127: `libxml2.so.2` is not installed, and 26.04's libxml2 is `libxml2.so.16`. Ubuntu 24.04 still has `libxml2.so.2`. This is CorvidLabs/augur#59. The lifecycle and contract steps already passed.

`cargo fmt --all -- --check` in `rs/` was also red: the room-join field assertion was wrapped onto more than one line. That is formatting only, and it is outside this change's paths.

## From the change's testing.md

# Testing

- `specsync change audit` exits 0 after this change covers `.github/workflows/spec-sync.yml` and `.github/workflows/trust.yml`.
- `augur gate --range 3fc17f0dfa7dd00beadab2e7f9f173340602c211..HEAD --threshold block` on the parent commit printed `proceed (risk 34)`.
- In `rs/`: `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --locked` passed after collapsing the room-join assertion.

## Where these lessons go

This change declared no affected specs, so there is no module context to fold into.
