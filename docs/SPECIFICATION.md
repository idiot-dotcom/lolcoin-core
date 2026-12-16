# LOLCOIN protocol specification / Спецификация протокола

Status: draft 0.1 — experimental, not a production consensus specification.
Статус: черновик 0.1 — экспериментальный протокол, не готовый к Mainnet.

## Agreed requirements / Согласованные требования

| Parameter / Параметр | Value / Значение |
|---|---|
| Currency / Монета | LOLCOIN (LOL) |
| Implementation / Реализация | Independent blockchain, Rust |
| License / Лицензия | MIT |
| Consensus / Консенсус | SHA-256 Proof of Work |
| Chain selection / Выбор цепи | Greatest cumulative valid work |
| Target interval / Интервал | 60 seconds |
| Difficulty / Сложность | ASERT, per block |
| Subsidy / Награда | 50 LOL per non-genesis block |
| Supply / Эмиссия | No fixed cap |
| Precision / Точность | 8 decimal places |
| Block limit / Размер блока | 1 MB |
| Coinbase maturity / Созревание | 100 blocks |
| Ledger / Учёт | UTXO |
| Signatures / Подписи | Ed25519 |
| Addresses / Адреса | Bech32m |
| Fees / Комиссии | Market-driven, size-sensitive; paid to miners |
| Networking / Сеть | Permissionless libp2p |
| Storage / Хранилище | RocksDB |
| Transaction visibility / Видимость | Public |

## Monetary policy / Денежная политика

One LOL equals 100,000,000 atomic units. Subsidy is 5,000,000,000 atomic units per ordinary block. At target cadence, annual issuance is 26,280,000 LOL per 365 days, excluding premine. Actual issuance depends on block production. Mainnet premine: 1,000,000 LOL, split into 800,000 project reserve and 200,000 founder reserve. Project reserve available at launch; founder reserve released in twelve monthly installments enforced by consensus height locks. Exact heights and integer rounding remain open. Separate publicly identifiable reserve outputs. No ICO. Test coins have no promised monetary value and do not migrate to Mainnet.

Одна монета равна 100 000 000 минимальных единиц. Эмиссия при целевом интервале — 26 280 000 LOL за 365 дней без учёта премайна. Премайн Mainnet: 800 000 LOL проекту и 200 000 LOL основателю. Резерв основателя разблокируется двенадцатью частями по высоте блоков; точные высоты и округление ещё не утверждены. ICO не предусмотрено.

## Proposed consensus invariants / Предлагаемые инварианты

- Canonical, versioned binary encoding; reject ambiguous or oversized encodings. Exact layout and byte order TBD.
- Each non-genesis block references its parent and commits to its transactions. Validate proof of work against the expected target, not a miner-selected target.
- Select only fully validated chains by cumulative work; support rollback and atomic UTXO updates on reorganization.
- Every ordinary input references an existing unspent output, satisfies its authorization and locks, and is spent at most once. Checked integer arithmetic only; output total cannot exceed input total.
- Exactly one coinbase per ordinary block; its outputs cannot exceed subsidy plus valid transaction fees. Enforce maturity on spending.
- Use reviewed Ed25519 libraries, domain-separated signing messages and network-specific identifiers. Never implement cryptographic primitives from scratch.
- Validate resource bounds before expensive operations. Mempool policy is separate from consensus.

Русский: блоки связываются хешами и содержат обязательство по транзакциям; проверяются ожидаемая сложность, накопленная работа, подписи, отсутствие двойных трат, баланс входов и выходов, награда и зрелость coinbase. Реорганизация должна атомарно обновлять UTXO. Форматы и точные алгоритмы ещё подлежат утверждению.

## Implementation stages / Этапы

1. Local prototype: deterministic block encoding, SHA-256 hashing, genesis fixture, mining and chain validation, persistence.
2. Consensus and ledger: target arithmetic, ASERT, cumulative work, UTXO, signatures, coinbase, reorg tests.
3. CLI wallet, mempool, peer networking, local Devnet.
4. Public Testnet, archive nodes, explorer/API, multisig and height/time locks; later pruned/light nodes and pool support.
5. Mainnet only after security gates and operational readiness.

## Open decisions / Открытые решения

- Single vs double SHA-256, header layout, transaction commitment and signature preimage.
- Genesis bytes, network IDs, timestamp rules, target bounds, ASERT anchor and half-life, work calculation and tie handling.
- Exact block byte limit (decimal or binary MB), integer widths and overflow rules for uncapped issuance.
- Address payload and prefixes, HD derivation, script/lock semantics, vesting schedule and reserve keys.
- P2P protocol limits, peer discovery, anti-DoS policy, database crash recovery, pruning and pool/ASIC compatibility.

These are not finalized consensus rules. No real funds should be accepted. Low SHA-256 hash rate exposes a new chain to reorganization and majority-hash attacks; independent review, adversarial testing, sustainable infrastructure and legal review remain Mainnet gates. No funded audit is currently available.

Это не окончательная спецификация консенсуса. Реальные средства принимать нельзя. Низкий хешрейт создаёт риск атак большинства. Независимый аудит, инфраструктура и юридическая проверка остаются условиями запуска Mainnet.
