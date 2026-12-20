# Повторная проверка Devnet v2 / Draft v2 replay

## Границы применения

Chain::replay создаёт новую цепочку из локального Genesis. Источник — конечный поток блоков от высоты 1 в порядке возрастания. Перед каждым полным блоком записана его длина без префикса, u32 старшим байтом вперёд. Четыре байта обрамления относятся только к потоку. Они не участвуют в хеше и лимите блока. Это экспериментальный формат для тестов, не протокол P2P и не схема RocksDB.

Вызывающий код передаёт независимо проверенную контрольную точку (идентификатор сети, высота, хеш вершины) и текущее время в синтетической шкале Devnet. Нельзя брать контрольную точку из той же непроверенной копии истории. Старая, но согласованная пара истории и контрольной точки сама по себе не позволяет обнаружить откат к старому состоянию. В тесте с дочерним процессом хеш берётся из исходной цепочки, а канал передачи доверенный.

При чтении проверяется длина до выделения буфера. Каждый блок проходит append_at, включая PoW, время, Merkle, подписи и сумму награды. Первая ошибка прерывает восстановление. После ожидаемой высоты требуются чистый конец потока и совпадение хеша. Только после успеха можно заменить активную цепочку. Очередь переводов не восстанавливается. Повторная проверка занимает время, пропорциональное объёму работы по проверке блоков. В памяти остаются заголовки, UTXO и рабочие данные проверки.

## Scope and trust assumptions

Chain::replay creates a fresh chain from local genesis. Supply a finite reader of complete blocks starting at height one, each preceded by its byte length as a big-endian u32. The four-byte outer prefix is excluded from the length, block limit and hash. This test framing does not specify P2P or RocksDB layout.

Pass a separately trusted network ID, height and tip hash plus the current synthetic Devnet time. An old matching history and checkpoint cannot by themselves detect rollback. In the child process test the original chain provides the expected tip over a trusted pipe.

Lengths are checked before buffer growth. Every record passes normal append_at validation. Only clean EOF at the expected height and a matching tip return a replacement chain. Headers and UTXOs stay in memory. The mempool must be rebuilt separately. Disk durability, atomic storage transactions and crash recovery remain untested.

## Проверка прерванной записи / Interrupted file test

В disk_replay_after_writer_termination процесс записывает и синхронизирует полную копию с одним блоком и отдельный файл с половиной следующей записи. Родитель дожидается сигнала, принудительно останавливает процесс с открытыми файлами и заново открывает обе копии. Проверяется доступность первой копии и отказ на высоте 2 для второй. Это тест чтения файлов после остановки процесса. Он не моделирует потерю питания, автоматический выбор копии или запись транзакции RocksDB.

The writer syncs a complete one-block file and a separate file ending halfway through record two. The parent kills the writer with both files open, then checks full replay and the exact truncation error. This does not simulate power loss, automatic generation selection or RocksDB transactions.

replay_v2 проверяет короткие чтения, прерывание перед EOF, обрыв, изменение байта, лишние данные, неверную длину, сеть, высоту и вершину. / replay_v2 covers short reads, interruption before EOF, truncation, a bit flip, trailing data and incorrect lengths, network, height and tip.
