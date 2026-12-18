# Переводы v2 / Regular transfers v2

Черновик для #25. Кодек доступен отдельно от Devnet v1. Он не активирует новые правила сети. Все числа без знака, старший байт первым. Предыдущие выходы не передаются с переводом. Их должен предоставить проверенный набор UTXO.

Draft for #25. The codec is separate from Devnet v1 and does not activate new network rules. Integers are unsigned big-endian. Previous outputs are omitted and must be resolved from trusted UTXOs.

| Порядок / Order | Формат / Format |
|---|---|
| Версия и вид / Version and kind | u32 = 2, u8 = 0 |
| Входы / Inputs | u32 N, N × (txid[32], index u32) |
| Выходы / Outputs | u32 M, M × (amount u64, length u32, [condition](POLICY_CODEC.md)) |
| Подписи / Proofs | N × (count u8, count × (key index u8, signature[64])) |

N и M положительные. На вход приходится от 1 до 16 подписей. Индексы ключей от 0 до 15 строго возрастают внутри группы. Лимит декодера 1 000 000 байт. Для блока нужно дополнительно учитывать заголовок, счётчик, награду и другие переводы. Успешное чтение не проверяет наличие входов, баланс, повторы трат, порог предыдущего выхода или подписи. Идентификатор транзакции и активация требуют отдельного согласования.

N and M are positive. Each input has 1–16 proofs with strictly increasing key indices from 0 to 15. The decoder limit is 1,000,000 bytes. Block accounting must also include the header, count, reward and other transactions. Parsing does not check input availability, balance, duplicate spending, previous thresholds or signatures. Transaction ID and activation require separate review.

```sh
cargo test --locked --test wire_v2
cargo +nightly-2026-12-16 fuzz run wire_v2 -- -max_total_time=30 -max_len=4608
```

## Проверка по снимку / Snapshot validation

[Snapshot::validate](../src/utxo_v2.rs) принимает непустой пакет независимых переводов. Вызывающий код предоставляет проверенные UTXO v2, идентификатор сети, высоту проверяемого блока и MTP его родителя. Сумма размеров переводов ограничена 1 000 000 байт до декодирования. Это предварительная проверка, для блока нужен отдельный учёт заголовка и остальных данных.

Валидатор отклоняет отсутствующие и повторные входы, нулевые суммы, превышение расходов, нарушения зрелости и блокировок, неверные подписи. Каждый перевод должен покрывать свои расходы. Разница сумм входов и выходов вычисляется в u128. Общая комиссия возвращается только после проверки всего пакета.

Снимок неизменяемый. Повторные траты отслеживаются в пределах одного вызова. Вызов не создаёт выходы, не применяет блок и не поддерживает расходование нового выхода из этого же пакета. Прототип не подключён к Devnet v1.

The caller supplies trusted v2 UTXOs, network ID, candidate height and parent MTP. The non-empty batch is limited to 1,000,000 serialized bytes before decoding. Block-level overhead requires separate accounting. Each independent transfer must balance on its own. Missing or repeated inputs, zero amounts, overspending, premature spends and invalid signatures are rejected. The total u128 fee is returned only after the entire batch succeeds.

The snapshot is immutable. Duplicate detection is scoped to a single call. No outputs are created, no block is applied and no same-batch child transactions are supported. Devnet v1 is unchanged.

```sh
cargo test --locked --test utxo_v2
```

Цель utxo_v2 проверяет два подписанных входа и один выход. Для произвольной суммы проверяются ноль, перерасход и точная комиссия. После подмены данных или повторной траты исходный перевод снова проверяется на том же снимке.

The utxo_v2 target checks two signed inputs and one output. It models zero amounts, overspending and exact fees. After mutation or replay, it rechecks the original spend on the same snapshot.

```sh
cargo +nightly-2026-12-16 fuzz run utxo_v2 -- -max_total_time=30 -max_len=25
```
