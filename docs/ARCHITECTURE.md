# Architecture / Архитектура

Draft 0.1. A modular Rust library with a thin CLI; split into crates only when justified. / Модульная библиотека Rust и отдельный CLI; разделение на crates по мере необходимости.

| Module (planned) | Responsibility / Ответственность |
|---|---|
| primitives | Hashes, amounts, block and transaction types / базовые типы |
| codec | Canonical bounded binary encoding / сериализация |
| consensus | PoW, expected targets, ASERT, chainwork / консенсус |
| ledger | UTXO, authorization, coinbase, undo data / учёт |
| chain | Validated block acceptance and reorganization / управление цепью |
| storage | Atomic state commits, RocksDB adapter / хранение |
| mempool | Non-consensus admission and fee policy / очередь транзакций |
| network | libp2p, peer discovery, bounded messages / сеть |
| wallet | Key management, signing and transaction construction / кошелёк |
| CLI | Local commands and diagnostics / интерфейс |

Dependencies flow from CLI/network/storage adapters toward chain and consensus; consensus must not depend on wall-clock I/O, networking or database implementation. Time-dependent validation receives explicit context. Private keys stay outside node consensus and storage.

## Milestone 0.1
Local-only prototype: deterministic encoding, fixed genesis fixture, SHA-256 hashing, bounded mining, validation and persistence. No balances, wallet, network or production consensus yet. Fixed difficulty may be used solely in the prototype; ASERT and cumulative-work fork selection are required before public network operation.

## Quality gates
cargo fmt --check, cargo clippy --all-targets -- -D warnings, cargo test. Add deterministic vectors, negative tests, malformed input tests and restart/reorg tests as modules mature. No unsafe code in the core crate. Never accept real funds during development.

## Decisions pending
See SPECIFICATION.md. Prototype formats are not Mainnet formats. Storage crash consistency, network limits and cryptographic encoding require review.
