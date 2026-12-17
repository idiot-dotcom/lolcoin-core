# Proposal: LOLCOIN transaction wire format and block commitment

**Status:** draft for Product Owner review. This proposal does not change consensus and must not be treated by nodes as a network rule.

Related material: [Transactions and UTXO](TRANSACTIONS.en.md), [Signatures](SIGNATURES.en.md), [TASK-002](https://github.com/idiot-dotcom/lolcoin-core/issues/20).

## Goal

Prepare a concrete format proposal so independent byte vectors, a bounded decoder, and integration tests can be built next. The fields and algorithms below are recommendations for review; they must be approved before implementation as consensus rules.

## Recommended proposal

### 1. Block serialization

Proposed header length: 84 bytes.

| Field | Size | Encoding |
|---|---:|---|
| Version | 4 bytes | big-endian |
| Parent hash | 32 bytes | unchanged |
| Transaction root | 32 bytes | 32 bytes |
| Unix time | 8 bytes | big-endian |
| Nonce | 8 bytes | big-endian |

The body contains transaction_count (u32), followed by full serialized transactions in commitment order. Coinbase is first. Adding the root grows the current header from 52 to 84 bytes and changes block hashes, including the Devnet genesis. This is a separate consensus change and needs new independent genesis vectors.

### 2. Regular transaction

Proposed v1 wire layout:

| Field | Size |
|---|---:|
| Version | 4 bytes |
| Transaction kind (regular = 0) | 1 byte |
| Input count | 4 bytes |
| Inputs: txid + output index | 32 + 4 bytes each |
| Output count | 4 bytes |
| Outputs: amount + condition type + Ed25519 key | 8 + 1 + 32 bytes each |
| Input signatures in input order | 64 bytes each |

All integers are unsigned big-endian. The first Ed25519 condition uses code 1. The number of signatures must equal the number of inputs. Signatures are proposed at the end so the data shared by all input signatures has one unambiguous representation.

The isolated Devnet prototype now includes the transaction kind in the body. Regenerate earlier txids and signatures. The codec, Merkle tree and non-genesis body checks are implemented in [wire.rs](../src/wire.rs). Devnet v1 uses `devnet::Chain` with 84-byte headers and an empty genesis at synthetic time zero. The first reward is at height 1 and becomes spendable at 101. There is no premine. The legacy `chain::Chain` uses incompatible 52-byte headers. Both chains live in memory. Run `cargo test --locked --test devnet_v1` for a local mining and spending example. [Python vectors](../tests/wire_vectors.py) independently check the encoding and hashes.

### 3. Txid and signature message

Recommended txid: SHA-256 of the canonical body without signatures:

SHA256("LOLCOIN/TX-BODY/V1" || network_id || canonical_body)

network_id is the 32-byte hash of the approved genesis. This keeps an outpoint stable if authorization changes or is re-encoded.

Each input signs a separate message containing a domain, network_id, body commitment, input index, and the spent UTXO (amount, condition type, key).

The block commitment must cover the full wire bytes, including signatures. Changing a signature therefore changes the block root even if txid stays the same. A separate wtxid can be considered later; directly hashing the full transaction bytes as a leaf is simpler for v1.

### 4. Merkle commitment

Recommended: single SHA-256 with distinct domains:

- Leaf: SHA256("LOLCOIN/BLOCK-TX-LEAF/V1" || network_id || full_wire_transaction).
- Internal node: SHA256("LOLCOIN/BLOCK-TX-NODE/V1" || left || right).
- Combine items from left to right. Promote a lone odd item to the next level without duplicating it.
- Final root: SHA256("LOLCOIN/BLOCK-TX-ROOT/V1" || transaction_count:u32_be || tree_root).
- Define an empty root with the ROOT domain and count=0. A valid block must contain a coinbase.

The ROOT domain binds the result to the transaction count; leaf and node domains distinguish input types. Independent vectors are needed for 0, 1, 2, and 3 transactions, including an odd level.

### 5. Size and decoding

Propose interpreting the approved “1 MB” block limit as exactly 1,000,000 serialized bytes. It includes the header, transaction count, and full transactions. The current 1,000,000-byte estimate is only a prototype guard, not a complete block rule.

For v1, do not add separate consensus count limits if the block size and safe parsing can bound them. Before allocating collections, the decoder must check:

- the block does not exceed the limit;
- each count is representable and fits the remaining input at the minimum item size;
- length arithmetic cannot overflow;
- unknown versions and condition types, truncated data, and trailing bytes are rejected;
- no bytes remain after the declared transactions are read.

If a separate item-count limit is needed, specify it before implementation.

### Genesis dependency to resolve before implementation

If genesis includes a premine transaction, its leaf cannot depend on the final genesis hash. The hash already depends on the root. For review, use a separate genesis leaf domain with no network_id, commit to the complete allocation bytes and unlock heights, then derive network_id from the mined header. Define genesis outpoints only after that step. Keep ordinary block leaves network-bound. Specify the exact encoding and independent vectors before activation. This option is pending approval.

### 6. Coinbase and issuance

Propose a separate coinbase transaction kind, coinbase = 1:

| Field | Size |
|---|---:|
| Version | 4 bytes |
| Kind (coinbase = 1) | 1 byte |
| Height of the block being created | 8 bytes |
| Output count | 4 bytes |
| Outputs | same as regular transaction |

Coinbase has no regular inputs or signatures. A block has exactly one coinbase, and it is first. Its height is included in txid. Its outputs cannot exceed the 50 LOL subsidy plus fees from regular transactions in that block. A coinbase output becomes spendable after a height difference of at least 100 blocks.

Document the approved premine (1,000,000 LOL: 800,000 reserve and 200,000 founder allocation, released in 12 height-based parts) separately from ordinary rewards. Before finalizing genesis, specify the exact unlock heights and how premine enters genesis/state transition. This proposal does not set those values.

## Product Owner decisions

| # | Recommendation | What changes if another option is chosen |
|---:|---|---|
| 1 | Signatures at transaction end in input order; kind byte after version | Wire bytes, decoder, and vectors |
| 2 | Txid excludes signatures; block leaf includes full wire bytes | UTXO outpoints and/or block commitment |
| 3 | Domain-separated SHA-256; promote odd leaf; final root includes count | Block roots and vectors |
| 4 | 1,000,000 bytes for serialized block; counts bounded by size and parser | Size and admission rules |
| 5 | Separate coinbase with height, no regular inputs/signatures; exactly one, first | Format and issuance rules |
| 6 | Fix exact premine unlock heights and state transition before genesis | Genesis and issuance |

## Next steps after review

1. Get explicit PO decisions for the table.
2. Keep Russian and English TRANSACTIONS and SIGNATURES docs in sync.
3. Add independent hex vectors for a transaction, txid, signature message, full wire bytes, Merkle root, and coinbase.
4. Implement a bounded decoder with round-trip and negative tests.
5. Add atomic block validation for coinbase, fees, double spends, and failure without partial state changes.
6. Add fuzz targets for the raw decoder and block transition.
7. Rerun CI, audit, and fuzz; keep the format experimental until review and regression checks are complete.

Nothing in this proposal is an approved consensus rule.
