# Transactions and UTXO — draft specification

The isolated Devnet prototype now includes the transaction kind in the body. Regenerate earlier txids and signatures. The codec, Merkle tree and non-genesis body checks are implemented in [wire.rs](../src/wire.rs). Devnet v1 uses `devnet::Chain` with 84-byte headers and an empty genesis at synthetic time zero. The first reward is at height 1 and becomes spendable at 101. There is no premine. The legacy `chain::Chain` uses incompatible 52-byte headers. Both chains live in memory. Run `cargo test --locked --test devnet_v1` for a local mining and spending example. [Python vectors](../tests/wire_vectors.py) independently check the encoding and hashes.

Status: Devnet proposal; not an approved consensus format.
Basis: SPECIFICATION.md. Real funds are not supported.

## Data model

- OutPoint: identifier of a previous transaction (32 bytes) and output index (proposed u32).
- TxInput: OutPoint reference and authorization data.
- TxOutput: amount in minimum units (proposed u64) and spending condition.
- Transaction: version, list of inputs, and list of outputs.
- UTXO: an unspent output, its creation height, and a coinbase flag.

One LOL equals 100,000,000 minimum units. Amounts use integer arithmetic; intermediate totals use checked u128 arithmetic. Overflow is rejected. Total issuance has no fixed upper limit. The prototype checks the 1,000,000-byte size estimate before allocating the input HashSet. Block size enforcement remains a separate task.

## Regular transaction validation

1. Check format, version, size, and item counts before expensive operations.
2. Require non-empty inputs and outputs and reject duplicate OutPoints.
3. Find every input in the UTXO set and check coinbase maturity and spending conditions.
4. Verify Ed25519 signatures through a vetted library.
5. Check amounts: outputs cannot exceed inputs; the difference is the fee.
6. Apply UTXO changes atomically only after all checks succeed.

## Block validation

Exactly one coinbase transaction is required, with a reward no greater than 50 LOL plus fees. Coinbase outputs may be spent when the height difference is at least 100. Transactions must be bound to the header by a cryptographic commitment. If any item fails, state remains unchanged.

The prototype applies decoded regular transfers in order to a working UTXO copy using `apply_transfer_batch`. Success returns total fees. Any error preserves the original state. Wire encoding, coinbase, issuance, block size and Merkle commitments require separate validation.

## Acceptance criteria

| Scenario | Result |
|---|---|
| Valid transfer and change | Accepted |
| Unknown output | Rejected |
| Repeated input within one transaction | Rejected |
| Double spend across transactions | Rejected |
| Outputs exceed inputs | Rejected |
| Amount overflow | Rejected |
| Invalid signature | Rejected |
| Coinbase at depth 99 / 100 | Rejected / allowed if all other checks pass |
| Reward exceeds subsidy plus fees | Rejected |
| Last transaction in a block fails | UTXO state remains unchanged |

## Open decisions before format implementation

Exact binary format, network identifier, signature preimage, txid and whether signatures are included in it, spending-condition types, zero-value outputs, exact block-size limit in bytes, input and output count limits, Merkle ordering, and duplicate handling. Do not silently encode these decisions in code.

## Implementation order

First add data types and structural checks without a network format. Then UTXO and atomic application, authorization, coinbase, transaction commitment in the header, and integration/adversarial tests. Until all checks are complete, this model is not a full transaction validator.
