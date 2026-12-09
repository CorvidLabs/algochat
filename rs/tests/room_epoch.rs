//! #81 / CRATE-9 and CRATE-10: Rust follows a room key change, keeps history
//! on the epoch's own key, and resumes an interrupted batch of 16.
//!
//! `vectors/room-epoch-v1.json` is what `ts/scripts/emit-room-epoch-vector.ts`
//! writes. It grows the room-join room. A missing file fails.

use algochat::{
    accept_pq_handshake, authorized_recipients, channel_departures, delivery_authorized,
    derive_keys_from_seed, derive_mlkem768, next_delivery_batch, open_group_key_delivery,
    open_group_message, pending_key_deliveries, reduce_admin, reduce_admin_with_parent, AdminEvent,
};
use ed25519_dalek::SigningKey;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const FILE: &str = "room-epoch-v1.json";

fn vector() -> Value {
    let path = format!("{}/vectors/{FILE}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("required vector {path} is missing: {error} (copy it with: cp vectors/{FILE} rs/vectors/)")
    });
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn bytes(value: &Value, context: &str) -> Vec<u8> {
    let text = match value.as_str() {
        Some(text) => text,
        None => panic!("{context}: not a string"),
    };
    match hex::decode(text) {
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

fn list32(value: &Value, context: &str) -> Vec<[u8; 32]> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("{context}: not a list"))
        .iter()
        .enumerate()
        .map(|(index, item)| bytes32(item, &format!("{context}[{index}]")))
        .collect()
}

fn event(value: &Value) -> AdminEvent {
    AdminEvent {
        note: bytes(&value["note"], "note"),
        sender: bytes32(&value["sender"], "sender"),
        tx_id: bytes32(&value["tx_id"], "tx id"),
        round: value["round"].as_u64().unwrap(),
        offset: value["offset"].as_u64().unwrap(),
    }
}

