# Lesson bundle: cover-the-falcon-and-room-test-vector-index

Material for folding this change's lessons into each affected module's lesson file.
Synthesise from what actually happened below; do not restate the change description.

## What this change was

- **Title**: Cover the Falcon and room test-vector index
- **Kind**: BugFix
- **Paths**: TEST-VECTORS.md
- **Acceptance**: TEST-VECTORS.md names the Falcon-1024 and room vector files, and the Rust tests read those same files.

## Evidence

- Verification commit: `d7113101920d28b4ee89e63db8ae4a76a11997d0`
- Base commit: `aadea852b1ca80bde9c32a8268de01f8a54bd28f`
- Verified by: `specsync check --spec protocol`

## From the change's context.md

# Context

TEST-VECTORS.md indexes the released vector files the Rust crate checks.

## From the change's testing.md

# Testing

cargo test --test falcon_account --test room_join --test room_epoch --test legacy_room passed on this tree.

## Where these lessons go

This change declared no affected specs, so there is no module context to fold into.
