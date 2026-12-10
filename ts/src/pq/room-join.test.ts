/**
 * #80 / CRATE-8. The committed room vector is exactly what the emitter writes,
 * and a member can open the key delivery and the room messages.
 */
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, test } from 'bun:test';
import { ed25519 } from '@noble/curves/ed25519';
import { sha256 } from '@noble/hashes/sha256';
import { deriveEncryptionKeys } from '../crypto/keys.js';
import { deriveMLKEMKeyPair } from './kem.js';
import { acceptPQSession } from './session.js';
import { openGroupMessage } from './group.js';
import {
    deliveryAuthorized,
    openGroupKeyDelivery,
    reduceAdmin,
    senderMayPost,
} from './group-admin.js';

const FILE = 'room-join-v1.json';
const REGENERATE = `cd ts && bun scripts/emit-room-join-vector.ts && cp ../vectors/${FILE} ../rs/vectors/`;

interface Account {
    seed: string;
    address: string;
    x25519_public: string;
    encaps_key: string;
}

interface RoomVector {
    generated_by: string;
    accounts: Record<string, Account>;
    room: { group_id: string; mailbox: string; group_key: string; name: string; epoch: number };
    records: Array<{ name: string; sender: string; tx_id: string; round: number; offset: number; note: string }>;
    handshakes: Array<{ name: string; sender: string; recipient: string; note: string; handshake_id: string; session_key: string }>;
    deliveries: Array<{ recipient: string; handshake: string; admin: string; note: string; epoch: number }>;
    messages: Array<{ sender: string; epoch: number; counter: number; plaintext: string; note: string; show: boolean }>;
}

function bytes(hexText: string): Uint8Array {
    return new Uint8Array(Buffer.from(hexText, 'hex'));
}

function hex(value: Uint8Array): string {
    return Buffer.from(value).toString('hex');
}

function load(): RoomVector {
    return JSON.parse(readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8')) as RoomVector;
}

describe('room join vector (CRATE-8)', () => {
    test('the committed file is exactly what the emitter writes', () => {
        const directory = mkdtempSync(join(tmpdir(), 'room-join-'));
        const run = Bun.spawnSync([process.execPath, 'scripts/emit-room-join-vector.ts', directory], {
            cwd: new URL('../../', import.meta.url).pathname,
        });
        expect(run.exitCode).toBe(0);
        const committed = readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8');
        if (readFileSync(join(directory, FILE), 'utf8') !== committed) {
            throw new Error(`vectors/${FILE} differs from the TypeScript output; regenerate it with: ${REGENERATE}`);
        }
    });

    test('each member opens the delivery and the shown messages, and the outsider is ignored', () => {
        const vector = load();
        expect(vector.generated_by).toBe('ts/scripts/emit-room-join-vector.ts');
        for (const [name, account] of Object.entries(vector.accounts)) {
            const seed = bytes(account.seed);
            expect(hex(ed25519.getPublicKey(seed))).toBe(account.address);
            expect(hex(deriveEncryptionKeys(seed).publicKey)).toBe(account.x25519_public);
            expect(hex(deriveMLKEMKeyPair(seed).encapsKey)).toBe(account.encaps_key);
            expect(name.length).toBeGreaterThan(0);
        }
        const reduced = reduceAdmin(vector.records.map((record) => ({
            note: bytes(record.note),
            sender: bytes(vector.accounts[record.sender].address),
            txId: bytes(record.tx_id),
            round: record.round,
            offset: record.offset,
        })));
        expect(reduced.rejected).toEqual([]);
        expect(reduced.state?.epoch).toBe(vector.room.epoch);
        expect(reduced.state?.members).toHaveLength(3);

        for (const delivery of vector.deliveries) {
            const handshake = vector.handshakes.find((item) => item.name === delivery.handshake);
            expect(handshake).toBeDefined();
            const person = vector.accounts[delivery.recipient];
            const keys = deriveEncryptionKeys(bytes(person.seed));
            const mlkem = deriveMLKEMKeyPair(bytes(person.seed));
            const note = bytes(handshake!.note);
            expect(hex(sha256(note))).toBe(handshake!.handshake_id);
            const session = acceptPQSession(note, keys, mlkem.encapsKey, mlkem.decapsKey);
            expect(hex(session.sessionKey)).toBe(handshake!.session_key);
            const opened = openGroupKeyDelivery(bytes(delivery.note), session);
            expect(hex(opened.groupKey)).toBe(vector.room.group_key);
            const admin = vector.records.find((item) => item.name === delivery.admin);
            expect(deliveryAuthorized(
                reduced.accepted,
                bytes(admin!.tx_id),
                bytes(vector.accounts.owner.address),
                bytes(person.address),
                delivery.epoch,
            )).toBe(true);
            expect(deliveryAuthorized(
                reduced.accepted,
                bytes(admin!.tx_id),
                bytes(vector.accounts.owner.address),
                bytes(vector.accounts.outsider.address),
                delivery.epoch,
            )).toBe(false);
        }

        const seen = new Map<string, Array<{ epoch: number; counter: number }>>();
        for (const message of vector.messages) {
            const sender = bytes(vector.accounts[message.sender].address);
            expect(senderMayPost(reduced.state!, sender, message.epoch)).toBe(message.show);
            if (!message.show) continue;
            const prior = seen.get(message.sender) ?? [];
            const opened = openGroupMessage(bytes(message.note), bytes(vector.room.group_key), sender, prior);
            expect(new TextDecoder().decode(opened.plaintext)).toBe(message.plaintext);
            const withThis = [...prior, { epoch: message.epoch, counter: message.counter }];
            expect(() => openGroupMessage(bytes(message.note), bytes(vector.room.group_key), sender, withThis)).toThrow(/repeated/i);
            seen.set(message.sender, withThis);
        }
    });
});
