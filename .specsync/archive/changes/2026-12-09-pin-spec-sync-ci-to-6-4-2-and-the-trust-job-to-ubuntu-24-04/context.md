---
change: pin-spec-sync-ci-to-6-4-2-and-the-trust-job-to-ubuntu-24-04
artifact: context
---

# Context

PR #92's Spec Sync job installs SpecSync 6.1.1. `specsync change audit` then refuses the archived change `cover-the-falcon-and-room-test-vector-index`, because that package is workflow version 3 and 6.1.1 tells the operator to upgrade. Local SpecSync 6.4.2 audits the same tree with 0 active changes.

The trust job's risk step runs the published augur 1.0.0 binary. On ubuntu-latest, now 26.04, that binary exits 127: `libxml2.so.2` is not installed, and 26.04's libxml2 is `libxml2.so.16`. Ubuntu 24.04 still has `libxml2.so.2`. This is CorvidLabs/augur#59. The lifecycle and contract steps already passed.

`cargo fmt --all -- --check` in `rs/` was also red: the room-join field assertion was wrapped onto more than one line. That is formatting only, and it is outside this change's paths.