#[test]
fn follows_the_key_change_and_resumes_the_batch() {
    let value = vector();
    assert_eq!(
        value["generated_by"],
        "ts/scripts/emit-room-epoch-vector.ts"
    );

    let mut seeds = BTreeMap::new();
    let mut addresses = BTreeMap::new();
    let accounts = value["accounts"].as_object().unwrap();
    assert_eq!(
        accounts.len(),
        20,
        "owner, two members, outsider, and 16 more"
    );
    for (name, account) in accounts {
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
        let encaps = derive_mlkem768(&seed).unwrap().encaps_key;
        let expected_encaps = bytes(&account["encaps_key"], name);
        assert!(
            encaps.as_slice() == expected_encaps.as_slice(),
            "{name}: encaps key mismatch"
        );
        seeds.insert(name.clone(), seed);
        addresses.insert(name.clone(), address);
    }
    let owner = addresses["owner"];
    let removed_name = value["room"]["removed"].as_str().unwrap();
    let removed = addresses[removed_name];
    let epoch1_key = bytes32(&value["room"]["epoch1_key"], "epoch 1 key");
    let epoch2_key = bytes32(&value["room"]["epoch2_key"], "epoch 2 key");
    let group_id = bytes32(&value["room"]["group_id"], "group id");

    let parent: Vec<AdminEvent> = value["parent_records"]
        .as_array()
        .unwrap()
        .iter()
        .map(event)
        .collect();
    assert_eq!(parent.len(), 20);
    let reduced = reduce_admin(&parent);
    assert!(reduced.rejected.is_empty(), "{:?}", reduced.rejected);
    let state = reduced.state.expect("room");
    assert_eq!(state.epoch, 2);
    assert_eq!(state.members.len(), 18);
    assert!(!state.members.contains(&removed));
    assert!(state.members.contains(&owner));

    let remove = reduced.accepted.last().expect("remove");
    assert_eq!(remove.epoch, 2);
    assert_eq!(remove.subject, removed);
    let authorized = authorized_recipients(&reduced.accepted, &remove.tx_id, &owner, 2);
    assert!(authorized.contains(&owner));
    let others: Vec<[u8; 32]> = authorized
        .into_iter()
        .filter(|item| *item != owner)
        .collect();
    assert_eq!(
        others,
        list32(&value["handout"]["recipients"], "recipients")
    );
    assert!(!others.contains(&removed));
    assert_eq!(others.len(), 17);
    let first_batch = next_delivery_batch(&others);
    assert_eq!(
        first_batch,
        list32(&value["handout"]["first_batch"], "first batch")
    );
    assert_eq!(first_batch.len(), 16);
    let landed = first_batch[..15].to_vec();
    assert_eq!(landed, list32(&value["handout"]["landed"], "landed"));
    let pending = pending_key_deliveries(&others, &landed);
    assert_eq!(
        pending,
        list32(&value["handout"]["pending_after_first"], "pending")
    );
    let resume = next_delivery_batch(&pending);
    assert_eq!(resume, list32(&value["handout"]["resume_batch"], "resume"));
    assert_eq!(resume.len(), 2);
    let mut resumed = landed.clone();
    resumed.extend_from_slice(&resume);
    assert!(pending_key_deliveries(&others, &resumed).is_empty());
    assert_eq!(
        value["handout"]["pending_after_resume"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let landed_set: BTreeSet<_> = landed.iter().copied().collect();
    assert!(resume.iter().all(|item| !landed_set.contains(item)));

    let deliveries = value["deliveries"].as_array().unwrap();
    assert_eq!(deliveries.len(), 17);
    let mut seen_passes = BTreeMap::<&str, usize>::new();
    for delivery in deliveries {
        let name = delivery["recipient"].as_str().unwrap();
        let pass = delivery["pass"].as_str().unwrap();
        *seen_passes.entry(pass).or_default() += 1;
        let note = bytes(&delivery["handshake_note"], name);
        assert_eq!(
            Sha256::digest(&note).as_slice(),
            bytes(&delivery["handshake_id"], name)
        );
        let session = accept_pq_handshake(&note, &seeds[name]).expect(name);
        assert_eq!(
            session.session_key.as_slice(),
            bytes(&delivery["session_key"], name)
        );
        let opened =
            open_group_key_delivery(&bytes(&delivery["note"], name), &session).expect(name);
        assert_eq!(opened.group_key, epoch2_key);
        assert_eq!(opened.group_id, group_id);
        assert_eq!(opened.epoch, 2);
        assert_eq!(opened.admin_tx_id, remove.tx_id);
        assert!(delivery_authorized(
            &reduced.accepted,
            &remove.tx_id,
            &owner,
            &addresses[name],
            2
        ));
    }
    assert_eq!(seen_passes["first"], 15);
    assert_eq!(seen_passes["resume"], 2);
    assert!(!delivery_authorized(
        &reduced.accepted,
        &remove.tx_id,
        &owner,
        &removed,
        2
    ));

    let old = &value["messages"]["epoch1"];
    let old_note = bytes(&old["note"], "epoch 1");
    let opened = open_group_message(&old_note, &epoch1_key, &owner, &[]).unwrap();
    assert_eq!(opened.plaintext, b"owner says hello");
    assert_eq!(opened.epoch, 1);
    assert!(open_group_message(&old_note, &epoch2_key, &owner, &[]).is_err());
    let new_note = bytes(&value["messages"]["epoch2"]["note"], "epoch 2");
    let opened = open_group_message(&new_note, &epoch2_key, &owner, &[]).unwrap();
    assert_eq!(opened.plaintext, b"epoch two");
    assert_eq!(opened.epoch, 2);
    assert!(open_group_message(&new_note, &epoch1_key, &owner, &[]).is_err());

    let channel_records: Vec<AdminEvent> = value["channel"]["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(event)
        .collect();
    assert_eq!(channel_records.len(), 4);
    let stale = reduce_admin_with_parent(&channel_records[..3], &parent);
    let stale_state = stale.state.expect("channel before its remove");
    let gone = channel_departures(&stale_state, &state).unwrap();
    assert_eq!(gone, list32(&value["channel"]["departures"], "departures"));
    assert_eq!(gone, vec![removed]);
    let channel = reduce_admin_with_parent(&channel_records, &parent);
    assert!(channel.rejected.is_empty(), "{:?}", channel.rejected);
    let channel_state = channel.state.expect("channel");
    assert_eq!(channel_state.epoch, 2);
    assert!(!channel_state.members.contains(&removed));
    assert_eq!(
        channel_state.group_id,
        bytes32(&value["channel"]["group_id"], "channel id")
    );
    assert_eq!(
        channel_state.mailbox,
        bytes32(&value["channel"]["mailbox"], "channel mailbox")
    );
    let delivery = &value["channel"]["delivery"];
    let note = bytes(&delivery["handshake_note"], "channel");
    let session = accept_pq_handshake(&note, &seeds["member_a"]).unwrap();
    let opened = open_group_key_delivery(&bytes(&delivery["note"], "channel"), &session).unwrap();
    assert_eq!(
        opened.group_key,
        bytes32(&value["channel"]["key"], "channel key")
    );
    assert_eq!(opened.epoch, 2);
    let channel_remove = channel.accepted.last().unwrap();
    assert!(delivery_authorized(
        &channel.accepted,
        &channel_remove.tx_id,
        &owner,
        &addresses["member_a"],
        2
    ));
    assert!(!delivery_authorized(
        &channel.accepted,
        &channel_remove.tx_id,
        &owner,
        &removed,
        2
    ));
}
