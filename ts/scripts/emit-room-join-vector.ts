/**
 * Write vectors/room-join-v1.json from the TypeScript room and Hybrid session code.
 * Run from ts/: bun scripts/emit-room-join-vector.ts [output directory]
 *
 * One invite-only room: an owner, two members, and one outsider. Account seeds
 * are the bytes 0x00..0x1f, 0x20..0x3f, 0x40..0x5f, and 0x60..0x7f. The group
 * id is 0x11 repeated and the mailbox is 0x22 repeated. Transaction ids are
 * 0x01, 0x02, and 0x03 repeated. Every other random draw (the room key, the
 * handshake, and the nonces) comes from the same SHA-256 counter stream
 * emit-conversation-vectors.ts uses, under this file's own label. The library
 * code is unchanged. No real mnemonic or key material.
 */
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { ed25519 } from "@noble/curves/ed25519";
import { sha256 } from "@noble/hashes/sha256";
import { randomBytes } from "@noble/ciphers/webcrypto";
import { deriveEncryptionKeys } from "../src/crypto/keys.js";
import { deriveMLKEMKeyPair } from "../src/pq/kem.js";
import { acceptPQSession, initiatePQSession } from "../src/pq/session.js";
import {
    ADMIN_OP,
    JOINING,
    deliveryAuthorized,
    draftAdmin,
    reduceAdmin,
    sealGroupKeyDelivery,
    senderMayPost,
    type RoomState,
} from "../src/pq/group-admin.js";
import { openGroupMessage, sealGroupMessage } from "../src/pq/group.js";

const FILE = "room-join-v1.json";
const GENERATED_BY = "ts/scripts/emit-room-join-vector.ts";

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

function seq(start: number): Uint8Array {
    return new Uint8Array(32).map((_, index) => start + index);
}

function fill(byte: number): Uint8Array {
    return new Uint8Array(32).fill(byte);
}

function equal(left: Uint8Array, right: Uint8Array): boolean {
    if (left.length !== right.length) return false;
    return hex(left) === hex(right);
}

type Name = "owner" | "member_a" | "member_b" | "outsider";

function account(seed: Uint8Array) {
    const x25519 = deriveEncryptionKeys(seed);
    const mlkem = deriveMLKEMKeyPair(seed);
    const address = ed25519.getPublicKey(seed);
    return { seed, x25519, mlkem, address };
}

const people: Record<Name, ReturnType<typeof account>> = {
    owner: account(seq(0x00)),
    member_a: account(seq(0x20)),
    member_b: account(seq(0x40)),
    outsider: account(seq(0x60)),
};

