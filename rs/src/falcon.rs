//! Falcon-1024 accounts, addresses, and `pqsig` payment signatures (#69).
//!
//! Key generation and compressed signatures come from the released
//! `algorand-falcon` 0.1.0 crate (Algorand's deterministic Falcon-1024).
//! The phrase-to-seed hash, canonical address salt, and signed-payment
//! encoding follow algosdk 3.7.0: `pq25WordMnemonicToSeed`, `addressFromPQKey`,
//! `addressFromPQSig`, and `Transaction.bytesToSign` (`TX` plus canonical
//! msgpack). This module does not implement Falcon arithmetic.
//!
//! Vectors are the algosdk 3.7.0 files `tests/pq_test_data/pqMnemonic.json`,
//! `pqPayment.json`, and `pqRekeyedPayment.json`, copied unchanged.

use std::sync::OnceLock;

use algorand_falcon::det1024::{self, PrivateKey, PublicKey, PUBLIC_KEY_SIZE};
use num_bigint::BigUint;
use sha2::{Digest, Sha512_256};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};
use zeroize::Zeroizing;

use crate::keys::derive_keys_from_seed;
use crate::mnemonic::{algorand_address, decode_algorand_address, mnemonic_to_entropy};
use crate::types::{AlgoChatError, Result};

/// Two-byte scheme id for Falcon-1024. algosdk `FALCON_1024_SCHEME` (`f1`).
pub const FALCON_1024_SCHEME: &[u8] = b"f1";

const PQ_KEY_PREFIX: &[u8] = b"PQK";
const PQ_ADDRESS_PREFIX: &[u8] = b"PQA";
const TX_PREFIX: &[u8] = b"TX";

/// Address and the canonical salt algosdk stores in `pqsig.slt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FalconAddress {
    pub address: String,
    pub salt: u8,
}

/// A Falcon-1024 account.
///
/// `from_mnemonic` is a native account: the sending address is the Falcon
/// address, and the X25519 keys are the same keys the Ed25519 account derives
/// from the phrase entropy. `rekeyed` keeps those encryption keys and reports
/// `sending_address` as the existing account the Falcon key authorizes.
/// `Debug` prints no secret.
pub struct FalconAccount {
    auth_address: String,
    sending_address: String,
    salt: u8,
    public_key: PublicKey,
    private_key: PrivateKey,
    encryption: Option<(StaticSecret, X25519Public)>,
}

impl std::fmt::Debug for FalconAccount {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FalconAccount")
            .field("auth_address", &self.auth_address)
            .field("sending_address", &self.sending_address)
            .field("salt", &self.salt)
            .finish_non_exhaustive()
    }
}

/// One payment, encoded with algosdk's omit-empty canonical msgpack.
///
/// Zero amounts, empty notes, and zero addresses are left out of the encoding.
/// A zero `pqsig` salt is likewise omitted, because algosdk treats 0 as the
/// default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FalconPayment {
    pub sender: [u8; 32],
    pub fee: u64,
    pub first_valid: u64,
    pub last_valid: u64,
    pub genesis_id: String,
    pub genesis_hash: [u8; 32],
    pub receiver: Option<[u8; 32]>,
    pub amount: u64,
    pub note: Vec<u8>,
    pub close_remainder_to: Option<[u8; 32]>,
    pub lease: Option<[u8; 32]>,
    pub rekey_to: Option<[u8; 32]>,
    pub group: Option<[u8; 32]>,
}

/// Fields Raven's sender check reads off an indexer payment.
pub struct FalconSenderCheck<'a> {
    /// Canonical msgpack of the payment, without the `TX` prefix.
    pub txn_msgpack: &'a [u8],
    pub txid: &'a str,
    pub sender: &'a str,
    /// Indexer `auth-addr`. Set only when the sender is rekeyed to another key.
    pub auth_addr: Option<&'a str>,
    pub scheme: &'a [u8],
    pub salt: u8,
    pub public_key: &'a [u8],
    pub signature: &'a [u8],
    /// Auth address confirmed outside this indexer record. Ignored when the
    /// sender is not rekeyed.
    pub confirmed_auth: Option<&'a str>,
}

/// SHA-512/256(`PQK` || `f1` || mnemonic entropy). algosdk's 32-byte Falcon seed.
///
/// # Errors
///
/// Returns [`AlgoChatError::InvalidMnemonic`] when `phrase` is not a 25-word
/// Algorand phrase. The error does not contain the phrase.
pub fn falcon_seed_from_mnemonic(phrase: &str) -> Result<[u8; 32]> {
    let entropy = mnemonic_to_entropy(phrase)?;
    Ok(pq_seed(entropy.as_ref()))
}

