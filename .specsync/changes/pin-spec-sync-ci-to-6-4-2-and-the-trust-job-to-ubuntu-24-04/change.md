---
id: pin-spec-sync-ci-to-6-4-2-and-the-trust-job-to-ubuntu-24-04
state: verifying
type: bug_fix
base_commit: 821ebff409518261646dac0219a20198464208e9
---

# Pin Spec Sync CI to 6.4.2 and the trust job to Ubuntu 24.04

## Intent

Pin Spec Sync CI to 6.4.2 and the trust job to Ubuntu 24.04

## Affected Canonical Specs

- None

## Acceptance Criteria

- The Spec Sync job installs SpecSync 6.4.2 and specsync change audit exits 0. The trust job runs on ubuntu-24.04, so the augur risk step starts instead of exiting 127 because libxml2.so.2 is missing.

## No-spec Rationale

The Spec Sync job still installs SpecSync 6.1.1, which cannot read the workflow-v3 archive already on this branch. The trust job runs on ubuntu-latest, which is now Ubuntu 26.04, and the published augur binary exits 127 because libxml2.so.2 is gone. These pins do not change a protocol requirement.
