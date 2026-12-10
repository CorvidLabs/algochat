---
module: protocol
version: 1.0.1
status: active
owner: CorvidLabs
files:
  - src/crypto.rs
  - src/envelope.rs
  - src/keys.rs
  - src/pq.rs
  - src/signature.rs
  - src/types.rs
db_tables: []
depends_on: []
---

# Protocol

## Purpose

Defines the standard AlgoChat v1/v2 wire envelope, X25519/HKDF key derivation,
ChaCha20-Poly1305 encryption, signed key announcements, protocol constants, and
typed errors. Version 2 binds header metadata as AEAD associated data while
remaining able to decode version 1 messages.

## Public API

### Exported Functions and Members

| Symbol | Description |
|--------|-------------|
| `derive_keys_from_seed` | Deterministically derives an X25519 keypair from an exact 32-byte seed. |
| `generate_ephemeral_keypair` | Generates a fresh X25519 keypair from the system CSPRNG. |
| `x25519_ecdh` | Produces the 32-byte X25519 shared secret. |
| `encrypt_message` | Encrypts a standard v1 payload using empty AEAD associated data. |
| `encrypt_message_v2` | Encrypts a standard v2 payload while authenticating the 126-byte full header. |
| `decrypt_message` | Decrypts v1 or v2 for sender or recipient and decodes reply JSON when present. |
| `encode` | Serializes a standard envelope with fixed-width header fields. |
| `decode` | Parses a standard v1/v2 envelope of 142 to 4096 bytes. Shorter input is rejected before authentication. |
| `v2_aad` | Reconstructs the canonical full 126-byte v2 standard header. |
| `is_chat_message` | Recognizes supported standard envelope version and protocol bytes at minimum length. |
| `sign_encryption_key` | Signs a 32-byte X25519 public key with Ed25519. |
| `verify_encryption_key` | Verifies an Ed25519 signature using a parsed verifying key. |
| `verify_encryption_key_bytes` | Verifies an Ed25519 signature from raw key bytes. |
| `fingerprint` | Formats the first eight SHA-256 bytes as grouped uppercase hexadecimal. |
| `new` | Constructs decrypted content with text and no reply metadata. |
| `ED25519_SIGNATURE_SIZE` | Public Ed25519 signature width, 64 bytes. |
| `PROTOCOL_VERSION` | Standard legacy envelope version byte 0x01. |
| `PROTOCOL_VERSION_V2` | Standard authenticated-header version byte 0x02. |
| `PROTOCOL_ID` | Standard message protocol discriminator 0x01. |
| `STANDARD_V2_AAD_LEN` | Standard v2 authenticated metadata length, 126 bytes. |
| `PSK_V2_AAD_LEN` | Shared PSK v2 authenticated metadata length, 130 bytes. |
| `HEADER_SIZE` | Standard envelope fixed header length, 126 bytes. |
| `TAG_SIZE` | ChaCha20-Poly1305 authentication tag length, 16 bytes. |
| `ENCRYPTED_SENDER_KEY_SIZE` | Wrapped sender-key field length, 48 bytes. |
| `MAX_NOTE_SIZE` | Algorand note ceiling, 4096 bytes. A 4097-byte note is rejected. |
| `FALCON_FEE_MULTIPLIER` | Falcon-1024 scheme-fee multiplier. The value is 3. |
| `payment_fee` | Ed25519 note fee. The scheme component is one minimum fee. Each byte past 1024 adds one ten-thousandth of the minimum fee, rounded up once. |
| `payment_fee_for_scheme` | Note fee for Ed25519 or Falcon-1024. Falcon-1024 pays `min_fee` times `FALCON_FEE_MULTIPLIER` before the same surcharge. |
| `MAX_PAYLOAD_SIZE` | Largest standard plaintext compatible with a 4096-byte Algorand note, 3954 bytes. |
| `NONCE_SIZE` | ChaCha20-Poly1305 nonce length, 12 bytes. |
| `PUBLIC_KEY_SIZE` | X25519 and Ed25519 public-key length, 32 bytes. |
| `KEY_DERIVATION_SALT` | Stable HKDF salt for account-seed X25519 derivation. |
| `KEY_DERIVATION_INFO` | Stable HKDF info string for X25519 derivation. |
| `ENCRYPTION_INFO_PREFIX` | Domain separator for standard recipient encryption keys. |
| `SENDER_KEY_INFO_PREFIX` | Domain separator for standard sender key wrapping. |
| `SIGNATURE_SIZE` | Shared Ed25519 signature width, 64 bytes. |
| `MINIMUM_PAYMENT` | Minimum Algorand payment amount used for chat transactions. |

