//! #69: Falcon-1024 accounts against algosdk 3.7.0's released vectors.
//!
//! `vectors/pq-mnemonic.json`, `vectors/pq-payment.json`, and
//! `vectors/pq-rekeyed-payment.json` are byte copies of
//! `tests/pq_test_data/` in algorand/js-algorand-sdk tag v3.7.0
//! (`f2f2b022b4c334d4df8ae25307fe7adf740dfa35`). The payment key is the
//! 32-byte seed `0..31` from algokit-polytest `generatePQSigner`
//! (`crypto.FalconSeedSize` is 32). The mnemonic is the all-zero key's
//! published phrase in that file. Nothing here is a live account.

use algochat::{
    address_from_pq_key, address_from_pq_sig, bytes_to_sign, check_falcon_sender,
    decode_algorand_address, encode_falcon_payment, falcon_seed_from_mnemonic, payment_txid,
    restore_ed25519_account, verify_falcon_compressed, FalconAccount, FalconPayment,
    FalconSenderCheck, FALCON_1024_SCHEME,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::Value;

fn vector(name: &str) -> Value {
    let path = format!("{}/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn b64(value: &Value) -> Vec<u8> {
    STANDARD
        .decode(value.as_str().expect("base64 string"))
        .expect("base64")
}

/// algokit-polytest `generatePQSigner`: FalconSeed[i] = byte(i), 32 bytes.
fn payment_seed() -> [u8; 32] {
    let mut seed = [0u8; 32];
    for (index, byte) in seed.iter_mut().enumerate() {
        *byte = u8::try_from(index).expect("seed index");
    }
    seed
}

fn payment_from(txn: &Value) -> FalconPayment {
    FalconPayment {
        sender: decode_algorand_address(txn["snd"].as_str().unwrap()).unwrap(),
        fee: txn["fee"].as_u64().unwrap(),
        first_valid: txn["fv"].as_u64().unwrap(),
        last_valid: txn["lv"].as_u64().unwrap(),
        genesis_id: txn["gen"].as_str().unwrap().to_string(),
        genesis_hash: b64(&txn["gh"]).as_slice().try_into().unwrap(),
        ..FalconPayment::default()
    }
}

struct OwnedPq {
    scheme: Vec<u8>,
    public_key: Vec<u8>,
    signature: Vec<u8>,
    salt: u8,
}

fn owned_pq(pqsig: &Value) -> OwnedPq {
    OwnedPq {
        scheme: b64(&pqsig["sch"]),
        public_key: b64(&pqsig["pk"]),
        signature: b64(&pqsig["sig"]),
        salt: u8::try_from(pqsig["slt"].as_u64().unwrap()).unwrap(),
    }
}

fn check<'a>(
    txn: &'a [u8],
    txid: &'a str,
    sender: &'a str,
    auth_addr: Option<&'a str>,
    pq: &'a OwnedPq,
    confirmed_auth: Option<&'a str>,
) -> FalconSenderCheck<'a> {
    FalconSenderCheck {
        txn_msgpack: txn,
        txid,
        sender,
        auth_addr,
        scheme: &pq.scheme,
        salt: pq.salt,
        public_key: &pq.public_key,
        signature: &pq.signature,
        confirmed_auth,
    }
}

#[test]
fn phrase_matches_the_released_mnemonic_vector() {
    let vector = vector("pq-mnemonic.json");
    let phrase = vector["mnemonic"].as_str().unwrap();
    let seed = falcon_seed_from_mnemonic(phrase).unwrap();
    assert_eq!(seed.as_slice(), b64(&vector["seed"]));

    let account = FalconAccount::from_mnemonic(phrase).unwrap();
    assert_eq!(account.public_key(), b64(&vector["publicKey"]));
    assert_eq!(account.auth_address(), vector["address"].as_str().unwrap());
    assert_eq!(account.sending_address(), account.auth_address());
    let derived = address_from_pq_key(FALCON_1024_SCHEME, account.public_key()).unwrap();
    assert_eq!(derived.address, account.auth_address());
    assert_eq!(derived.salt, account.salt());
    assert_eq!(
        address_from_pq_sig(FALCON_1024_SCHEME, account.public_key(), account.salt()).unwrap(),
        account.auth_address()
    );

    let ed25519 = restore_ed25519_account(phrase).unwrap();
    assert_ne!(ed25519.address(), account.auth_address());
    assert_eq!(
        account.encryption_public_key().unwrap(),
        *ed25519.encryption_public_key().as_bytes()
    );

    let everyday = ed25519.address().to_string();
    let rekeyed = FalconAccount::rekeyed(phrase, &everyday).unwrap();
    assert_eq!(rekeyed.sending_address(), everyday);
    assert_eq!(rekeyed.auth_address(), account.auth_address());
    assert_eq!(rekeyed.public_key(), account.public_key());
    assert_eq!(
        rekeyed.encryption_public_key().unwrap(),
        account.encryption_public_key().unwrap()
    );
}