fn pq_seed(entropy: &[u8]) -> [u8; 32] {
    let mut preimage =
        Vec::with_capacity(PQ_KEY_PREFIX.len() + FALCON_1024_SCHEME.len() + entropy.len());
    preimage.extend_from_slice(PQ_KEY_PREFIX);
    preimage.extend_from_slice(FALCON_1024_SCHEME);
    preimage.extend_from_slice(entropy);
    let digest = Sha512_256::digest(&preimage);
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&digest);
    seed
}

/// Canonical Falcon (or other 2-byte scheme) address and salt.
///
/// The salt is the lowest byte for which SHA-512/256(`PQA` || scheme || salt ||
/// key) is not an Edwards25519 point. algosdk `addressFromPQKey`.
///
/// # Errors
///
/// Returns [`AlgoChatError::InvalidPublicKey`] when `scheme` is not 2 bytes,
/// or when every salt collides with the curve.
pub fn address_from_pq_key(scheme: &[u8], public_key: &[u8]) -> Result<FalconAddress> {
    if scheme.len() != 2 {
        return Err(AlgoChatError::InvalidPublicKey(format!(
            "invalid PQ scheme length: expected 2 bytes, got {}",
            scheme.len()
        )));
    }
    for salt in 0u8..=255 {
        let mut preimage =
            Vec::with_capacity(PQ_ADDRESS_PREFIX.len() + scheme.len() + 1 + public_key.len());
        preimage.extend_from_slice(PQ_ADDRESS_PREFIX);
        preimage.extend_from_slice(scheme);
        preimage.push(salt);
        preimage.extend_from_slice(public_key);
        let digest = Sha512_256::digest(&preimage);
        let mut address_bytes = [0u8; 32];
        address_bytes.copy_from_slice(&digest);
        if !could_be_curve_point(&address_bytes) {
            return Ok(FalconAddress {
                address: algorand_address(&address_bytes),
                salt,
            });
        }
    }
    Err(AlgoChatError::InvalidPublicKey(
        "no canonical salt exists for this PQ public key and scheme".into(),
    ))
}

/// Address a `pqsig` authorizes. Rejects any salt other than the canonical one.
///
/// # Errors
///
/// Returns [`AlgoChatError::InvalidSignature`] when `salt` is not canonical.
/// Returns [`AlgoChatError::InvalidPublicKey`] when `scheme` is not 2 bytes.
pub fn address_from_pq_sig(scheme: &[u8], public_key: &[u8], salt: u8) -> Result<String> {
    let derived = address_from_pq_key(scheme, public_key)?;
    if derived.salt != salt {
        return Err(AlgoChatError::InvalidSignature(format!(
            "noncanonical salt: expected {}, got {salt}",
            derived.salt
        )));
    }
    Ok(derived.address)
}

/// `TX` || canonical payment msgpack. This is the Falcon message.
pub fn bytes_to_sign(txn_msgpack: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(TX_PREFIX.len() + txn_msgpack.len());
    message.extend_from_slice(TX_PREFIX);
    message.extend_from_slice(txn_msgpack);
    message
}

/// Algorand transaction id: unpadded base32 of SHA-512/256 of [`bytes_to_sign`].
pub fn payment_txid(txn_msgpack: &[u8]) -> String {
    let digest = Sha512_256::digest(bytes_to_sign(txn_msgpack));
    data_encoding::BASE32_NOPAD.encode(&digest)
}

/// Canonical msgpack of `payment`, omitting default fields the way algosdk does.
pub fn encode_falcon_payment(payment: &FalconPayment) -> Vec<u8> {
    encode_map(payment_fields(payment))
}

impl FalconAccount {
    /// Generates the account whose seed is `seed`.
    ///
    /// The seed is the 32-byte value [`falcon_seed_from_mnemonic`] returns, or
    /// the raw seed a released vector names. It is not mnemonic entropy.
    ///
    /// # Errors
    ///
    /// Returns [`AlgoChatError::KeyDerivationFailed`] when Falcon key generation fails.
    pub fn from_seed(seed: &[u8]) -> Result<Self> {
        let (public_key, private_key) = det1024::generate_key(seed).map_err(|error| {
            AlgoChatError::KeyDerivationFailed(format!("falcon keygen failed: {error}"))
        })?;
        let derived = address_from_pq_key(FALCON_1024_SCHEME, public_key.as_ref())?;
        Ok(Self {
            auth_address: derived.address.clone(),
            sending_address: derived.address,
            salt: derived.salt,
            public_key,
            private_key,
            encryption: None,
        })
    }

