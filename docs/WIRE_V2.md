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

[Snapshot::validate](../src/utxo_v2.rs) принимает непустой пакет переводов в порядке зависимостей. Вызывающий код предоставляет проверенные UTXO v2, идентификатор сети, высоту проверяемого блока и MTP его родителя. Сумма размеров переводов ограничена 1 000 000 байт до декодирования. Это предварительная проверка, для блока нужен отдельный учёт заголовка и остальных данных.

Валидатор отклоняет отсутствующие и повторные входы, нулевые суммы, превышение расходов, нарушения зрелости и блокировок, неверные подписи. Каждый перевод должен покрывать свои расходы. Разница сумм входов и выходов вычисляется в u128. Общая комиссия возвращается только после проверки всего пакета.

Снимок неизменяемый. Повторные траты отслеживаются в пределах одного вызова. Для проверки потомков учитываются временные выходы родителей. Прототип не подключён к Devnet v1.

The caller supplies trusted v2 UTXOs, network ID, candidate height and parent MTP. The non-empty batch is limited to 1,000,000 serialized bytes before decoding. Block-level overhead requires separate accounting. Each transfer must balance on its own. Missing or repeated inputs, zero amounts, overspending, premature spends and invalid signatures are rejected. The total u128 fee is returned only after the entire batch succeeds.

The snapshot is immutable. Duplicate detection is scoped to a single call. Temporary parent outputs are available to later children during validation. Devnet v1 is unchanged.

```sh
cargo test --locked --test utxo_v2
```

Цель utxo_v2 проверяет два подписанных входа и один выход. Для произвольной суммы проверяются ноль, перерасход и точная комиссия. После подмены данных или повторной траты исходный перевод снова проверяется на том же снимке.

The utxo_v2 target checks two signed inputs and one output. It models zero amounts, overspending and exact fees. After mutation or replay, it rechecks the original spend on the same snapshot.

```sh
cargo +nightly-2026-12-16 fuzz run utxo_v2 -- -max_total_time=30 -max_len=25
```

## Экспериментальный txid и применение / Draft txid and application

```text
txid = SHA256("LOLCOIN/TX-BODY/V2" || network_id[32] || body)
```

Метка ASCII без завершающего нуля. Тело от версии до конца последнего выхода включительно. Группы подписей и их счётчики исключены. Для Merkle используются полные байты с подписями. Проверка этого свойства в тесте не активирует v2 в блоках v1.

apply_batch принимает те же данные, что и предварительная проверка, и изменяемый набор UTXO v2. Дочерний перевод следует за родителем. Новые выходы получают высоту пакета и не являются coinbase. Проверяются все подписи, комиссии и коллизии выходов до записи. Ошибка сохраняет исходный набор. Промежуточный выход, потраченный внутри пакета, не попадает в итоговое состояние. Гарантия относится к памяти процесса, хранение на диске пока не реализовано.

The ASCII tag has no terminator. The body spans the version through the final output, excluding proof groups and counts. Merkle tests use full signed bytes. No v1 block rules change.

apply_batch takes a mutable v2 UTXO set. Parents precede children. New outputs use the supplied height and are not coinbase. All signatures, fees and collisions are checked before committing. Errors preserve the original set. Intermediate outputs spent within the batch never reach the final state. Atomicity is in memory only.

## Очередь v2 / V2 mempool

mempool::v2::Mempool работает с неизменяемым снимком UTXO v2. После изменения вершины вызывающий код должен предоставить новый снимок той же сети через refresh до дальнейшего использования. Если исходный набор нужно изменить на месте, сначала освободите заимствование. Автоматической подписки на Chain нет.

Родитель поступает первым. Очередь проверяет условия и подписи до резервирования входов. Конфликт входов или повтор txid отклоняется. Для выбора и вытеснения обе версии используют одинаковую комиссию за байт и порядок зависимостей. Бюджет select относится к переводам после вычета накладных расходов блока вызывающим кодом. Перед применением требуется повторная проверка пакета. После подтверждения родителя его потомок может остаться в очереди. Отчёт refresh содержит причину отказа при повторном приёме, статус подтверждения проверяется отдельно.

mempool::v2::Mempool borrows an immutable v2 UTXO snapshot. Call refresh with a fresh snapshot of the same network after a tip change before using the pool again. Release the borrow before mutating the source set in place. There is no automatic Chain subscription.

Submit parents first. Admission checks conditions and proofs before reserving inputs. Conflicts and duplicate txids are rejected. Both pool versions share fee-rate ordering and dependency-aware eviction. The caller deducts block overhead from the selection budget and revalidates the selected batch before application. A child can survive parent confirmation. Refresh reports readmission failures, not confirmation status.

## Полный блок / Full block draft

Только devnet::v2::Chain. После общего пустого Genesis заголовок имеет версию 2. Каждый элемент тела начинается с длины u32 без учёта самой длины. До конца блока идут одна награда и ноль или более переводов. Первая запись содержит версию u32 = 2, вид u8 = 1, высоту u64, сумму u64 и одно условие до конца записи. Txid награды равен SHA-256 от ASCII LOLCOIN/COINBASE/V2/DRAFT1, идентификатора сети и записи без длины. Индекс выхода 0. Merkle использует алгоритм v1 по полным записям без длин. Лимит включает заголовок и все длины. При отборе из очереди учитывайте ещё 4 байта на каждый перевод.

Only devnet::v2::Chain accepts these test blocks. After the shared empty genesis, use header version 2. Frame each record with its u32 byte length excluding the prefix. Read one reward then zero or more signed transfers to EOF. Reward fields are u32 version 2, u8 kind 1, u64 height, u64 amount and one condition consuming the remainder. Hash ASCII LOLCOIN/COINBASE/V2/DRAFT1 followed by network ID and unframed reward with SHA-256 for output index zero. Use the v1 Merkle algorithm on complete unframed records. The block limit includes the header and all length prefixes. Budget four extra bytes per selected transfer.

Предложение для согласования — оставить v1 без изменений. Для отдельной тестовой сети до запуска утвердить отдельный Genesis и домен сети, формат награды, поддержку нескольких выходов и правила перехода. Миграция UTXO отсутствует.

Activation proposal pending approval. Keep v1 unchanged. Before launching a separate test network agree on distinct genesis and network domain, reward layout, multiple payouts and transition rules. No UTXO migration.
