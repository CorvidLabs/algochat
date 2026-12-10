/**
 * Write vectors/room-epoch-v1.json. The room-join-v1 room grows to 19 members.
 * The owner removes one. Seventeen others need the epoch-2 key. The first pass
 * sends 15 of a batch of 16. Run from ts/:
 * bun scripts/emit-room-epoch-vector.ts [output directory]
 *
 * New account seeds are 32 bytes with byte 0 = 1..16 and byte 1 = 0xA5.
 * Random draws use the conversation script's SHA-256 counter, under this
 * file's own label. room-join-v1.json is not modified.
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ed25519 } from "@noble/curves/ed25519";
import { sha256 } from "@noble/hashes/sha256";
import { randomBytes } from "@noble/ciphers/webcrypto";
import { deriveEncryptionKeys } from "../src/crypto/keys.js";
import { deriveMLKEMKeyPair } from "../src/pq/kem.js";
import { acceptPQSession, initiatePQSession } from "../src/pq/session.js";
import { openGroupMessage, sealGroupMessage } from "../src/pq/group.js";
import {
    ADMIN_OP,
    JOINING,
    authorizedRecipients,
    channelDepartures,
    draftAdmin,
    nextDeliveryBatch,
    pendingKeyDeliveries,
    reduceAdmin,
    sealGroupKeyDelivery,
    type AdminEvent,
    type RoomState,
} from "../src/pq/group-admin.js";

const FILE = "room-epoch-v1.json";
const GENERATED_BY = "ts/scripts/emit-room-epoch-vector.ts";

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

function same(left: Uint8Array, right: Uint8Array): boolean {
    return hex(left) === hex(right);
}

function extraSeed(number: number): Uint8Array {
    const seed = new Uint8Array(32);
    seed[0] = number;
    seed[1] = 0xa5;
    return seed;
}

interface Person {
    name: string;
    seed: Uint8Array;
    address: Uint8Array;
    x25519: ReturnType<typeof deriveEncryptionKeys>;
    mlkem: ReturnType<typeof deriveMLKEMKeyPair>;
}

function personFromSeed(name: string, seed: Uint8Array): Person {
    return {
        name,
        seed,
        address: ed25519.getPublicKey(seed),
        x25519: deriveEncryptionKeys(seed),
        mlkem: deriveMLKEMKeyPair(seed),
    };
}

function eventOf(note: Uint8Array, sender: Uint8Array, txId: Uint8Array, round: number): AdminEvent {
    return { note, sender, txId, round, offset: 0 };
}

function requireState(state: RoomState | null, label: string): RoomState {
    if (!state) throw new Error(`${label}: no room`);
    return state;
}

function build(): Record<string, unknown> {
    useStream("AlgoChat test vector room-epoch-v1");
    const epoch2Key = randomBytes(32);
    const channelKey = randomBytes(32);
    const prior = JSON.parse(readFileSync(new URL("../../vectors/room-join-v1.json", import.meta.url), "utf8")) as {
        accounts: Record<string, { seed: string; address: string }>;
        room: { group_id: string; mailbox: string; group_key: string; epoch: number };
        records: Array<{ name: string; sender: string; tx_id: string; round: number; note: string }>;
        messages: Array<{ sender: string; epoch: number; counter: number; plaintext: string; note: string; show: boolean }>;
    };
    const known = new Map<string, Person>();
    for (const [name, account] of Object.entries(prior.accounts)) {
        const person = personFromSeed(name, fromHex(account.seed));
        if (hex(person.address) !== account.address) throw new Error(`${name} address moved`);
        known.set(name, person);
    }
    const extras: Person[] = [];
    for (let number = 1; number <= 16; number += 1) {
        const person = personFromSeed(`extra_${String(number).padStart(2, "0")}`, extraSeed(number));
        extras.push(person);
        known.set(person.name, person);
    }
    const departed = extras[15]!;
    const owner = known.get("owner")!;
    const memberA = known.get("member_a")!;

    const parentEvents: AdminEvent[] = prior.records.map((record) => eventOf(
        fromHex(record.note),
        known.get(record.sender)!.address,
        fromHex(record.tx_id),
        record.round,
    ));
    let parent = reduceAdmin(parentEvents);
    if (parent.rejected.length !== 0) throw new Error("room-join records no longer reduce");
    let parentState = requireState(parent.state, "room-join");
    if (parentState.members.length !== 3 || parentState.epoch !== 1) throw new Error("room-join did not stay at 3 members");

    extras.forEach((person, index) => {
        const note = draftAdmin(parentState, { op: ADMIN_OP.ADD_MEMBER, sender: owner.address, subject: person.address });
        parentEvents.push(eventOf(note, owner.address, fill(0x10 + index), 4 + index));
        parent = reduceAdmin(parentEvents);
        if (parent.rejected.length !== 0) throw new Error(`add ${person.name}: ${parent.rejected.map((item) => item.reason).join("; ")}`);
        parentState = requireState(parent.state, person.name);
    });
    if (parentState.members.length !== 19 || parentState.epoch !== 1) {
        throw new Error(`expected 19 members at epoch 1, got ${parentState.members.length} at ${parentState.epoch}`);
    }
    const beforeRemove = parentState;

    const channelId = fill(0x44);
    const channelMail = fill(0x33);
    const channelEvents: AdminEvent[] = [];
    const channelCreate = draftAdmin(null, {
        op: ADMIN_OP.CREATE,
        sender: owner.address,
        name: new TextEncoder().encode("ops"),
        policy: JOINING.INVITE,
        groupId: channelId,
        mailbox: channelMail,
        parentRoom: beforeRemove,
    });
    channelEvents.push(eventOf(channelCreate, owner.address, fill(0x40), 20));
    for (const [index, person] of [memberA, departed].entries()) {
        const added = reduceAdmin(channelEvents, parentEvents);
        const note = draftAdmin(requireState(added.state, "channel"), {
            op: ADMIN_OP.ADD_MEMBER,
            sender: owner.address,
            subject: person.address,
            parentRoom: beforeRemove,
        });
        channelEvents.push(eventOf(note, owner.address, fill(0x41 + index), 21 + index));
    }

    const removeNote = draftAdmin(beforeRemove, {
        op: ADMIN_OP.REMOVE_MEMBER,
        sender: owner.address,
        subject: departed.address,
    });
    parentEvents.push(eventOf(removeNote, owner.address, fill(0x30), 23));
    parent = reduceAdmin(parentEvents);
    if (parent.rejected.length !== 0) throw new Error(`remove: ${parent.rejected.map((item) => item.reason).join("; ")}`);
    parentState = requireState(parent.state, "remove");
    if (parentState.epoch !== 2 || parentState.members.length !== 18) {
        throw new Error(`expected epoch 2 and 18 members, got epoch ${parentState.epoch} and ${parentState.members.length}`);
    }
    if (parentState.members.some((item) => same(item, departed.address))) throw new Error("removed member is still in the room");

    const stale = reduceAdmin(channelEvents, parentEvents);
    const departures = channelDepartures(requireState(stale.state, "stale channel"), parentState);
    if (departures.length !== 1 || !same(departures[0]!, departed.address)) {
        throw new Error(`channel departures: ${departures.map(hex).join(",")}`);
    }
    const channelRemove = draftAdmin(requireState(stale.state, "stale channel"), {
        op: ADMIN_OP.REMOVE_MEMBER,
        sender: owner.address,
        subject: departed.address,
        parentRoom: parentState,
    });
    channelEvents.push(eventOf(channelRemove, owner.address, fill(0x43), 24));
    const channel = reduceAdmin(channelEvents, parentEvents);
    if (channel.rejected.length !== 0) throw new Error(`channel remove: ${channel.rejected.map((item) => item.reason).join("; ")}`);
    const channelState = requireState(channel.state, "channel");
    if (channelState.epoch !== 2) throw new Error("channel did not rotate");

    const removeRecord = parent.accepted[parent.accepted.length - 1]!;
    const authorized = authorizedRecipients(parent.accepted, removeRecord.txId, owner.address, 2);
    const recipients = authorized.filter((item) => !same(item, owner.address));
    if (authorized.length !== 18 || recipients.length !== 17) {
        throw new Error(`authorized ${authorized.length}, others ${recipients.length}`);
    }
    if (recipients.some((item) => same(item, departed.address))) throw new Error("removed member would receive the new key");
    const firstBatch = nextDeliveryBatch(recipients);
    if (firstBatch.length !== 16) throw new Error(`first batch is ${firstBatch.length}`);
    const landed = firstBatch.slice(0, 15);
    const pendingAfterFirst = pendingKeyDeliveries(recipients, landed);
    const resumeBatch = nextDeliveryBatch(pendingAfterFirst);
    if (pendingAfterFirst.length !== 2 || resumeBatch.length !== 2) {
        throw new Error(`pending ${pendingAfterFirst.length}, resume ${resumeBatch.length}`);
    }
    const resumed = [...landed, ...resumeBatch];
    if (pendingKeyDeliveries(recipients, resumed).length !== 0) throw new Error("someone was still pending");
    const landedSet = new Set(landed.map(hex));
    if (resumeBatch.some((item) => landedSet.has(hex(item)))) throw new Error("a landed payment repeated");

    const deliverTo = (person: Person, key: Uint8Array, epoch: number, adminTx: Uint8Array, group: Uint8Array, mail: Uint8Array) => {
        const { note, session } = initiatePQSession({
            sender: owner.x25519,
            senderEncapsKey: owner.mlkem.encapsKey,
            recipientPublicKey: person.x25519.publicKey,
            recipientEncapsKey: person.mlkem.encapsKey,
        });
        const accepted = acceptPQSession(note, person.x25519, person.mlkem.encapsKey, person.mlkem.decapsKey);
        if (!same(accepted.sessionKey, session.sessionKey)) throw new Error(`${person.name} session disagree`);
        const delivery = sealGroupKeyDelivery(session, epoch, group, mail, key, adminTx);
        if (delivery.length !== 227) throw new Error(`${person.name} delivery is ${delivery.length}`);
        return {
            recipient: person.name,
            note: hex(delivery),
            handshake_note: hex(note),
            handshake_id: hex(sha256(note)),
            session_key: hex(session.sessionKey),
        };
    };

    const byAddress = new Map<string, Person>([...known.values()].map((item) => [hex(item.address), item]));
    const roomDeliveries = [...landed, ...resumeBatch].map((address, index) => {
        const person = byAddress.get(hex(address));
        if (!person) throw new Error("recipient is not an account");
        return { pass: index < landed.length ? "first" : "resume", ...deliverTo(person, epoch2Key, 2, removeRecord.txId, fromHex(prior.room.group_id), fromHex(prior.room.mailbox)) };
    });
    const channelDelivery = deliverTo(memberA, channelKey, 2, channel.accepted[channel.accepted.length - 1]!.txId, channelId, channelMail);

    const epoch1 = prior.messages.find((item) => item.sender === "owner" && item.counter === 0);
    if (!epoch1) throw new Error("room-join has no owner message");
    const epoch1Key = fromHex(prior.room.group_key);
    const epoch2Plain = new TextEncoder().encode("epoch two");
    const epoch2Note = sealGroupMessage(epoch2Plain, epoch2Key, fromHex(prior.room.group_id), 2, 0, owner.address);
    let epoch2UnderOld = false;
    try {
        openGroupMessage(epoch2Note, epoch1Key, owner.address, []);
        epoch2UnderOld = true;
    } catch {
        epoch2UnderOld = false;
    }
    if (epoch2UnderOld) throw new Error("epoch-2 message opened under the epoch-1 key");
    const oldUnderNew = (() => {
        try {
            openGroupMessage(fromHex(epoch1.note), epoch2Key, owner.address, []);
            return true;
        } catch {
            return false;
        }
    })();
    if (oldUnderNew) throw new Error("epoch-1 message opened under the epoch-2 key");

    const listed = (items: Uint8Array[]) => items.map(hex);
    return {
        description: "The room-join room grows to 19 members. Removing one rotates the key. Seventeen members besides the owner need it. The first pass sends 15 of a batch of 16, then the two who were missed are resumed. A channel drops the removed member and delivers its own key.",
        generated_by: GENERATED_BY,
        accounts: Object.fromEntries([...known.values()].map((item) => [item.name, {
            seed: hex(item.seed),
            address: hex(item.address),
            x25519_public: hex(item.x25519.publicKey),
            encaps_key: hex(item.mlkem.encapsKey),
        }])),
        room: {
            group_id: prior.room.group_id,
            mailbox: prior.room.mailbox,
            epoch1_key: prior.room.group_key,
            epoch2_key: hex(epoch2Key),
            removed: departed.name,
        },
        parent_records: parentEvents.map((item, index) => ({
            sender: hex(item.sender),
            tx_id: hex(item.txId),
            round: item.round,
            offset: item.offset,
            note: hex(item.note),
            index,
        })),
        channel: {
            group_id: hex(channelId),
            mailbox: hex(channelMail),
            key: hex(channelKey),
            departures: listed(departures),
            records: channelEvents.map((item) => ({
                sender: hex(item.sender),
                tx_id: hex(item.txId),
                round: item.round,
                offset: item.offset,
                note: hex(item.note),
            })),
            delivery: channelDelivery,
        },
        handout: {
            recipients: listed(recipients),
            first_batch: listed(firstBatch),
            landed: listed(landed),
            pending_after_first: listed(pendingAfterFirst),
            resume_batch: listed(resumeBatch),
            pending_after_resume: listed(pendingKeyDeliveries(recipients, resumed)),
        },
        deliveries: roomDeliveries,
        messages: {
            epoch1: { sender: "owner", epoch: epoch1.epoch, counter: epoch1.counter, plaintext: epoch1.plaintext, note: epoch1.note },
            epoch2: { sender: "owner", epoch: 2, counter: 0, plaintext: "epoch two", note: hex(epoch2Note) },
        },
    };
}

const outputDirectory = process.argv[2] ?? new URL("../../vectors/", import.meta.url).pathname;
const path = join(outputDirectory, FILE);
writeFileSync(path, JSON.stringify(build(), null, 2) + "\n");
console.log(`wrote ${path}`);
