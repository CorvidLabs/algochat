//! #80 / CRATE-8: Rust joins a room over a Hybrid session TypeScript wrote.
//!
//! `vectors/room-join-v1.json` is a byte copy of the file
//! `ts/scripts/emit-room-join-vector.ts` writes. Every account seed is
//! synthetic. A missing file fails.

use algochat::{
    accept_pq_handshake, delivery_authorized, derive_keys_from_seed, derive_mlkem768,
    open_group_key_delivery, open_group_message, reduce_admin, sender_may_post, AdminEvent,
};
use ed25519_dalek::SigningKey;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const FILE: &str = "room-join-v1.json";

fn vector() -> Value {
    let path = format!("{}/vectors/{FILE}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("required vector {path} is missing: {error} (copy it with: cp vectors/{FILE} rs/vectors/)")
    });
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn keys(object: &Value, expected: &[&str], context: &str) {
    let actual: BTreeSet<&str> = object
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    assert!(
        actual == expected,
        "{context}: fields differ"
    );
}

fn text<'a>(value: &'a Value, context: &str) -> &'a str {
    match value.as_str() {
        Some(text) => text,
        None => panic!("{context}: not a string"),
    }
}

fn bytes(value: &Value, context: &str) -> Vec<u8> {
    match hex::decode(text(value, context)) {
        Ok(bytes) => bytes,
        Err(_) => panic!("{context}: not hex"),
    }
}

fn bytes32(value: &Value, context: &str) -> [u8; 32] {
    bytes(value, context)
        .as_slice()
        .try_into()
        .unwrap_or_else(|_| panic!("{context}: not 32 bytes"))
}

