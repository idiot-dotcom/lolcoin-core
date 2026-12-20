# LOLCOIN Core · Devnet

[Русский](README.md) · [Three local libp2p peers](node/README.md)

Devnet v1 validates blocks with transfers and rewards in memory. The legacy prototype validates headers only. The [local v2 demo](storage/LAB.md) provides a CLI, RocksDB recovery and branch switching. Keys are public. No network activation. Test LOL do not migrate to mainnet.

## Run checks

Install Rust 1.100.1 with rustfmt and Clippy. Run from the repository root.

```sh
cargo +1.100.1 fmt --all -- --check
cargo +1.100.1 clippy --locked --all-targets -- -D warnings
cargo +1.100.1 test --locked --all-targets
cargo +1.100.1 test --locked --release --test chain_load -- --ignored --nocapture --test-threads=1
cargo +1.100.1 test --locked --release --test soak -- --ignored --nocapture
```

The last command runs for at least two hours. Each round creates and validates 100,000 headers in a fresh chain inside the same process. The separate million-header test revalidates the growing chain every 250,000 headers. See [Devnet QA](.github/workflows/quality.yml) for the exact audit and fuzz commands.

## Trust boundaries

All peers must share a fixed Unix start time and check their genesis hash. Use Chain::with_start_time and chain.anchor() for a dated network. Chain::new uses synthetic time starting at zero. Headers must exceed the median of up to 11 prior timestamps. Chain::append enforces a two-hour future limit. Never take the reference clock from a peer. Chain::validate rechecks historical rules without reapplying the local clock.

ASERT uses 60-second spacing and a 3,600-second half-life. Reference tests cover both the BCHN arithmetic and independent LOLCOIN schedules. The fuzz targets cover difficulty and first-header admission, median-time windows and transfer validation, not an entire node.

## Experimental transfers

The transfer fuzz target exercises signatures, amounts, keys, duplicate and missing inputs, coinbase maturity, arithmetic overflow and atomic failure behavior. The transfer_batch target exercises ordered transitions, dependent spends, cross-transaction double spends, and atomic batch failure.

The transfer module is independent of headers. Pass a trusted UTXO snapshot, genesis hash and candidate height. The canonical v1 body encodes the version, transaction kind, inputs and outputs in big-endian order. The provisional transaction ID is SHA-256 over a domain tag, network genesis and that body. Each input signs a separate compact Ed25519 message containing the shared body commitment, input index, and referenced UTXO amount/key. See [the signature proposal](docs/SIGNATURES.en.md) and [transaction/UTXO draft](docs/TRANSACTIONS.en.md); it remains a draft, not a consensus rule.

Validation precedes mutation. The fee is the input sum minus the output sum. Coinbase outputs require a height difference of at least 100. The module cannot mint coins. The size check only bounds work for already decoded transfers. See the separate block body checks below.


## Atomic transfer batches

The experimental apply_transfer_batch function applies already decoded regular transfers in order to a working UTXO copy. A later transfer may spend an earlier transfer's output. If any transfer fails, the original state is unchanged; on success, the function returns total fees. This is not full block validation: it does not validate network encoding, coinbase, issuance, block limits, or a Merkle commitment.

## Devnet wire v1

[Wire API](src/wire.rs) and [tests](tests/wire.rs). The regular body now includes kind 0 after version. Regenerate prototype txids and signatures. Transaction::decode checks encoding only. apply_body validates a non-genesis body against a supplied root, including one leading height-bound coinbase, subsidy plus fees, signatures, maturity and atomic UTXO updates. The 1,000,000-byte budget reserves 84 bytes for the proposed header. Devnet v1 uses `devnet::Chain` with 84-byte headers and an empty genesis at synthetic time zero. The first reward is at height 1 and becomes spendable at 101. There is no premine. The legacy `chain::Chain` uses incompatible 52-byte headers. Both chains live in memory. Run `cargo test --locked --test devnet_v1` for a local mining and spending example.

## Issuance and signed blocks

Run the regular suite for split coinbase outputs, overpayment, rollback and unclaimed fees. The release cases start from 100 blocks, then exercise 1,000 blocks with 10 dependent signed transfers each or one 1,000,000-byte block with 6,467 transfers. The first timer includes signing, mining, validation and supply checks. The second measures append only.

```sh
cargo +1.100.1 test --locked --release --test devnet_issuance -- --ignored --nocapture --test-threads=1
```

## Devnet v1 queue

The local Mempool accepts signed regular transfers at the next height. Inputs may reference the chain or earlier accepted transactions. Resubmit a child after its missing parent arrives. The caller limits serialized bytes excluding index overhead. The first accepted spend reserves its inputs. Conflicts and duplicates are rejected. Under pressure, after validation, the queue evicts the lowest fee-rate leaf first, breaking ties by evicting the largest txid. Every victim must have a strictly lower rate than the candidate. All ancestors of the candidate are protected. If space is insufficient the queue remains unchanged. An explicit trim_to call reduces the queue to a byte budget, preserving dependencies and releasing removed inputs without changing the admission limit. Priority uses the individual eligible transfer rate, without package fee aggregation.

Call refresh after a tip change. Until then admit and select return StaleTip. Pass select the remaining bytes after subtracting the 84-byte header, 4-byte count and full coinbase. Children become eligible only after all parents are selected. Selection orders eligible transactions by descending fee per byte, then ascending txid. These are local policies only. See [tests](tests/mempool.rs).

Refresh rechecks entries in admission order. A confirmed parent leaves the queue while its unspent outputs remain available through the chain. A conflicting block removes the affected branch. The mempool fuzz target compares operations with a four-transfer chain and an independent competing transfer.
