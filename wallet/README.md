# LOLCOIN · Предварительный формат адреса / Address preview

Это независимая утилита для открытых данных. Не вводите приватные ключи или seed-фразы. Она не создаёт кошелёк, не подписывает платежи и не задаёт правила сети. CLI локальных узлов продолжает использовать тестовые номера.

Временное предложение для испытаний — Bech32m, префикс `loldemo`, полезная нагрузка из 32 байт открытого ключа Ed25519. Проверка через условие 1 из 1 в ядре. Без шифрования и без права считать строку доказательством владения. Префикс и структура для реальных сетей не утверждены.

## Проверка / Reproduce

Из каталога wallet выполните следующие команды. Use only public keys. This standalone tool cannot hold funds or sign transactions.

```sh
cargo +1.100.1 run --locked -- encode d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
cargo +1.100.1 run --locked -- decode loldemo16adfsqvzky9t042tlmfujeq88g8wzuhnm2nzxfd0qgdx3ac82ydqnft5cz
cargo +1.100.1 run --locked --example genesis_preview
```

## Кандидат Genesis v2 / Candidate only

Нулевая предыдущая ссылка, пустой корень транзакций по действующей функции, версия 2, время 0, nonce 258, без награды. Использована текущая граница сложности Devnet. Вектор не изменяет конструкторы цепочки или базы данных. После согласования потребуется изолировать базы и проверить разделение доменов подписи.

Version 2, zero previous hash, empty tree, time zero, nonce 258, no reward. This vector uses the existing Devnet target and does not activate a network. The lab still shares v1 genesis. The 32-byte public-key format and demo prefix are provisional. No HD key management is included.

| Field | Hex |
|---|---|
| Header, 84 bytes | `000000020000000000000000000000000000000000000000000000000000000000000000ca072f40d7306991e52ea3fc8962580c8e6c6668e9b8f6d0228f5a6789e59c7000000000000000000000000000000102` |
| SHA-256 | `00bae9d78a77708065ab8901a948f05b7b88f9e523029918930f9fc41893c27a` |
