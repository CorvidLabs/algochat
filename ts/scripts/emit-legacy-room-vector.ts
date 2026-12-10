/**
 * Write vectors/legacy-room-v1.json: legacy 0x06 actions 1 to 4 and 0x07
 * messages with no 0x03 chain. Run from ts/:
 * bun scripts/emit-legacy-room-vector.ts [output directory]
 *
 * Action 1 uses the inputs of vectors/group-v1.json, so that note matches.
 * Later nonces come from the conversation script's SHA-256 counter under
 * this file's label. There is no administration record.
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sha256 } from "@noble/hashes/sha256";
import { randomBytes } from "@noble/ciphers/webcrypto";
import {
    GROUP_ACTION,
    openGroupMembership,
    openGroupMessage,
    sealGroupMembership,
    sealGroupMessage,
} from "../src/pq/group.js";
import type { PQSession } from "../src/pq/types.js";

const FILE = "legacy-room-v1.json";
const GENERATED_BY = "ts/scripts/emit-legacy-room-vector.ts";

let streamLabel: string | null = null;
let streamCounter = 0;

function useStream(label: string): void {
    streamLabel = label;
    streamCounter = 0;
}

function fillFromStream(target: Uint8Array): void {
    if (streamLabel === null) throw new Error("random draw outside a vector stream");
    for (let offset = 0; offset < target.length; offset += 32) {
        const block = sha256(new TextEncoder().encode(`${streamLabel}:${streamCounter++}`));
        target.set(block.subarray(0, Math.min(32, target.length - offset)), offset);
    }
}

const webCrypto = globalThis.crypto as { getRandomValues: <T extends ArrayBufferView>(array: T) => T };
webCrypto.getRandomValues = <T extends ArrayBufferView>(array: T): T => {
    fillFromStream(new Uint8Array(array.buffer, array.byteOffset, array.byteLength));
    return array;
};

function hex(value: Uint8Array): string {
    return Buffer.from(value).toString("hex");
}

function fromHex(value: string): Uint8Array {
    return new Uint8Array(Buffer.from(value, "hex"));
}

function fill(byte: number): Uint8Array {
    return new Uint8Array(32).fill(byte);
}

function build(): Record<string, unknown> {
    useStream("AlgoChat test vector legacy-room-v1");
    const frozen = JSON.parse(readFileSync(new URL("../../vectors/group-v1.json", import.meta.url), "utf8")) as {
        session_key: string;
        sender_x25519: string;
        handshake_id: string;
        membership_nonce: string;
        action: number;
        epoch: number;
        group_id: string;
        mailbox: string;
        group_key: string;
        membership_note: string;
        sender_address: string;
    };
    const session: PQSession = {
        sessionKey: fromHex(frozen.session_key),
        senderPublicKey: fromHex(frozen.sender_x25519),
        recipientPublicKey: new Uint8Array(32),
        handshakeId: fromHex(frozen.handshake_id),
    };
    const groupId = fromHex(frozen.group_id);
    const mailbox = fromHex(frozen.mailbox);
    const sender = fromHex(frozen.sender_address);
    const keys = [fromHex(frozen.group_key), fill(0x21), fill(0x31), fill(0x41)];
    const actions = [GROUP_ACTION.CREATE, GROUP_ACTION.ADD, GROUP_ACTION.REMOVE, GROUP_ACTION.REKEY];
    const memberships = actions.map((action, index) => {
        const epoch = index + 1;
        const nonce = index === 0 ? fromHex(frozen.membership_nonce) : randomBytes(12);
        const note = sealGroupMembership(session, {
            action,
            epoch,
            groupId,
            mailbox,
            groupKey: keys[index]!,
        }, nonce);
        if (note.length !== 195) throw new Error(`action ${action} is ${note.length} bytes`);
        const opened = openGroupMembership(note, session);
        if (opened.action !== action || opened.epoch !== epoch) throw new Error(`action ${action} did not round-trip`);
        if (index === 0 && hex(note) !== frozen.membership_note) {
            throw new Error("action 1 does not match vectors/group-v1.json");
        }
        return { action, epoch, group_key: hex(keys[index]!), nonce: hex(nonce), note: hex(note) };
    });

    const knownKey = keys[3]!;
    const messages = ["legacy room", "still the known key"].map((plaintext, counter) => {
        const note = sealGroupMessage(new TextEncoder().encode(plaintext), knownKey, groupId, 4, counter, sender);
        const opened = openGroupMessage(note, knownKey, sender, []);
        if (new TextDecoder().decode(opened.plaintext) !== plaintext) throw new Error("message did not round-trip");
        return { epoch: 4, counter, plaintext, note: hex(note) };
    });

    return {
        description: "Legacy 0x06 actions 1 to 4 and 0x07 messages. There is no 0x03 chain. Action 1 matches vectors/group-v1.json. Open messages with the known key, which is the action-4 group key, and reject a repeated sender counter.",
        generated_by: GENERATED_BY,
        session_key: frozen.session_key,
        sender_x25519: frozen.sender_x25519,
        handshake_id: frozen.handshake_id,
        group_id: frozen.group_id,
        mailbox: frozen.mailbox,
        sender_address: frozen.sender_address,
        known_key: hex(knownKey),
        memberships,
        messages,
    };
}

const outputDirectory = process.argv[2] ?? new URL("../../vectors/", import.meta.url).pathname;
const path = join(outputDirectory, FILE);
writeFileSync(path, JSON.stringify(build(), null, 2) + "\n");
console.log(`wrote ${path}`);
