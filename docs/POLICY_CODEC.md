# Условие выхода / Output condition

Эксперимент для [TASK-004](https://github.com/idiot-dotcom/lolcoin-core/issues/25). Версия относится только к кодеку. Правила Devnet v1, транзакции и Genesis не меняются.

Standalone experiment for TASK-004. The version belongs to this codec only. Devnet v1 rules, transactions and Genesis remain unchanged.

| Байт / Offset | Размер / Bytes | Поле / Field |
|---|---:|---|
| 0 | 1 | Версия / Version 1 |
| 1 | 1 | Порог / Threshold M |
| 2 | 1 | Число ключей / Key count N |
| 3 | 8 | Минимальная высота траты / Minimum spend height |
| 11 | 8 | Минимальный MTP предыдущей цепочки / Minimum previous-chain MTP |
| 19 | 32 × N | Ключи Ed25519 / Ed25519 keys |

Предложение для проверки. 1 ≤ M ≤ N ≤ 16. Числа без знака, старший байт первым. Ноль означает отсутствие соответствующей блокировки. Явное Some(0) отклоняется. Ключи упорядочены строго по возрастанию байтов. Длина ровно 19 + 32 × N. Подписи, сумма и контекст траты сюда не входят. До интеграции требуется согласовать лимит, формат транзакции и подписываемые данные.

Proposed constraints for testing. 1 ≤ M ≤ N ≤ 16. Integers are unsigned big-endian. Zero means no lock. Explicit Some(0) is rejected. Keys must be in strictly increasing byte order. Length is exactly 19 + 32 × N. Signatures, amount and spend context are outside this encoding. The limit, transaction format and signing commitments require review before integration.

```sh
cargo test --locked --test policy_codec
cargo +nightly-2026-12-16 fuzz run policy_codec -- -max_total_time=30 -max_len=532
```