    /// Native Falcon account for `phrase`.
    ///
    /// Encryption keys match [`crate::restore_ed25519_account`] for the same phrase.
    ///
    /// # Errors
    ///
    /// Returns [`AlgoChatError::InvalidMnemonic`] for a bad phrase, or
    /// [`AlgoChatError::KeyDerivationFailed`] when Falcon key generation fails.
    pub fn from_mnemonic(phrase: &str) -> Result<Self> {
        let entropy = mnemonic_to_entropy(phrase)?;
        let seed = Zeroizing::new(pq_seed(entropy.as_ref()));
        let mut account = Self::from_seed(seed.as_ref())?;
        let (secret, public) = derive_keys_from_seed(entropy.as_ref())?;
        account.encryption = Some((secret, public));
        Ok(account)
    }

    /// Falcon authorizer for an existing address, from the same phrase.
    ///
    /// `sending_address` is the account that was rekeyed. The Falcon address
    /// stays [`Self::auth_address`]. Encryption keys still come from the phrase.
    ///
    /// # Errors
    ///
    /// Returns an error from [`Self::from_mnemonic`], or
    /// [`AlgoChatError::InvalidPublicKey`] when `sending_address` is not a
    /// checksummed Algorand address.
    pub fn rekeyed(phrase: &str, sending_address: &str) -> Result<Self> {
        let sending = algorand_address(&decode_algorand_address(sending_address)?);
        let mut account = Self::from_mnemonic(phrase)?;
        account.sending_address = sending;
        Ok(account)
    }

    /// The address derived from this Falcon public key.
    pub fn auth_address(&self) -> &str {
        &self.auth_address
    }

    /// The address this account sends from. Equals [`Self::auth_address`] unless rekeyed.
    pub fn sending_address(&self) -> &str {
        &self.sending_address
    }

    /// Canonical `pqsig` salt.
    pub fn salt(&self) -> u8 {
        self.salt
    }

    /// Falcon-1024 public key, 1793 bytes.
    pub fn public_key(&self) -> &[u8] {
        self.public_key.as_ref()
    }

    /// X25519 public key from the phrase entropy. `None` for [`Self::from_seed`].
    pub fn encryption_public_key(&self) -> Option<[u8; 32]> {
        self.encryption
            .as_ref()
            .map(|(_, public)| *public.as_bytes())
    }

    /// Compressed Falcon signature over `message`.
    ///
    /// # Errors
    ///
    /// Returns [`AlgoChatError::InvalidSignature`] when the library rejects the key.
    pub fn sign_compressed(&self, message: &[u8]) -> Result<Vec<u8>> {
        let signature = self.private_key.sign_compressed(message).map_err(|error| {
            AlgoChatError::InvalidSignature(format!("falcon sign failed: {error}"))
        })?;
        Ok(signature.as_ref().to_vec())
    }

    /// Canonical signed payment bytes (`pqsig`, and `sgnr` when the sender is not this key).
    ///
    /// # Errors
    ///
    /// Returns [`AlgoChatError::InvalidSignature`] when signing fails.
    pub fn sign_payment(&self, payment: &FalconPayment) -> Result<Vec<u8>> {
        let txn = encode_falcon_payment(payment);
        let signature = self.sign_compressed(&bytes_to_sign(&txn))?;
        let auth = decode_algorand_address(&self.auth_address)?;
        let sgnr = if payment.sender != auth {
            Some(auth)
        } else {
            None
        };
        Ok(encode_signed(
            &txn_fields_owned(payment),
            self.public_key.as_ref(),
            self.salt,
            &signature,
            sgnr,
        ))
    }
}

/// Whether `signature` is a compressed Falcon-1024 signature of `message` under `public_key`.
pub fn verify_falcon_compressed(public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    if public_key.len() != PUBLIC_KEY_SIZE || signature.is_empty() {
        return false;
    }
    let mut key = PublicKey::default();
    key.0.copy_from_slice(public_key);
    key.verify(signature, message).is_ok()
}