#[test]
fn members_join_over_the_hybrid_session_and_read_the_room() {
    let value = vector();
    keys(
        &value,
        &[
            "accounts",
            "deliveries",
            "description",
            "generated_by",
            "handshakes",
            "messages",
            "records",
            "room",
        ],
        FILE,
    );
    assert_eq!(value["generated_by"], "ts/scripts/emit-room-join-vector.ts");

    let mut seeds = BTreeMap::new();
    let mut addresses = BTreeMap::new();
    let accounts = value["accounts"].as_object().unwrap();
    assert_eq!(
        accounts.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(["member_a", "member_b", "outsider", "owner"])
    );
    for (name, account) in accounts {
        keys(
            account,
            &["address", "encaps_key", "seed", "x25519_public"],
            name,
        );
        let seed = bytes(&account["seed"], name);
        let address = SigningKey::from_bytes(seed.as_slice().try_into().unwrap())
            .verifying_key()
            .to_bytes();
        let expected = bytes(&account["address"], name);
        assert!(
            address.as_slice() == expected.as_slice(),
            "{name}: address mismatch"
        );
        let (_, public) = derive_keys_from_seed(&seed).unwrap();
        let x25519 = bytes(&account["x25519_public"], name);
        assert!(
            public.as_bytes().as_slice() == x25519.as_slice(),
            "{name}: x25519 mismatch"
        );
        let mlkem = derive_mlkem768(&seed).unwrap();
        let encaps = bytes(&account["encaps_key"], name);
        assert!(
            mlkem.encaps_key.as_slice() == encaps.as_slice(),
            "{name}: encaps key mismatch"
        );
        seeds.insert(name.clone(), seed);
        addresses.insert(name.clone(), address);
    }

    keys(
        &value["room"],
        &["epoch", "group_id", "group_key", "mailbox", "name"],
        "room",
    );
    let group_id = bytes32(&value["room"]["group_id"], "group id");
    let mailbox = bytes32(&value["room"]["mailbox"], "mailbox");
    let group_key = bytes32(&value["room"]["group_key"], "group key");
    let epoch = u32::try_from(value["room"]["epoch"].as_u64().unwrap()).unwrap();
    assert_eq!(epoch, 1);
    assert_eq!(value["room"]["name"], "room");

    let mut events = Vec::new();
    let mut record_tx = BTreeMap::new();
    for record in value["records"].as_array().unwrap() {
        let name = text(&record["name"], "record").to_string();
        keys(
            record,
            &[
                "name", "note", "offset", "op", "round", "sender", "subject", "tx_id",
            ],
            &name,
        );
        let sender_name = text(&record["sender"], &name);
        let event = AdminEvent {
            note: bytes(&record["note"], &name),
            sender: addresses[sender_name],
            tx_id: bytes32(&record["tx_id"], &name),
            round: record["round"].as_u64().unwrap(),
            offset: record["offset"].as_u64().unwrap(),
        };
        assert!(record_tx.insert(name, event.tx_id).is_none());
        events.push(event);
    }
    assert_eq!(events.len(), 3, "create and two adds");
    let reduced = reduce_admin(&events);
    assert!(reduced.rejected.is_empty(), "{:?}", reduced.rejected);
    let state = reduced.state.expect("the room exists");
    assert_eq!(state.epoch, epoch);
    assert_eq!(state.group_id, group_id);
    assert_eq!(state.mailbox, mailbox);
    assert_eq!(state.name, b"room");
    assert_eq!(state.policy, 1, "invite-only");
    assert_eq!(state.members.len(), 3);
    assert!(state.members.contains(&addresses["owner"]));
    assert!(state.members.contains(&addresses["member_a"]));
    assert!(state.members.contains(&addresses["member_b"]));
    assert!(!state.members.contains(&addresses["outsider"]));

    let handshakes: BTreeMap<_, _> = value["handshakes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let name = text(&item["name"], "handshake").to_string();
            keys(
                item,
                &[
                    "handshake_id",
                    "name",
                    "note",
                    "recipient",
                    "sender",
                    "session_key",
                ],
                &name,
            );
            (name, item)
        })
        .collect();
    assert_eq!(handshakes.len(), 2);

    for delivery in value["deliveries"].as_array().unwrap() {
        let recipient = text(&delivery["recipient"], "delivery").to_string();
        keys(
            delivery,
            &["admin", "epoch", "handshake", "note", "recipient"],
            &recipient,
        );
        let handshake = &handshakes[text(&delivery["handshake"], &recipient)];
        assert_eq!(handshake["sender"], "owner");
        assert_eq!(handshake["recipient"], recipient);
        let note = bytes(&handshake["note"], &recipient);
        assert_eq!(note.len(), 2366);
        assert_eq!(
            Sha256::digest(&note).as_slice(),
            bytes(&handshake["handshake_id"], &recipient)
        );
        let session =
            accept_pq_handshake(&note, &seeds[&recipient]).expect("member accepts the handshake");
        assert_eq!(
            session.session_key.as_slice(),
            bytes(&handshake["session_key"], &recipient)
        );
        let opened = open_group_key_delivery(&bytes(&delivery["note"], &recipient), &session)
            .unwrap_or_else(|error| panic!("{recipient} cannot open the delivery: {error}"));
        assert_eq!(opened.group_key, group_key);
        assert_eq!(opened.group_id, group_id);
        assert_eq!(opened.mailbox, mailbox);
        assert_eq!(opened.epoch, epoch);
        let admin = text(&delivery["admin"], &recipient);
        assert_eq!(opened.admin_tx_id, record_tx[admin]);
        assert!(delivery_authorized(
            &reduced.accepted,
            &opened.admin_tx_id,
            &addresses["owner"],
            &addresses[&recipient],
            epoch,
        ));
        assert!(!delivery_authorized(
            &reduced.accepted,
            &opened.admin_tx_id,
            &addresses["owner"],
            &addresses["outsider"],
            epoch,
        ));
    }

    let mut seen = BTreeMap::<String, Vec<(u32, u32)>>::new();
    for message in value["messages"].as_array().unwrap() {
        let sender_name = text(&message["sender"], "message");
        keys(
            message,
            &["counter", "epoch", "note", "plaintext", "sender", "show"],
            sender_name,
        );
        let sender = addresses[sender_name];
        let message_epoch = u32::try_from(message["epoch"].as_u64().unwrap()).unwrap();
        let counter = u32::try_from(message["counter"].as_u64().unwrap()).unwrap();
        let note = bytes(&message["note"], sender_name);
        let show = message["show"].as_bool().unwrap();
        assert_eq!(
            sender_may_post(&state, &sender, message_epoch),
            show,
            "{sender_name}"
        );
        if !show {
            continue;
        }
        let already = seen.get(sender_name).map(Vec::as_slice).unwrap_or(&[]);
        let opened = open_group_message(&note, &group_key, &sender, already)
            .unwrap_or_else(|error| panic!("{sender_name} message {counter}: {error}"));
        assert_eq!(
            opened.plaintext,
            message["plaintext"].as_str().unwrap().as_bytes()
        );
        assert_eq!(opened.epoch, message_epoch);
        assert_eq!(opened.counter, counter);
        let mut prior = already.to_vec();
        prior.push((message_epoch, counter));
        let replay = open_group_message(&note, &group_key, &sender, &prior).unwrap_err();
        assert!(replay.to_string().contains("repeated"), "{replay}");
        seen.insert(sender_name.to_string(), prior);
    }
    assert_eq!(seen["owner"].len(), 2);
    assert_eq!(seen["member_a"].len(), 2);
    assert_eq!(seen["member_b"].len(), 1);
}
