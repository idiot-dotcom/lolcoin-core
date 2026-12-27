# RocksDB · Devnet v2

Экспериментальный адаптер, отдельный пакет. Для сборки нужны Rust, C++, CMake и libclang. Из каталога storage запустить cargo test --locked --all-targets. Тесты создают временные базы. Для новой базы Store::create требует отсутствующий каталог. При открытии существующей базы Store::open требует независимую контрольную точку и время Devnet. При несовпадении данные приложения не перезаписываются. RocksDB при открытии может восстанавливать WAL и обновлять свои служебные файлы.

В режиме одного писателя сначала проверяем блок, затем пишем синхронный WriteBatch с WAL. Ключи schema, network и tip задают формат, сеть, высоту и хеш. Префиксы b и h с хешем хранят блок и заголовок. i с высотой хранит хеш. u с txid и индексом хранит высоту создания, флаг coinbase, сумму и условие. Числа записаны старшим байтом вперёд. Выходы, созданные и потраченные внутри блока, не попадают в пакет записи. При ошибке записи дальнейшая запись блокируется, в памяти остаётся последняя подтверждённая версия.

Восстановление повторно проверяет все блоки и сверяет индекс, заголовки, каждую монету и число ключей. База предназначена для доверенного локального диска. Открытие не защищено от произвольных файлов RocksDB, исчерпания ресурсов или отката вместе с внешней контрольной точкой. Потеря питания, миграции и реорганизации пока вне прототипа. Нет активации v2 или переноса монет v1.

## English

Isolated experimental crate. Install Rust, C++, CMake and libclang, then run cargo test --locked --all-targets from storage. Tests use temporary databases. Store::create refuses existing directories. Store::open needs an independently trusted checkpoint and Devnet time. RocksDB may perform WAL recovery and update internal files on open.

A single writer validates before a synchronous WAL-backed batch. Metadata keys schema, network and tip track format, network, height and hash. Prefixes b and h map hashes to blocks and headers, i maps height to hash and u maps outpoints to height, coinbase flag, amount and condition. Integers are big-endian. Outputs created and spent within a block are omitted from the write batch. A write error stops writes while memory retains the last acknowledged state.

Open replays blocks and verifies the index, headers, coins and key count. Trusted local files only. Malicious database files, resource exhaustion, rollback of both history and checkpoint, power loss, migrations and reorgs are outside this prototype. No v2 activation or v1 balance migration.

## Проверка ошибок / Fault tests

Временные базы проверяются на обеих ОС. Тест изменяет один байт отдельно в теле блока, заголовке и монете, проверяет отказ без ремонта, возвращает исходные данные и проверяет открытие. Сравнивайте замеры только в рамках одного профиля сборки. Время включает открытие и полную проверку.

В Linux отдельный тестовый бинарник использует обёртки линковщика только для синхронизации пронумерованного WAL временной базы. После первого подтверждённого блока процесс завершается перед синхронизацией второго, сразу после неё до возврата в RocksDB или получает EIO. До успешной синхронизации допустима только целая история из одного или двух блоков. После неё требуются оба блока. При EIO запись блокируется до переоткрытия. Это проверка аварии процесса, без отключения питания или имитации частичной записи секторов.

Temporary DB tests on both platforms change a single byte of a block, header or coin independently, assert rejection without repair and reopen after restoring the original. Compare timings within one build profile. Reopen includes full validation.

On Linux a separately linked test executable wraps sync calls for the numbered WAL of the temporary DB only. After the first acknowledged block, exit before sync of block two, exit immediately after successful sync before returning to RocksDB, or return EIO. Only a complete one- or two-block state is valid before sync. Both blocks are required after sync. EIO must stop further writes until reopen. These are process fault tests, not power loss or sector tear simulations.

## JournaledStore

Для новой базы JournaledStore::create создаёт отсутствующий корневой каталог с двумя базами RocksDB, db и journal. Не открывайте db через отдельный пишущий Store. Перед записью проверенного блока журнал синхронно сохраняет прежнюю вершину и ожидаемый хеш. После синхронной записи основной базы журнал фиксирует новую вершину. Любая ошибка записи останавливает дальнейшие записи. Закройте экземпляр и вызовите JournaledStore::open с текущим временем Devnet.

