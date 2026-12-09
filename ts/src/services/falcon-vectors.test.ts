/**
 * #69 cross-check of the algosdk 3.7.0 Falcon vectors.
 *
 * The JSON files are copies of js-algorand-sdk v3.7.0 tests/pq_test_data.
 * falcon-1024 0.2.0 must reproduce the public keys and compressed signatures.
 * The payment seed is algokit-polytest generatePQSigner: 32 bytes 0..31.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, test } from 'bun:test';
import algosdk from 'algosdk';
import { generateKey, signCompressed, verifyCompressed } from 'falcon-1024';
import { notePaymentFee } from '../blockchain/message-transaction.js';

function load(name: string): Record<string, unknown> {
    const url = new URL(`../../../vectors/${name}`, import.meta.url);
    return JSON.parse(readFileSync(url, 'utf8')) as Record<string, unknown>;
}

function b64(value: string): Uint8Array {
    return new Uint8Array(Buffer.from(value, 'base64'));
}

function paymentSeed(): Uint8Array {
    return Uint8Array.from({ length: 32 }, (_, index) => index);
}

function bytesToSign(txnBlob: Uint8Array): Uint8Array {
    const message = new Uint8Array(2 + txnBlob.length);
    message.set(new TextEncoder().encode('TX'), 0);
    message.set(txnBlob, 2);
    return message;
}

describe('released Falcon-1024 vectors', () => {
    test('phrase, seed, public key, and address match pq-mnemonic.json', () => {
        const vector = load('pq-mnemonic.json');
        const phrase = vector['mnemonic'] as string;
        const seed = algosdk.pq25WordMnemonicToSeed(phrase, algosdk.FALCON_1024_SCHEME);
        expect(Buffer.from(seed).toString('hex')).toBe(Buffer.from(b64(vector['seed'] as string)).toString('hex'));

        const { publicKey, privateKey } = generateKey(seed);
        expect(Buffer.from(publicKey).toString('hex')).toBe(
            Buffer.from(b64(vector['publicKey'] as string)).toString('hex'),
        );
        const derived = algosdk.addressFromPQKey(algosdk.FALCON_1024_SCHEME, publicKey);
        expect(derived.address.toString()).toBe(vector['address']);
        expect(() =>
            algosdk.addressFromPQSig({
                sch: algosdk.FALCON_1024_SCHEME,
                slt: (derived.salt + 1) % 256,
                pk: publicKey,
                sig: new Uint8Array([0xba, 0x00]),
            }),
        ).toThrow(/salt/i);
    });

    test('native and rekeyed payments match the released signatures', () => {
        const { publicKey, privateKey } = generateKey(paymentSeed());
        for (const name of ['pq-payment.json', 'pq-rekeyed-payment.json']) {
            const vector = load(name);
            const signer = vector['signer'] as { pqSigner: { pk: string } };
            expect(Buffer.from(publicKey).toString('hex')).toBe(
                Buffer.from(b64(signer.pqSigner.pk)).toString('hex'),
            );
            const txnBlob = b64(vector['txnBlob'] as string);
            const signature = signCompressed(privateKey, bytesToSign(txnBlob));
            const pqsig = (vector['stxn'] as { pqsig: { sig: string; slt: number; pk: string } }).pqsig;
            expect(Buffer.from(signature).toString('hex')).toBe(Buffer.from(b64(pqsig.sig)).toString('hex'));
            expect(verifyCompressed(publicKey, signature, bytesToSign(txnBlob))).toBe(true);
            const { address, salt } = algosdk.addressFromPQKey(algosdk.FALCON_1024_SCHEME, publicKey);
            expect(salt).toBe(pqsig.slt);
            const txn = (vector['stxn'] as { txn: { snd: string }; sgnr?: string }).txn;
            if (name.startsWith('pq-rekeyed')) {
                expect(txn.snd).not.toBe(address.toString());
                expect((vector['stxn'] as { sgnr: string }).sgnr).toBe(address.toString());
            } else {
                expect(txn.snd).toBe(address.toString());
            }
        }
    });

    test('Falcon notes pay three minimum fees before the surcharge', () => {
        expect(notePaymentFee(1024, 1000, 'falcon-1024')).toBe(3000);
        expect(notePaymentFee(1025, 1000, 'falcon-1024')).toBe(3001);
        expect(notePaymentFee(2000, 1000, 'falcon-1024')).toBe(3098);
        expect(notePaymentFee(4096, 1000, 'falcon-1024')).toBe(3308);
        expect(notePaymentFee(4096, 1000, 'ed25519')).toBe(1308);
    });
});