function build(): Record<string, unknown> {
    useStream("AlgoChat test vector room-join-v1");
    const groupKey = randomBytes(32);
    const groupId = fill(0x11);
    const mailbox = fill(0x22);
    for (const person of Object.values(people)) {
        if (equal(person.address, mailbox) || equal(person.address, groupId)) {
            throw new Error("a synthetic address collided with the room id or mailbox");
        }
    }

    const events: Array<{
        name: string;
        op: number;
        sender: Name;
        subject: Name | "zero";
        txId: Uint8Array;
        round: number;
        note: Uint8Array;
    }> = [];
    let state: RoomState | null = null;

    const post = (name: string, op: number, sender: Name, subject: Name | "zero", txByte: number, round: number): void => {
        const note = draftAdmin(state, {
            op,
            sender: people[sender].address,
            subject: subject === "zero" ? new Uint8Array(32) : people[subject].address,
            name: name === "create" ? new TextEncoder().encode("room") : undefined,
            policy: name === "create" ? JOINING.INVITE : undefined,
            groupId: name === "create" ? groupId : undefined,
            mailbox: name === "create" ? mailbox : undefined,
        });
        events.push({ name, op, sender, subject, txId: fill(txByte), round, note });
        const reduced = reduceAdmin(events.map((item, index) => ({
            note: item.note,
            sender: people[item.sender].address,
            txId: item.txId,
            round: item.round,
            offset: index,
        })));
        if (reduced.rejected.length !== 0 || !reduced.state) {
            throw new Error(`${name} was rejected: ${reduced.rejected.map((item) => item.reason).join("; ")}`);
        }
        state = reduced.state;
    };

    post("create", ADMIN_OP.CREATE, "owner", "zero", 0x01, 1);
    post("add-member-a", ADMIN_OP.ADD_MEMBER, "owner", "member_a", 0x02, 2);
    post("add-member-b", ADMIN_OP.ADD_MEMBER, "owner", "member_b", 0x03, 3);
    if (!state) throw new Error("room was not created");
    const room = state as RoomState;
    if (room.epoch !== 1 || room.policy !== JOINING.INVITE || room.members.length !== 3) {
        throw new Error(`unexpected room: epoch ${room.epoch}, policy ${room.policy}, members ${room.members.length}`);
    }

    const reduced = reduceAdmin(events.map((item) => ({
        note: item.note,
        sender: people[item.sender].address,
        txId: item.txId,
        round: item.round,
        offset: 0,
    })));

    const handshakes: Array<Record<string, unknown>> = [];
    const deliveries: Array<Record<string, unknown>> = [];
    for (const recipient of ["member_a", "member_b"] as const) {
        const admin = recipient === "member_a" ? "add-member-a" : "add-member-b";
        const record = events.find((item) => item.name === admin);
        if (!record) throw new Error(`missing ${admin}`);
        const { note, session } = initiatePQSession({
            sender: people.owner.x25519,
            senderEncapsKey: people.owner.mlkem.encapsKey,
            recipientPublicKey: people[recipient].x25519.publicKey,
            recipientEncapsKey: people[recipient].mlkem.encapsKey,
        });
        const accepted = acceptPQSession(
            note,
            people[recipient].x25519,
            people[recipient].mlkem.encapsKey,
            people[recipient].mlkem.decapsKey,
        );
        if (!equal(accepted.sessionKey, session.sessionKey)) throw new Error(`${recipient} session key disagrees`);
        const handshakeId = sha256(note);
        if (!equal(handshakeId, session.handshakeId)) throw new Error(`${recipient} handshake id disagrees`);
        if (!deliveryAuthorized(reduced.accepted, record.txId, people.owner.address, people[recipient].address, room.epoch)) {
            throw new Error(`${admin} does not authorize delivery to ${recipient}`);
        }
        if (deliveryAuthorized(reduced.accepted, record.txId, people.owner.address, people.outsider.address, room.epoch)) {
            throw new Error(`${admin} authorizes the outsider`);
        }
        const delivery = sealGroupKeyDelivery(session, room.epoch, groupId, mailbox, groupKey, record.txId);
        if (delivery.length !== 227) throw new Error(`delivery is ${delivery.length} bytes`);
        handshakes.push({
            name: `owner-to-${recipient.replace("_", "-")}`,
            sender: "owner",
            recipient,
            note: hex(note),
            handshake_id: hex(handshakeId),
            session_key: hex(session.sessionKey),
        });
        deliveries.push({
            recipient,
            handshake: `owner-to-${recipient.replace("_", "-")}`,
            admin,
            note: hex(delivery),
            epoch: room.epoch,
        });
    }

    const lines: Array<{ sender: Name; counter: number; plaintext: string; show: boolean }> = [
        { sender: "owner", counter: 0, plaintext: "owner says hello", show: true },
        { sender: "owner", counter: 1, plaintext: "owner again", show: true },
        { sender: "member_a", counter: 0, plaintext: "member one", show: true },
        { sender: "member_a", counter: 1, plaintext: "member one again", show: true },
        { sender: "member_b", counter: 0, plaintext: "member two", show: true },
        { sender: "outsider", counter: 0, plaintext: "outsider is not in the room", show: false },
    ];
    const messages = lines.map((line) => {
        const sender = people[line.sender].address;
        if (senderMayPost(room, sender, room.epoch) !== line.show) {
            throw new Error(`${line.sender} show flag does not match senderMayPost`);
        }
        const note = sealGroupMessage(
            new TextEncoder().encode(line.plaintext),
            groupKey,
            groupId,
            room.epoch,
            line.counter,
            sender,
        );
        const opened = openGroupMessage(note, groupKey, sender, []);
        if (new TextDecoder().decode(opened.plaintext) !== line.plaintext) throw new Error("message did not round-trip");
        return {
            sender: line.sender,
            epoch: room.epoch,
            counter: line.counter,
            plaintext: line.plaintext,
            note: hex(note),
            show: line.show,
        };
    });

    return {
        description: "An invite-only room. The owner adds two members over real Hybrid sessions and each member receives the room key. The outsider is not a member. Every account seed is synthetic.",
        generated_by: GENERATED_BY,
        accounts: Object.fromEntries((Object.keys(people) as Name[]).map((name) => [name, {
            seed: hex(people[name].seed),
            address: hex(people[name].address),
            x25519_public: hex(people[name].x25519.publicKey),
            encaps_key: hex(people[name].mlkem.encapsKey),
        }])),
        room: {
            group_id: hex(groupId),
            mailbox: hex(mailbox),
            group_key: hex(groupKey),
            name: "room",
            epoch: room.epoch,
        },
        records: events.map((item) => ({
            name: item.name,
            op: item.op,
            sender: item.sender,
            subject: item.subject,
            tx_id: hex(item.txId),
            round: item.round,
            offset: 0,
            note: hex(item.note),
        })),
        handshakes,
        deliveries,
        messages,
    };
}

const outputDirectory = process.argv[2] ?? new URL("../../vectors/", import.meta.url).pathname;
const path = join(outputDirectory, FILE);
writeFileSync(path, JSON.stringify(build(), null, 2) + "\n");
console.log(`wrote ${path}`);
