# LOLCOIN Core · Devnet

[Русский](README.md)

This Rust prototype validates a single in-memory chain of SHA-256 proof-of-work headers. Transaction, UTXO and authorization modules cover separate model pieces; transfer is an isolated application prototype. There is no full block transaction validator, persistent database, P2P network, fork choice or wallet. Do not use it for funds.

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

[Wire API](src/wire.rs) and [tests](tests/wire.rs). The regular body now includes kind 0 after version. Regenerate prototype txids and signatures. Transaction::decode checks encoding only. apply_body validates a non-genesis body against a supplied root, including one leading height-bound coinbase, subsidy plus fees, signatures, maturity and atomic UTXO updates. The 1,000,000-byte budget reserves 84 bytes for the proposed header. Chain still validates 52-byte headers separately. Genesis, premine and header activation remain pending.
