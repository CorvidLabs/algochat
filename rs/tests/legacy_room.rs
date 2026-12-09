//! #82 / CRATE-11: Rust reads a legacy room that has no administration records.
//!
//! `vectors/legacy-room-v1.json` is what `ts/scripts/emit-legacy-room-vector.ts`
//! writes. Action 1 matches `vectors/group-v1.json`. A missing file fails.

use algochat::{open_group_membership, open_group_message, GroupMembership, PqSession};
use serde_json::Value;

const FILE: &str = "legacy-room-v1.json";

fn vector(name: &str) -> Value {
    let path = format!("{}/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("required vector {path} is missing: {error} (copy it with: cp vectors/{name} rs/vectors/)")
    });
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(value.as_str().expect("hex")).expect("hex")
}

fn bytes32(value: &Value) -> [u8; 32] {
    bytes(value).as_slice().try_into().expect("32 bytes")
}

#[test]
fn reads_legacy_actions_and_rejects_a_repeated_counter() {
    let value = vector(FILE);
    assert_eq!(
        value["generated_by"],
        "ts/scripts/emit-legacy-room-vector.ts"
    );
    let session = PqSession {
        session_key: bytes32(&value["session_key"]),
        sender_public: bytes32(&value["sender_x25519"]),
        recipient_public: [0; 32],
        handshake_id: bytes32(&value["handshake_id"]),
    };
    let group_id = bytes32(&value["group_id"]);
    let mailbox = bytes32(&value["mailbox"]);
    let sender = bytes32(&value["sender_address"]);
    let known_key = bytes32(&value["known_key"]);
    let memberships = value["memberships"].as_array().unwrap();
    assert_eq!(memberships.len(), 4);
    for (index, item) in memberships.iter().enumerate() {
        let action = u8::try_from(index + 1).unwrap();
        let note = bytes(&item["note"]);
        assert_eq!(note.len(), 195, "action {action}");
        assert_eq!(item["action"].as_u64(), Some(action as u64));
        assert_eq!(item["epoch"].as_u64(), Some(action as u64));
        let opened = open_group_membership(&note, &session).expect("legacy membership opens");
        assert_eq!(
            opened,
            GroupMembership {
                action,
                epoch: action as u32,
                group_id,
                mailbox,
                group_key: bytes32(&item["group_key"]),
            }
        );
    }
    let frozen = vector("group-v1.json");
    assert_eq!(memberships[0]["note"], frozen["membership_note"]);
    assert_eq!(known_key, bytes32(&memberships[3]["group_key"]));

    let messages = value["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    let mut seen = Vec::new();
    for message in messages {
        let note = bytes(&message["note"]);
        let counter = u32::try_from(message["counter"].as_u64().unwrap()).unwrap();
        let opened = open_group_message(&note, &known_key, &sender, &seen).unwrap();
        assert_eq!(
            opened.plaintext,
            message["plaintext"].as_str().unwrap().as_bytes()
        );
        assert_eq!(opened.epoch, 4);
        assert_eq!(opened.counter, counter);
        seen.push((4, counter));
        let replay = open_group_message(&note, &known_key, &sender, &seen).unwrap_err();
        assert!(replay.to_string().contains("repeated"), "{replay}");
    }
}