### Exported Types

| Type | Description |
|------|-------------|
| `ChatEnvelope` | Standard protocol header fields, encrypted sender key, and ciphertext. |
| `DecryptedContent` | Plaintext plus optional reply transaction and preview. |
| `AlgoChatError` | Typed validation, crypto, storage, blockchain, queue, and protocol failures. |
| `Result` | Crate result alias using `AlgoChatError`. |

### Hybrid ML-KEM session exports

`src/pq.rs` is re-exported at the crate root. It implements the low-level protocol 1.3.0 session path, independently of standard/PSK client orchestration:

| Export | Contract |
|---|---|
| `PqSession` | Public `session_key`, `sender_public`, `recipient_public`, and `handshake_id` arrays; the id is SHA-256 of the handshake note. |
| `MlkemKeys` | Public `encaps_key` bytes and private ML-KEM decapsulation material. |
| `derive_mlkem768` | Derives ML-KEM-768 d/z through the fixed HKDF domains. |
| `derive_hybrid_pq_key` | HKDF-combines X25519 then ML-KEM secrets and binds keys, ciphertext, and recipient encapsulation-key hash. |
| `initiate_pq_handshake` | Takes sender seed and recipient X25519/ML-KEM keys; returns a 2366-byte note and sender session. |
| `accept_pq_handshake` | Reconstructs the recipient session from the note and account seed. |
| `open_pq_handshake_as_sender` | Reopens the sender history copy using the sender seed and its derived ML-KEM secret. |
| `encrypt_pq_message` | Emits version 0x02/id 0x05 data, a 78-byte authenticated header, and at most 4002 plaintext bytes. |
| `decrypt_pq_message` | Checks data/session identity and authenticates before returning UTF-8 plaintext. |
| `PqAnnouncement` | Public `encaps_key` and `verified` fields from ACPQ parsing. |
| `pq_announcement_signing_input` | Returns SHA-256 of `AlgoChat-pq-ek-v1`, version `0x01` and a 1184-byte encapsulation key: the 32 bytes an ACPQ signature signs. Any other key length is an `InvalidPublicKey` error. |
| `encode_pq_announcement` | Takes a 1184-byte encapsulation key and an optional Ed25519 `SigningKey`; returns the 1189-byte unsigned or 1253-byte signed ACPQ note, byte for byte as TypeScript writes it. Any other key length is an `InvalidPublicKey` error. |
| `is_pq_announcement` | Recognizes the ACPQ prefix. |
| `parse_pq_announcement` | Parses exact unsigned/signed ACPQ lengths, returning an unverified unsigned key or verified signed key; invalid signatures return `None`. |

Handshake id 0x04 and data id 0x05 use version 0x02. Protocol 0x03 is room administration, not a handshake id. PQ constants and direct KEM encapsulate/decapsulate operations are private in this port. `pq::tests::parity_fixture` reads the committed `vectors/pq-mlkem768.json`, and `tests/pq_announcement.rs` reproduces every note, the signing input and every parse case of `vectors/pq-announcement-v1.json` (REQ-protocol-12); `live_localnet_note` is conditional evidence, not a required live network run. See the [accuracy ledger](../../../docs/ACCURACY.md).

## Invariants

