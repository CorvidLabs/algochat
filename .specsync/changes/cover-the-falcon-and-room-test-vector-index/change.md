---
id: cover-the-falcon-and-room-test-vector-index
state: verifying
type: bug_fix
base_commit: aadea852b1ca80bde9c32a8268de01f8a54bd28f
---

# Cover the Falcon and room test-vector index

## Intent

Cover the Falcon and room test-vector index

## Affected Canonical Specs

- None

## Acceptance Criteria

- TEST-VECTORS.md names the Falcon-1024 and room vector files, and the Rust tests read those same files.

## No-spec Rationale

TEST-VECTORS.md is the index of released vectors. The Rust and TypeScript tests check those bytes; this file does not change a requirement.
