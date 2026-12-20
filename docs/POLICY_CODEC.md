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

## Подписи / Signing

[Модуль / Module](../src/policy_signing.rs) · [Тесты / Tests](../tests/policy_signing.rs)

Черновик для обычного перевода. Для каждого входа предыдущий выход берётся из доверенного UTXO. Хеш фиксирует сеть, порядок входов и выходов, суммы и полные условия. Индекс подписываемого входа добавляется к сообщению. Высота применения и MTP проверяются отдельно, поэтому подпись сохраняется при смене вершины цепочки, если остальные данные не изменились.

Draft regular transfer. Resolve previous outputs from trusted UTXOs. The digest covers the network, ordered inputs and outputs, amounts and complete conditions. The message adds the signing input index. Spend height and previous MTP are evaluated separately and may change without invalidating the signature.

Все числа без знака, старший байт первым. Строки ASCII без завершающего нуля. / All integers are unsigned big-endian. ASCII strings have no terminator.

```text
output = amount_u64 || condition_length_u32 || condition_bytes
input  = txid_32 || outpoint_index_u32 || previous_output
body   = input_count_u32 || inputs || output_count_u32 || outputs
digest = SHA256("LOLCOIN/POLICY-BODY/DRAFT1" || network_32 || body)
msg    = "LOLCOIN/POLICY-SIGN/DRAFT1" || digest || input_index_u32
```

Лимит тела подписываемых данных в этом эксперименте составляет 1 000 000 байт с предыдущими выходами. Проверка существования входов, баланса и двойной траты остаётся за вызывающим кодом. Формат транзакций Devnet v1 без изменений.

The experimental signing body budget is 1,000,000 bytes including previous outputs. The caller must validate input existence, balance and double spending. Devnet v1 encoding remains unchanged.

## Проверка DRAFT1 / DRAFT1 verification

В Linux нужны Python 3 и OpenSSL 3. Python независимо формирует сообщения двух входов с разными порогами. Rust сравнивает оба сообщения побайтно, проверяет три подписи OpenSSL и отклоняет их после искажения. Отдельный тест проверяет размер тела на границе миллиона байт. Fuzz-цель подписывает исходное сообщение, меняет одно поле или порядок элементов и требует отказа при повторном использовании подписей. Проверяется только авторизация. Генерируемые суммы не обязаны образовывать допустимый баланс.

Linux requires Python 3 and OpenSSL 3. Python independently constructs both input messages with different thresholds. Rust compares the bytes and verifies three OpenSSL signatures, then rejects corrupted proofs. A separate test checks the one-million-byte signing body boundary. The fuzz target signs the original message and requires rejection after one field or ordering change. It tests authorization only. Generated amounts need not balance.

```sh
cargo test --locked --test policy_signing
cargo +nightly-2026-12-16 fuzz run policy_signing -- -max_total_time=30 -max_len=32
```

## Контекст следующего блока / Next-block context

Chain::spend_context берёт высоту создания и признак coinbase из UTXO. Высота траты равна высоте вершины плюс один. Chain::median_time_past сортирует время последних 11 принятых заголовков или всей доступной истории, включая Genesis, если она короче. При чётном числе значений берётся верхняя медиана. Время кандидата и локальные часы в расчёт не входят.

Mempool::spend_context требует актуальную вершину, отклоняет занятый вход и учитывает выходы родителей в очереди. Такой выход получает высоту следующего блока. Отсутствующий выход возвращает None. Просмотр не резервирует входы. Условия DRAFT1 задаёт тест, и их проверка не включена в приём переводов или блоков v1.

Chain::spend_context reads creation height and coinbase status from the UTXO set. The spend height is tip height plus one. Chain::median_time_past uses the last 11 accepted timestamps or the shorter available history including Genesis, with the upper median for even counts. Neither candidate time nor local time enters the median.

Mempool::spend_context requires the current tip, rejects reserved inputs and includes unconfirmed parent outputs at the next height. Missing outputs return None. This read-only preview does not reserve inputs. Tests supply DRAFT1 conditions separately. Admission and block validation in v1 do not enforce them.

```sh
cargo test --locked --test policy_history
```