1. Standard envelopes use protocol ID `0x01`; only versions `0x01` and `0x02` are accepted.
2. V2 encryption authenticates the full 126-byte header, including the encrypted sender-key field; sender-key wrapping uses empty AAD.
3. Standard plaintext may not exceed 3954 bytes, so the encoded note is at most 4096 bytes. The header stays 126 bytes and the tag stays 16 bytes. An 882-byte plaintext still encrypts, and that note is at most 1024 bytes.
4. An Ed25519 note payment fee is one minimum fee plus the consensus surcharge for bytes past 1024. At a minimum fee of 1000 microAlgos, notes of 1024, 2000, and 4096 bytes cost 1000, 1098, and 1308. A Falcon-1024 note pays three minimum fees before that surcharge: 3000, 3001, 3098, and 3308 for 1024, 1025, 2000, and 4096 bytes.
5. Seed, public-key, nonce, signature, and fixed header fields are rejected at incorrect lengths.
6. Sender and recipient can decrypt the same envelope through their corresponding ECDH path.

## Behavioral Examples

### Scenario: V2 header binding

- **Given** a valid v2 envelope
- **When** any authenticated header byte is changed
- **Then** `decrypt_message` fails authentication and returns no plaintext

### Scenario: Maximum note and legacy size

- **Given** a standard plaintext of 3954 bytes, or a legacy plaintext of 882 bytes
- **When** it is encrypted and encoded
- **Then** the 3954-byte plaintext is a 4096-byte note, the 882-byte plaintext is at most 1024 bytes, and one extra byte past 3954 is rejected before a transaction is built

### Scenario: Note fee

- **Given** a minimum fee of 1000 microAlgos and notes of 1024, 2000, and 4096 bytes
- **When** `payment_fee` is applied
- **Then** the Ed25519 fees are 1000, 1098, and 1308 microAlgos, and the Falcon-1024 fees for 1024, 1025, 2000, and 4096 bytes are 3000, 3001, 3098, and 3308

### Scenario: V1 compatibility

- **Given** a valid version `0x01` envelope from an existing implementation
- **When** it is decoded and decrypted
- **Then** empty associated data is used and the legacy plaintext is preserved

## Error Cases

| Condition | Behavior |
|-----------|----------|
| Seed is not 32 bytes | Return `InvalidSeedLength`. |
| Plaintext exceeds 3954 bytes | Return `MessageTooLarge` before a transaction is built. |
| Note passed to `payment_fee` exceeds 4096 bytes | Return `NoteTooLarge`. |
| Envelope is short, malformed, or has an unknown version/protocol | Return a typed envelope/version/protocol error. |
| AEAD tag or authenticated header does not match | Return `DecryptionError`. |
| Signing key, verifying key, or signature has an invalid shape | Return a typed public-key or signature error. |

## Dependencies

### Consumes

| Module | What is used |
|--------|-------------|
| External cryptography crates | X25519, HKDF-SHA256, ChaCha20-Poly1305, Ed25519, SHA-256, and secure randomness. |

### Consumed By

| Module | What is used |
|--------|-------------|
| `client` | Standard message encryption, discovery signatures, and typed errors. |
| `crate` | Re-exports the public protocol API. |
| `cross-vectors` | Checks deterministic known answers, compatibility, and tamper rejection. |

## Change Log

| Date | Author | Change |
|------|--------|--------|
| 2026-07-14 | CorvidLabs | Adopted the existing v1/v2 standard protocol contract into SpecSync 5.0.1. |
| 2026-10-16 | CorvidLabs | Raise the note ceiling to 4096 bytes for protocol revision 1.2.1. Standard plaintext max is 3954. Note fees add the consensus surcharge above 1024 bytes on top of one minimum fee. This is not protocol 1.3. |
| 2026-07-14 | CHG-0001-adopt-specsync-5-0-1-and-trust-1-0-0-governance-for-the-rust-algochat-implementa: Adopt SpecSync 5.0.1 and Trust 1.0.0 governance for the Rust AlgoChat implementation |
| 2026-11-06 | CorvidLabs | #68: `encode_pq_announcement` and `pq_announcement_signing_input` write the ACPQ announcement byte for byte the way TypeScript does, checked against `vectors/pq-announcement-v1.json`. `parse_pq_announcement` results are unchanged. |
| 2026-12-09 | CorvidLabs | #69: Falcon-1024 accounts sign `pqsig` payments. `payment_fee_for_scheme` applies the three-minimum-fee rule. |