/// Independent `pqsig` check of one rebuilt payment.
///
/// The transaction id must be SHA-512/256 of the exact `TX` || msgpack bytes.
/// The address derived from the scheme, salt, and public key must be the
/// sender, or the confirmed auth address when the indexer says the account is
/// rekeyed. A noncanonical salt, a wrong auth address, or a compressed
/// signature that does not verify returns `false`.
pub fn check_falcon_sender(check: &FalconSenderCheck<'_>) -> bool {
    if payment_txid(check.txn_msgpack) != check.txid {
        return false;
    }
    if check.scheme != FALCON_1024_SCHEME {
        return false;
    }
    let Ok(derived) = address_from_pq_sig(check.scheme, check.public_key, check.salt) else {
        return false;
    };
    let rekeyed = matches!(check.auth_addr, Some(auth) if auth != check.sender && !auth.is_empty());
    if rekeyed && check.confirmed_auth != check.auth_addr {
        return false;
    }
    let allowed = if rekeyed {
        check.auth_addr.unwrap_or("")
    } else {
        check.sender
    };
    if derived != allowed {
        return false;
    }
    verify_falcon_compressed(
        check.public_key,
        check.signature,
        &bytes_to_sign(check.txn_msgpack),
    )
}

fn txn_fields_owned(payment: &FalconPayment) -> Vec<(&'static str, Pack)> {
    payment_fields(payment)
}

fn payment_fields(payment: &FalconPayment) -> Vec<(&'static str, Pack)> {
    let mut fields = vec![
        ("fee", Pack::Uint(payment.fee)),
        ("fv", Pack::Uint(payment.first_valid)),
        ("gen", Pack::Text(payment.genesis_id.clone())),
        ("lv", Pack::Uint(payment.last_valid)),
        ("type", Pack::Text("pay".into())),
    ];
    if payment.genesis_hash != [0; 32] {
        fields.push(("gh", Pack::Bytes(payment.genesis_hash.to_vec())));
    }
    if payment.sender != [0; 32] {
        fields.push(("snd", Pack::Bytes(payment.sender.to_vec())));
    }
    if payment.amount != 0 {
        fields.push(("amt", Pack::Uint(payment.amount)));
    }
    if !payment.note.is_empty() {
        fields.push(("note", Pack::Bytes(payment.note.clone())));
    }
    push_address(&mut fields, "rcv", payment.receiver);
    push_address(&mut fields, "close", payment.close_remainder_to);
    push_address(&mut fields, "lx", payment.lease);
    push_address(&mut fields, "rekey", payment.rekey_to);
    push_address(&mut fields, "grp", payment.group);
    fields
}

