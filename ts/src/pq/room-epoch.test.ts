/**
 * #81 / CRATE-9 and CRATE-10. The committed epoch vector is the emitter's
 * output, and the batch and key split match the library.
 */
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, test } from 'bun:test';
import { openGroupMessage } from './group.js';
import { acceptPQSession } from './session.js';
import { deriveEncryptionKeys } from '../crypto/keys.js';
import { deriveMLKEMKeyPair } from './kem.js';
import { openGroupKeyDelivery } from './group-admin.js';

const FILE = 'room-epoch-v1.json';
const REGENERATE = `cd ts && bun scripts/emit-room-epoch-vector.ts && cp ../vectors/${FILE} ../rs/vectors/`;

function bytes(hexText: string): Uint8Array {
    return new Uint8Array(Buffer.from(hexText, 'hex'));
}

describe('room epoch vector (CRATE-9, CRATE-10)', () => {
    test('the committed file is exactly what the emitter writes', () => {
        const directory = mkdtempSync(join(tmpdir(), 'room-epoch-'));
        const run = Bun.spawnSync([process.execPath, 'scripts/emit-room-epoch-vector.ts', directory], {
            cwd: new URL('../../', import.meta.url).pathname,
        });
        expect(run.exitCode).toBe(0);
        const committed = readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8');
        if (readFileSync(join(directory, FILE), 'utf8') !== committed) {
            throw new Error(`vectors/${FILE} differs from the TypeScript output; regenerate it with: ${REGENERATE}`);
        }
    });

    test('epoch keys do not open each others messages, and a resumed delivery opens', () => {
        const vector = JSON.parse(readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8')) as {
            accounts: Record<string, { seed: string }>;
            room: { epoch1_key: string; epoch2_key: string };
            handout: { recipients: string[]; landed: string[]; resume_batch: string[]; pending_after_resume: string[] };
            deliveries: Array<{ pass: string; recipient: string; handshake_note: string; note: string }>;
            messages: { epoch1: { note: string }; epoch2: { note: string } };
            channel: { departures: string[]; delivery: { recipient: string; handshake_note: string; note: string } };
        };
        expect(vector.handout.recipients).toHaveLength(17);
        expect(vector.handout.landed).toHaveLength(15);
        expect(vector.handout.resume_batch).toHaveLength(2);
        expect(vector.handout.pending_after_resume).toEqual([]);
        const landed = new Set(vector.handout.landed);
        expect(vector.handout.resume_batch.some((item) => landed.has(item))).toBe(false);
        const owner = bytes(vector.accounts.owner.seed);
        const address = bytes(JSON.parse(readFileSync(new URL('../../../vectors/room-join-v1.json', import.meta.url), 'utf8')).accounts.owner.address);
        expect(() => openGroupMessage(bytes(vector.messages.epoch2.note), bytes(vector.room.epoch1_key), address, [])).toThrow();
        const old = openGroupMessage(bytes(vector.messages.epoch1.note), bytes(vector.room.epoch1_key), address, []);
        expect(new TextDecoder().decode(old.plaintext)).toBe('owner says hello');
        const resume = vector.deliveries.find((item) => item.pass === 'resume');
        expect(resume).toBeDefined();
        const person = vector.accounts[resume!.recipient];
        const keys = deriveEncryptionKeys(bytes(person.seed));
        const mlkem = deriveMLKEMKeyPair(bytes(person.seed));
        const session = acceptPQSession(bytes(resume!.handshake_note), keys, mlkem.encapsKey, mlkem.decapsKey);
        const opened = openGroupKeyDelivery(bytes(resume!.note), session);
        expect(Buffer.from(opened.groupKey).toString('hex')).toBe(vector.room.epoch2_key);
        expect(vector.channel.departures).toHaveLength(1);
        expect(owner.length).toBe(32);
    });
});