Запись журнала по ключу lolcoin/devnet-v2-draft1/checkpoint-1 содержит флаг u8, сеть (32 байта), высоту u64 BE и хеш вершины (32 байта). При флаге 1 добавлен хеш кандидата (32 байта). Допустимы только 0 и 73 байта либо 1 и 105 байт. Recovery::Clean означает отсутствие незавершённой операции. При NotApplied сохранена прежняя цепочка, при Applied проверены новый блок и его родитель. До завершения сверки блоков и UTXO журнал не обновляется. Блок повторно не отправляется. При несовпадении остановите работу и сохраните обе базы для анализа.

Для обеих баз требуется доверенный локальный диск. Запись журнала отделена от основной базы, но не защищает от совместного отката или потери диска. Формат экспериментальный, автоматического импорта старых баз нет. Отдельный сценарий Linux останавливает процесс после синхронизации намерения до записи основного блока.

For fresh roots only, JournaledStore::create creates sibling db and journal databases. Never write directly through a separate Store. Before committing a validated block, synchronously record the old checkpoint and candidate hash. After the main synchronous batch, confirm the new checkpoint. On write error stop, drop the writer and call JournaledStore::open with current Devnet time.

The checkpoint-1 record consists of a tag byte, network ID, big-endian u64 height and tip hash. Only tag 0 with 73 bytes or tag 1 with 105 bytes including a pending hash is valid. Clean means no pending intent. NotApplied verifies the old state. Applied also checks the new tip's parent. Reconciliation verifies all records before updating the journal and never resubmits the block. Preserve both databases on mismatch. Both directories share a trust boundary and cannot detect joint rollback or disk loss. No automatic migration. Linux also tests exit after intent sync before the main write.

## Проверка подтверждения и замеры / Confirmation and timing

Только в тестовом бинарнике Linux проверяем три дополнительные точки сбоя в журнале после успешной синхронизации основной базы. Остановка перед синхронизацией подтверждения или ошибка EIO допускает Clean либо Applied. После успешной синхронизации подтверждения требуется Clean. Во всех трёх случаях требуется новая вершина. Повторное открытие и добавление следующего блока проверяют возможность продолжать запись.

Оба режима на каждой ОС получают одинаковые 109 начальных блоков и 1 000 блоков с десятью зависимыми переводами в каждом. Очерёдность меняется на каждом блоке. Замеры append_at включают проверку и синхронную запись, исключают подпись, майнинг и построение эталона. p50 и p95 — значения на позициях 500 и 950 в упорядоченной тысяче измерений. Открытие с полной проверкой измеряется отдельно. Размер — сумма длин файлов в каталогах на момент проверки, включая обе базы в режиме с журналом. Результаты CI зависят от нагрузки на машину.

The Linux test binary injects three faults at final journal confirmation only after main WAL sync succeeds. Exit before confirmation sync or EIO permits Clean or Applied. Exit after successful confirmation sync requires Clean. All three require the new tip. Reopen, extend and reopen again to check continuity.

Both modes use identical 109 initial blocks followed by 1,000 blocks of ten dependent spends. First writer alternates. Timings include validation and synchronous persistence, excluding generation, signing and reference work. Percentiles use ranks 500 and 950 of 1,000 sorted samples. Full reopen is timed separately. Bytes are logical file lengths at inspection, including both tracked directories. CI timings depend on runner load.

## Режим базы / Storage mode

Исправление #35. Новые базы различаются по значению schema с суффиксом plain-2 или tracked-2. Открытие в другом режиме отклоняется даже при одинаковом Genesis. Старый формат storage-1 не указывает режим. При прямом открытии с внешней контрольной точкой он доступен только для чтения, append_at возвращает LegacyReadOnly. Продолжение записи через JournaledStore возможно при успешной сверке с существующим журналом. Автоматической смены формата нет. Перед обновлением сохраните копии обеих баз.

