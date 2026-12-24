# Закрытая Devnet v2 / Closed Devnet v2

Решение владельца от 22 декабря 2026 года касается только закрытой Devnet v2. По умолчанию используется loopback, для частного сегмента предусмотрен явный параметр --lan. Активация Testnet и Mainnet в решение не входит.

Owner-approved for closed Devnet only. Loopback by default, optional private LAN. No Testnet or Mainnet activation.

## Начальное состояние / Chain identity

| Field | Hex |
|---|---|
| Header, 84 bytes | `000000020000000000000000000000000000000000000000000000000000000000000000ca072f40d7306991e52ea3fc8962580c8e6c6668e9b8f6d0228f5a6789e59c7000000000000000000000000000000102` |
| SHA-256 | `00bae9d78a77708065ab8901a948f05b7b88f9e523029918930f9fc41893c27a` |

- #20, #42. Версия 2, предыдущий хеш из 32 нулевых байт, пустой корень по функции Merkle, время 0, nonce 258. SHA-256 заголовка в прямом порядке байтов задаёт network_id. Пустой набор UTXO, награда с высоты 1. 50 LOL, зрелость 100 блоков. Время START_UNIX задаёт общее начало отсчёта часов участников и не меняет заголовок.
- #17, #25. [Подписи](POLICY_CODEC.md) Ed25519 DRAFT1 включают network_id в хеш тела, предыдущие суммы и условия, индекс входа в сообщении. Порог от 1 до N, N до 16. Минимальная высота проверяется по включающему блоку, время по MTP родителя, равенство допускается. [Формат v2](WIRE_V2.md) определяет txid без групп подписей и Merkle по полным записям. Для закрытой сети указание на совместный Genesis в старых документах относится только к лаборатории.
- #36. Работа Genesis 0. Работа принятого блока равна floor(2^256 / (target + 1)). Сумма BigUint. Переключение только при строго большей проверенной работе. В пределах [окна отката](../storage/README.md) достаточно проверки продолжения с указанной точки. Вне окна узел проверяет обе истории и ищет общего предка двоичным поиском.
- #42. Отдельные каталог, маркер, network_id журнала и базы, ключ транспорта, список соседей и протокол /lolcoin/closed/v2/1. Не импортировать ключи, состояния, балансы и базы лаборатории. [Запуск](../node/README.md).
- Адрес одиночного ключа без блокировок — Bech32m, HRP loldev, 32 байта открытого ключа Ed25519. Мультиподпись не кодируется таким адресом.

## Implementation boundaries

The 84-byte header hash is the network ID in wire order. Height zero has no coins or work. Signed transfers bind the ID, previous amounts and policies, and the signing input index. The block commits to full signed records. Equal work retains the current tip. The node selects the origin before journal recovery and rebuilds both branches from that origin. No transfer of state from the old lab. Mining accepts a public payout address. Wallet secrets and physical multi-host trials are separate work.

## Технические ориентиры / References

- [Bitcoin Core v29.0](https://github.com/bitcoin/bitcoin/blob/v29.0/src/net_processing.cpp) tracks in-flight requests and bounds download windows. [Chain index](https://github.com/bitcoin/bitcoin/blob/v29.0/src/chain.h) and [validation](https://github.com/bitcoin/bitcoin/blob/v29.0/src/validation.cpp) separate work, ancestry and activation. LOLCOIN still validates complete blocks.
- [rust-libp2p](https://github.com/libp2p/rust-libp2p/blob/v0.57.1/examples/relay-server/src/main.rs) supports an existing transport identity. This node generates a random key and never persists discovered neighbors automatically.
- [BIP-350](https://github.com/bitcoin/bips/blob/master/bip-0350.mediawiki) supplies the checksum. [Rust Bitcoin](https://github.com/rust-bitcoin/rust-bitcoin/blob/bitcoin-0.32.7/bitcoin/src/address/mod.rs) distinguishes network checks from parsing. LOLCOIN uses its own Ed25519 payload.