fn push_address(
    fields: &mut Vec<(&'static str, Pack)>,
    name: &'static str,
    value: Option<[u8; 32]>,
) {
    if let Some(bytes) = value {
        if bytes != [0; 32] {
            fields.push((name, Pack::Bytes(bytes.to_vec())));
        }
    }
}

fn encode_signed(
    txn_fields: &[(&'static str, Pack)],
    public_key: &[u8],
    salt: u8,
    signature: &[u8],
    sgnr: Option<[u8; 32]>,
) -> Vec<u8> {
    let pqsig = vec![
        ("pk", Pack::Bytes(public_key.to_vec())),
        ("sch", Pack::Bytes(FALCON_1024_SCHEME.to_vec())),
        ("sig", Pack::Bytes(signature.to_vec())),
        ("slt", Pack::Uint(u64::from(salt))),
    ];
    let mut signed = vec![
        ("pqsig", Pack::Map(pqsig)),
        ("txn", Pack::Map(txn_fields.to_vec())),
    ];
    if let Some(auth) = sgnr {
        signed.push(("sgnr", Pack::Bytes(auth.to_vec())));
    }
    encode_map(signed)
}

#[derive(Clone)]
enum Pack {
    Uint(u64),
    Text(String),
    Bytes(Vec<u8>),
    Map(Vec<(&'static str, Pack)>),
}

impl Pack {
    fn is_default(&self) -> bool {
        match self {
            Pack::Uint(value) => *value == 0,
            Pack::Text(value) => value.is_empty(),
            Pack::Bytes(value) => value.is_empty(),
            Pack::Map(entries) => entries.iter().all(|(_, value)| value.is_default()),
        }
    }
}

fn encode_map(fields: Vec<(&'static str, Pack)>) -> Vec<u8> {
    let mut out = Vec::new();
    write_map(&mut out, &fields);
    out
}

fn write_map(out: &mut Vec<u8>, fields: &[(&'static str, Pack)]) {
    let mut kept: Vec<(&str, &Pack)> = fields
        .iter()
        .filter(|(_, value)| !value.is_default())
        .map(|(key, value)| (*key, value))
        .collect();
    kept.sort_by(|left, right| left.0.cmp(right.0));
    write_map_len(out, kept.len());
    for (key, value) in kept {
        write_str(out, key);
        write_pack(out, value);
    }
}

fn write_pack(out: &mut Vec<u8>, value: &Pack) {
    match value {
        Pack::Uint(number) => write_uint(out, *number),
        Pack::Text(text) => write_str(out, text),
        Pack::Bytes(bytes) => write_bin(out, bytes),
        Pack::Map(entries) => write_map(out, entries),
    }
}

fn write_map_len(out: &mut Vec<u8>, len: usize) {
    if len < 16 {
        out.push(0x80 | u8::try_from(len).expect("fixmap length"));
    } else {
        out.push(0xde);
        out.extend_from_slice(&u16::try_from(len).expect("map16 length").to_be_bytes());
    }
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    if bytes.len() < 32 {
        out.push(0xa0 | u8::try_from(bytes.len()).expect("fixstr length"));
    } else {
        out.push(0xd9);
        out.push(u8::try_from(bytes.len()).expect("str8 length"));
    }
    out.extend_from_slice(bytes);
}

fn write_bin(out: &mut Vec<u8>, bytes: &[u8]) {
    if bytes.len() <= 0xff {
        out.push(0xc4);
        out.push(u8::try_from(bytes.len()).expect("bin8 length"));
    } else {
        out.push(0xc5);
        out.extend_from_slice(
            &u16::try_from(bytes.len())
                .expect("bin16 length")
                .to_be_bytes(),
        );
    }
    out.extend_from_slice(bytes);
}

fn write_uint(out: &mut Vec<u8>, number: u64) {
    if number <= 0x7f {
        out.push(u8::try_from(number).expect("fixint"));
    } else if number <= 0xff {
        out.push(0xcc);
        out.push(u8::try_from(number).expect("uint8"));
    } else if number <= 0xffff {
        out.push(0xcd);
        out.extend_from_slice(&u16::try_from(number).expect("uint16").to_be_bytes());
    } else if number <= 0xffff_ffff {
        out.push(0xce);
        out.extend_from_slice(&u32::try_from(number).expect("uint32").to_be_bytes());
    } else {
        out.push(0xcf);
        out.extend_from_slice(&number.to_be_bytes());
    }
}

struct Curve {
    p: BigUint,
    d: BigUint,
    i: BigUint,
}

fn curve() -> &'static Curve {
    static CURVE: OnceLock<Curve> = OnceLock::new();
    CURVE.get_or_init(|| {
        let one = BigUint::from(1u32);
        let p = (BigUint::from(1u32) << 255) - BigUint::from(19u32);
        let inv = BigUint::from(121666u32).modpow(&(&p - BigUint::from(2u32)), &p);
        let residue = (BigUint::from(121665u32) * inv) % &p;
        let d = if residue == BigUint::from(0u32) {
            BigUint::from(0u32)
        } else {
            &p - residue
        };
        let i = BigUint::from(2u32).modpow(&((&p - &one) / 4u32), &p);
        Curve { p, d, i }
    })
}

/// algosdk `couldBeCurvePoint`: an over-approximation of an Edwards25519 decode.
fn could_be_curve_point(key: &[u8; 32]) -> bool {
    let mut bytes = *key;
    bytes[31] &= 0x7f;
    let y = BigUint::from_bytes_le(&bytes);
    has_valid_x(&y, curve())
}

fn has_valid_x(y: &BigUint, curve: &Curve) -> bool {
    let p = &curve.p;
    let one = BigUint::from(1u32);
    let yr = y % p;
    let y2 = (&yr * &yr) % p;
    let u = (y2.clone() + p - &one) % p;
    let v = (&curve.d * &y2 + &one) % p;
    if v == BigUint::from(0u32) {
        return false;
    }
    let v_inv = v.modpow(&(p - BigUint::from(2u32)), p);
    let x2 = (&u * &v_inv) % p;
    let x1 = x2.modpow(&((p + BigUint::from(3u32)) / 8u32), p);
    if (&x1 * &x1) % p == x2 {
        return true;
    }
    let x1b = (&x1 * &curve.i) % p;
    (&x1b * &x1b) % p == x2
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    #[test]
    fn an_ed25519_public_key_is_a_curve_point() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        assert!(could_be_curve_point(&key.verifying_key().to_bytes()));
    }

    #[test]
    fn scheme_length_is_rejected() {
        let error = address_from_pq_key(b"f", &[0xab, 0xcd]).unwrap_err();
        assert!(error.to_string().contains("scheme length"), "{error}");
    }
}
