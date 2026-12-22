# Адреса закрытой Devnet / Closed Devnet addresses

Bech32m с префиксом loldev. Полезная нагрузка — открытый ключ Ed25519, 32 байта, выход 1 из 1 без блокировок. Команды принимают только открытые данные. Не передавайте закрытые ключи или seed-фразы. Пример использует публичный тестовый вектор, не направляйте на него награды.

Public data only. This CLI cannot sign or store secrets. Never mine to this public test vector.

```sh
cargo run --locked -- encode d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
cargo run --locked -- decode loldev16adfsqvzky9t042tlmfujeq88g8wzuhnm2nzxfd0qgdx3ac82ydq2mkmrr
cargo run --locked --example genesis_preview | python3 verify.py
```

[Параметры сети / Network](../docs/CLOSED_V2.md)
