# RocksDB · Devnet v2

Экспериментальный адаптер, отдельный пакет. Для сборки нужны Rust, C++, CMake и libclang. Из каталога storage запустить cargo test --locked --all-targets. Тесты создают временные базы. Для новой базы Store::create требует отсутствующий каталог. При открытии существующей базы Store::open требует независимую контрольную точку и время Devnet. При несовпадении данные приложения не перезаписываются. RocksDB при открытии может восстанавливать WAL и обновлять свои служебные файлы.

В режиме одного писателя сначала проверяем блок, затем пишем синхронный WriteBatch с WAL. Ключи schema, network и tip задают формат, сеть, высоту и хеш. Префиксы b и h с хешем хранят блок и заголовок. i с высотой хранит хеш. u с txid и индексом хранит высоту создания, флаг coinbase, сумму и условие. Числа записаны старшим байтом вперёд. Удаления идут последними для трат в том же блоке. При ошибке записи дальнейшая запись блокируется, в памяти остаётся последняя подтверждённая версия.

Восстановление повторно проверяет все блоки и сверяет индекс, заголовки, каждую монету и число ключей. База предназначена для доверенного локального диска. Открытие не защищено от произвольных файлов RocksDB, исчерпания ресурсов или отката вместе с внешней контрольной точкой. Сохранение независимой контрольной точки, сбой во время нативной записи, потеря питания, миграции и реорганизации пока вне прототипа. Нет активации v2 или переноса монет v1.

## English

Isolated experimental crate. Install Rust, C++, CMake and libclang, then run cargo test --locked --all-targets from storage. Tests use temporary databases. Store::create refuses existing directories. Store::open needs an independently trusted checkpoint and Devnet time. RocksDB may perform WAL recovery and update internal files on open.

A single writer validates before a synchronous WAL-backed batch. Metadata keys schema, network and tip track format, network, height and hash. Prefixes b and h map hashes to blocks and headers, i maps height to hash and u maps outpoints to height, coinbase flag, amount and condition. Integers are big-endian. Deletes follow inserts to remove intermediate outputs. A write error stops writes while memory retains the last acknowledged state.

Open replays blocks and verifies the index, headers, coins and key count. Trusted local files only. External checkpoint durability, malicious database files, resource exhaustion, rollback of both history and checkpoint, mid-write crashes, power loss, migrations and reorgs are outside this prototype. No v2 activation or v1 balance migration.
