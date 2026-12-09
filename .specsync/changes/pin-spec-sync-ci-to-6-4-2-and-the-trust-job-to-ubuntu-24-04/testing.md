---
change: pin-spec-sync-ci-to-6-4-2-and-the-trust-job-to-ubuntu-24-04
artifact: testing
---

# Testing

- `specsync change audit` exits 0 after this change covers `.github/workflows/spec-sync.yml` and `.github/workflows/trust.yml`.
- `augur gate --range 3fc17f0dfa7dd00beadab2e7f9f173340602c211..HEAD --threshold block` on the parent commit printed `proceed (risk 34)`.
- In `rs/`: `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --locked` passed after collapsing the room-join assertion.
