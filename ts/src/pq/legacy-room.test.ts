/**
 * #82 / CRATE-11. Legacy membership actions 1 to 4 and a known-key message,
 * with no administration chain.
 */
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, test } from 'bun:test';
import { openGroupMembership, openGroupMessage } from './group.js';
import type { PQSession } from './types.js';

const FILE = 'legacy-room-v1.json';
const REGENERATE = `cd ts && bun scripts/emit-legacy-room-vector.ts && cp ../vectors/${FILE} ../rs/vectors/`;

function bytes(hexText: string): Uint8Array {
    return new Uint8Array(Buffer.from(hexText, 'hex'));
}

describe('legacy room vector (CRATE-11)', () => {
    test('the committed file is exactly what the emitter writes', () => {
        const directory = mkdtempSync(join(tmpdir(), 'legacy-room-'));
        const run = Bun.spawnSync([process.execPath, 'scripts/emit-legacy-room-vector.ts', directory], {
            cwd: new URL('../../', import.meta.url).pathname,
        });
        expect(run.exitCode).toBe(0);
        const committed = readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8');
        if (readFileSync(join(directory, FILE), 'utf8') !== committed) {
            throw new Error(`vectors/${FILE} differs from the TypeScript output; regenerate it with: ${REGENERATE}`);
        }
    });

    test('actions 1 to 4 open, action 1 matches group-v1, and a repeated counter is rejected', () => {
        const vector = JSON.parse(readFileSync(new URL(`../../../vectors/${FILE}`, import.meta.url), 'utf8')) as {
            session_key: string;
            sender_x25519: string;
            handshake_id: string;
            known_key: string;
            sender_address: string;
            memberships: Array<{ action: number; epoch: number; note: string }>;
            messages: Array<{ counter: number; plaintext: string; note: string }>;
        };
        const frozen = JSON.parse(readFileSync(new URL('../../../vectors/group-v1.json', import.meta.url), 'utf8')) as {
            membership_note: string;
        };
        const session: PQSession = {
            sessionKey: bytes(vector.session_key),
            senderPublicKey: bytes(vector.sender_x25519),
            recipientPublicKey: new Uint8Array(32),
            handshakeId: bytes(vector.handshake_id),
        };
        expect(vector.memberships.map((item) => item.action)).toEqual([1, 2, 3, 4]);
        expect(vector.memberships[0]?.note).toBe(frozen.membership_note);
        for (const item of vector.memberships) {
            const opened = openGroupMembership(bytes(item.note), session);
            expect(opened.action).toBe(item.action);
            expect(opened.epoch).toBe(item.epoch);
            expect(bytes(item.note)).toHaveLength(195);
        }
        const sender = bytes(vector.sender_address);
        const key = bytes(vector.known_key);
        const seen: Array<{ epoch: number; counter: number }> = [];
        for (const message of vector.messages) {
            const opened = openGroupMessage(bytes(message.note), key, sender, seen);
            expect(new TextDecoder().decode(opened.plaintext)).toBe(message.plaintext);
            seen.push({ epoch: opened.epoch, counter: opened.counter });
            expect(() => openGroupMessage(bytes(message.note), key, sender, seen)).toThrow(/repeated/i);
        }
    });
});