append_timed измеряет запись намерения, формирование и запись основного пакета и подтверждение. Таймеры не включают проверку блока. Ключи промежуточных выходов отсутствуют до и после блока, поэтому их запись и удаление пропускаются. Проверка переводов не меняется.

New schema suffixes plain-2 and tracked-2 enforce writer separation. Legacy storage-1 has no mode tag. Direct open with an external checkpoint permits inspection only and append_at returns LegacyReadOnly. A verified existing journal can continue writing through JournaledStore. No automatic migration. Preserve both databases before upgrading.

append_timed measures intent, main batch preparation and write, and confirmation separately from validation. Intermediate outputs are absent both before and after the block, so their puts and deletes are skipped without changing validation.

## Эксперимент смены ветки / Branch switch experiment (#36)

JournaledStore::consider получает полную историю без Genesis. При недавней развилке используются проверенные данные для отката. При меньшей или равной работе и при ошибке проверки записи нет. Для более тяжёлой ветки в журнале сохраняются старая и новая вершины с высотами (тег 2). Один синхронный WriteBatch меняет только расходящиеся части цепочек, изменённые UTXO и вершину. После ошибки записи требуется повторное открытие. При восстановлении принимается только одна из двух вершин после полной сверки базы. Старая версия не читает незавершённое намерение с тегом 2.

Проверка на Linux повторяет семь сбоев WAL для обычного добавления и замены 126 → 125. Это остановки процесса и ошибки ввода-вывода, физическое отключение питания не проверяется. Только малые локальные истории. Отключённые блоки не архивируются, очередь не сохраняется.

JournaledStore::consider can use recent reversible changes. Invalid, lighter or equal candidates leave storage unchanged. A heavier candidate first records both heights and tip hashes (tag 2). One synchronous batch updates the divergent suffixes, changed UTXOs and tip. Reopen after any write error. Recovery accepts only the old or new checkpoint after full verification. Older binaries cannot recover a pending tag 2.

Linux exercises seven WAL process exits or I/O errors for both append and the 126 → 125 switch. This does not test physical power loss. Small local histories only. Detached blocks are discarded, and the caller manages the volatile mempool.

## Недавние развилки / Recent forks

Для каждого принятого блока узел хранит затраченную работу, SHA-256 полных байтов блока и прежние значения затронутых выходов. Выход, созданный и потраченный в одном блоке, не попадает в историю отката. В памяти остаются до 4096 последних блоков и до 32 768 записей выходов суммарно. При открытии база по-прежнему проверяется с Genesis. История отката восстанавливается при этой проверке. Формат базы и журнала прежний.

Если точка привязки покрыта историей отката и кандидат укладывается в 4096 блоков, 4 000 000 байт и 32 768 суммарных записей созданных и потраченных выходов, узел откатывает только соответствующий участок в памяти. Он заново проверяет все присланные блоки и сравнивает суммы работ после общей точки. Перед возвратом переводов в очередь сверяются полные байты отключённых блоков. Только после подтверждённой записи изменения остаются в памяти. При ошибке диска требуется переоткрытие. Для более глубоких историй сохранена полная проверка. Сетевые ограничения действуют отдельно.

A volatile window holds at most 4096 accepted blocks and 32,768 changed outpoints. Opening the database rebuilds this window during the existing full verification. Covered anchors and candidates of at most 4096 blocks, 4,000,000 bytes and 32,768 created plus spent entries use reversible changes. Candidate validation is complete, while unchanged prefix blocks are not reread. A failed trial restores the previous UTXOs, headers and undo records. Uncertain writes still require reopening. Older anchors and larger candidates use full replay. Temporary undo is budgeted separately. Intra-block spends count toward both sides of that budget. Disk schema and consensus are unchanged.

References include [Bitcoin Core undo data](https://github.com/bitcoin/bitcoin/blob/v29.0/src/undo.h), [block disconnection](https://github.com/bitcoin/bitcoin/blob/v29.0/src/validation.cpp) and [rust-rocksdb WriteBatch](https://github.com/rust-rocksdb/rust-rocksdb/blob/master/src/write_batch.rs). LOLCOIN retains its existing journal and rebuilds undo data from validated local blocks.