#[test]
fn native_payment_matches_the_released_signed_bytes() {
    let vector = vector("pq-payment.json");
    let account = FalconAccount::from_seed(&payment_seed()).unwrap();
    let public_key = b64(&vector["signer"]["pqSigner"]["pk"]);
    assert_eq!(account.public_key(), public_key);
    assert_eq!(account.public_key(), b64(&vector["stxn"]["pqsig"]["pk"]));
    assert_eq!(
        account.auth_address(),
        vector["stxn"]["txn"]["snd"].as_str().unwrap()
    );
    assert_eq!(
        u64::from(account.salt()),
        vector["stxn"]["pqsig"]["slt"].as_u64().unwrap()
    );
    assert_eq!(vector["stxn"]["txn"]["type"], "pay");

    let payment = payment_from(&vector["stxn"]["txn"]);
    let txn = encode_falcon_payment(&payment);
    assert_eq!(txn, b64(&vector["txnBlob"]));
    assert_eq!(payment_txid(&txn), vector["id"].as_str().unwrap());

    let signature = account.sign_compressed(&bytes_to_sign(&txn)).unwrap();
    assert_eq!(signature, b64(&vector["stxn"]["pqsig"]["sig"]));
    assert_eq!(
        account.sign_payment(&payment).unwrap(),
        b64(&vector["stxnBlob"])
    );

    let txid = vector["id"].as_str().unwrap().to_string();
    let sender = vector["stxn"]["txn"]["snd"].as_str().unwrap().to_string();
    let pq = owned_pq(&vector["stxn"]["pqsig"]);
    assert!(check_falcon_sender(&check(
        &txn, &txid, &sender, None, &pq, None
    )));
    let auth = account.auth_address().to_string();
    assert!(check_falcon_sender(&check(
        &txn,
        &txid,
        &sender,
        None,
        &pq,
        Some(&auth)
    )));
}

#[test]
fn rekeyed_payment_matches_the_released_signed_bytes() {
    let vector = vector("pq-rekeyed-payment.json");
    let account = FalconAccount::from_seed(&payment_seed()).unwrap();
    assert_eq!(
        account.public_key(),
        b64(&vector["signer"]["pqSigner"]["pk"])
    );
    let sender = vector["stxn"]["txn"]["snd"].as_str().unwrap();
    assert_ne!(sender, account.auth_address());
    assert_eq!(
        vector["stxn"]["sgnr"].as_str().unwrap(),
        account.auth_address()
    );

    let payment = payment_from(&vector["stxn"]["txn"]);
    let txn = encode_falcon_payment(&payment);
    assert_eq!(txn, b64(&vector["txnBlob"]));
    assert_eq!(payment_txid(&txn), vector["id"].as_str().unwrap());
    assert_eq!(
        account.sign_compressed(&bytes_to_sign(&txn)).unwrap(),
        b64(&vector["stxn"]["pqsig"]["sig"])
    );
    assert_eq!(
        account.sign_payment(&payment).unwrap(),
        b64(&vector["stxnBlob"])
    );

    let txid = vector["id"].as_str().unwrap().to_string();
    let sender = sender.to_string();
    let auth = account.auth_address().to_string();
    let pq = owned_pq(&vector["stxn"]["pqsig"]);
    assert!(check_falcon_sender(&check(
        &txn,
        &txid,
        &sender,
        Some(&auth),
        &pq,
        Some(&auth),
    )));
}

#[test]
fn rejects_bad_signature_salt_and_auth_address() {
    let native = vector("pq-payment.json");
    let rekeyed = vector("pq-rekeyed-payment.json");
    let account = FalconAccount::from_seed(&payment_seed()).unwrap();
    let txn = b64(&native["txnBlob"]);
    let txid = native["id"].as_str().unwrap().to_string();
    let sender = native["stxn"]["txn"]["snd"].as_str().unwrap().to_string();
    let mut pq = owned_pq(&native["stxn"]["pqsig"]);

    let last = pq.signature.len() - 1;
    pq.signature[last] ^= 0x01;
    assert!(!verify_falcon_compressed(
        account.public_key(),
        &pq.signature,
        &bytes_to_sign(&txn)
    ));
    assert!(!check_falcon_sender(&check(
        &txn, &txid, &sender, None, &pq, None
    )));
    pq.signature[last] ^= 0x01;

    let wrong_salt = account.salt().wrapping_add(1);
    let error =
        address_from_pq_sig(FALCON_1024_SCHEME, account.public_key(), wrong_salt).unwrap_err();
    assert!(error.to_string().contains("noncanonical salt"), "{error}");
    pq.salt = wrong_salt;
    assert!(!check_falcon_sender(&check(
        &txn, &txid, &sender, None, &pq, None
    )));

    let rekey_txn = b64(&rekeyed["txnBlob"]);
    let rekey_id = rekeyed["id"].as_str().unwrap().to_string();
    let rekey_sender = rekeyed["stxn"]["txn"]["snd"].as_str().unwrap().to_string();
    let auth = account.auth_address().to_string();
    let rekey_pq = owned_pq(&rekeyed["stxn"]["pqsig"]);
    assert!(!check_falcon_sender(&check(
        &rekey_txn,
        &rekey_id,
        &rekey_sender,
        Some(&auth),
        &rekey_pq,
        Some(&rekey_sender),
    )));
    assert!(!check_falcon_sender(&check(
        &rekey_txn,
        &rekey_id,
        &rekey_sender,
        Some(&auth),
        &rekey_pq,
        None,
    )));

    let mut flipped_txn = txn.clone();
    flipped_txn[10] ^= 0x01;
    pq.salt = account.salt();
    assert!(!check_falcon_sender(&check(
        &flipped_txn,
        &txid,
        &sender,
        None,
        &pq,
        None
    )));
}
