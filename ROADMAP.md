# LOLCOIN · План разработки / Roadmap

[Спецификация / Specification](docs/SPECIFICATION.md) · [PR #11](https://github.com/idiot-dotcom/lolcoin-core/pull/11) · [CI](https://github.com/idiot-dotcom/lolcoin-core/actions)

## Текущие задачи / Current work

- [x] Цепочка заголовков Devnet, SHA-256 PoW, ASERT, MTP / Devnet header chain and validation
- [x] В ветке PR #37 подключены шестнадцать fuzz-целей и аудит двух Cargo.lock / Sixteen fuzz targets and two lockfile audits in PR #37
- [x] В PR #11 проверяются подписи Ed25519, комиссии и откат пакета UTXO / Isolated signature, fee and batch rollback checks in PR #11
- [x] [TASK-001](https://github.com/idiot-dotcom/lolcoin-core/issues/17) — принято для закрытой Devnet v2 / Approved for closed v2
- [x] [TASK-002](https://github.com/idiot-dotcom/lolcoin-core/issues/20) — принято для закрытой Devnet v2 / Approved for closed v2
- [x] Прототип проверки тела блока, декодер и Merkle / Block body checks, decoder and Merkle prototype
- [x] Локальная Devnet v1 без премайна, корень в заголовке / Local Devnet v1 with empty genesis and committed transactions
- [x] В PR #11 добавлены проверки эмиссии, комиссий и блока предельного размера / Issuance, fees and full block tests in PR #11
- [x] Локальный mempool для подтверждённых входов / Local mempool for confirmed inputs
- [x] Зависимые переводы и fuzz-тестирование очереди / Mempool dependencies and fuzz testing
- [x] Явная очистка очереди с сохранением зависимостей / Dependency-aware trimming
- [x] Автоматическое вытеснение с защитой предков / Automatic eviction with ancestor protection
- [x] [TASK-004](https://github.com/idiot-dotcom/lolcoin-core/issues/25) — изолированная проверка мультиподписи и блокировок / Standalone multisig and lock checks
- [x] Linux CI с OpenSSL 3 проверяет все 8 комбинаций подписантов для каждого порога из трёх. Fuzz-цель policy сверяет блокировки и подписи с отдельной моделью. / Linux CI requires OpenSSL 3 for all signer subsets at each threshold. The policy fuzz target checks locks and proofs against a separate model.
- [x] [Черновой кодек условий / Draft condition codec](docs/POLICY_CODEC.md) и fuzz-тест / and fuzz test
- [x] Прототип подписи условий всех входов и выходов / Draft signing of all input and output conditions
- [x] Сверка подписей DRAFT1 с Python и OpenSSL, fuzz-тест подмены полей / DRAFT1 Python and OpenSSL vectors and field mutation fuzzing
- [x] [Проверка контекста блокировок по истории Devnet / Devnet history lock previews](tests/policy_history.rs) — Chain, Mempool, MTP
- [x] [Экспериментальный кодек переводов v2 / Experimental v2 transfer codec](docs/WIRE_V2.md) и fuzz-тест / and fuzz test
- [x] [Проверка независимых переводов v2 по снимку UTXO / Validate independent v2 transfers against a UTXO snapshot](src/utxo_v2.rs)
- [x] Fuzz-тест UTXO v2 с проверкой комиссий и повторной траты / v2 snapshot fuzzing for fees and double spending
- [x] Экспериментальные txid v2 и атомарное применение зависимых переводов / Draft v2 txids and atomic application of ordered transfers
- [x] [Экспериментальный mempool v2 по снимку / Experimental snapshot-based v2 mempool](src/mempool/v2.rs)
- [x] [Нагрузочный тест подписанных блоков v2](tests/utxo_v2.rs) и [фаззинг полного блока](fuzz/fuzz_targets/block_v2.rs) подключены к CI / Signed v2 load and block fuzz tests wired into CI
- [x] [Тесты блоков v2](tests/utxo_v2.rs) для 999 999, 1 000 000 и 1 000 001 байта, зависимых переводов и отката / v2 block size boundaries, dependent spends and rollback tests
- [x] Windows CI — cargo test --locked --all-targets, проверка LF и CRLF / Native Windows tests and mixed line endings (#30)
- [x] [Независимый блок v2 на высоте 106](tests/block_v2_vectors.py) и тест подписей разных сетей / Independent Python and OpenSSL block vector and signing-domain isolation tests
- [x] [Повторная проверка истории v2](docs/V2_REPLAY.md) из конечного потока в памяти / Rebuild draft v2 state from a finite block stream
- [x] [Фаззинг повторной проверки](fuzz/fuzz_targets/replay_v2.rs) и проверка обрыва файла после остановки процесса / Replay fuzzing and interrupted file fixture
- [x] [#36 — сравнение веток](docs/BRANCH_WORK.md) и атомарная смена ветки в RocksDB / Atomic branch switch
- [x] [Откат до 4096 блоков в пределах лимита изменений UTXO](storage/README.md) без повторной проверки общего префикса / Bounded UTXO undo for up to 4096 blocks
- [x] [Сборки для стенда](node/README.md#сборки-для-стенда--devnet-builds) Windows и Linux, двусторонний платёж в изолированной IPv4-сети Linux / Tested debug binaries and two-way wallet transfers over isolated IPv4 on Linux
- [x] [Индекс заголовков альтернативных веток](node/README.md#forks) с повторной проверкой после перезапуска / Bounded side-branch header index with restart validation
- [x] Восстановление индекса и ограниченный откат до 4096 блоков (#56, #58) / Persistent fork index and bounded undo
- [x] Переключение на проверенное окно с большей работой до достижения удалённой вершины / Switch on a heavier validated prefix
- [ ] Глубокие развилки за пределами бюджета отката и тел / Forks exceeding the undo and body budgets
- [x] [RocksDB #32](storage/README.md) — атомарная запись, восстановление после сбоя и проверка на диске / Atomic persistence, crash recovery and disk tests
- [x] [Полные блоки v2](docs/WIRE_V2.md) — закрытая Devnet / Closed Devnet (#25)
- [x] Подключить закрытую Devnet к Chain / Closed Devnet chain integration
- [x] [Локальный узел и CLI](storage/LAB.md) — RocksDB, тестовые переводы и импорт истории / Local node, demo payments and bounded history import
- [x] [libp2p на одном компьютере](node/README.md) — обнаружение, обмен блоками и переводами, три процесса / Discovery, block and transfer exchange, three peers
- [x] [Локальная синхронизация диапазонами](node/README.md) и проверка расходящихся веток / Local range sync and partition recovery
- [x] Лимиты соединений, запросов и сообщений в локальной сети, изоляция разных запусков / Local connection, request and message limits and lab isolation
- [x] [Явный допуск по PeerId](node/README.md), отзыв и повторное подключение / Local opt-in pairing, revocation and identity replacement
- [x] Предварительная проверка заголовков и загрузка тел по работе / Headers-first sync and work-gated body downloads
- [x] Два независимых кошелька, откат и повторное подтверждение перевода / Independent wallets and payment recovery across reorg
- [ ] Защита внешней сети и продолжение глубоких веток / Public network safeguards and deep fork handling
- [x] [Закрытая Devnet v2](docs/CLOSED_V2.md) — отдельный Genesis, ID сети, база и домен подписи / Isolated genesis, storage and signing domain
- [x] Постоянный PeerId, адресная книга и переподключение на localhost / Persistent identity, peer book and loopback redial
- [x] Продолжение синхронизации с записанной страницы после перезапуска обоих узлов в частной сети / Resume private LAN sync from the committed page after both peers restart
- [x] Явный IPv4-адрес в частной сети / Opt-in private IPv4 listener and pinned dials
- [x] [Запуск с адресом кошелька и привязка соседа](node/README.md#два-компьютера--two-computers) / Wallet payout and peer pairing
- [x] [Локальный обозреватель](node/README.md#block-explorer) активной цепи с JSON и страницами переводов / Local active-chain explorer with paged transaction IDs
- [ ] Испытания на нескольких компьютерах / Multi-host trials
- [x] [Bech32m loldev](wallet/README.md) и адрес награды / Single-key payout address
- [x] [Кошелёк закрытой Devnet](node/README.md#devnet-wallet) — HD Ed25519, баланс, подпись, сдача и резервная копия / Devnet HD keys, balances, signing, change and backup
- [ ] Независимая проверка хранения секретов и отказоустойчивости / Independent wallet security and recovery review
- [ ] Интеграция, регрессия и ретест открытых дефектов / Integration, regression and defect retests

[src/policy.rs](src/policy.rs) принимает ровно M подписей по возрастающим индексам из N отсортированных уникальных ключей. Высота и MTP предыдущей цепочки проверяются включительно, зрелость награды дополнительно. Это эксперимент. Контекст можно получить из Chain и Mempool для следующего блока. Формат v1 не изменён.

The standalone experiment requires exactly M signatures in increasing index order over N sorted distinct keys. Spend height and previous-chain MTP are inclusive minima. Coinbase maturity applies independently. Chain and Mempool expose the next-block context. No v1 encoding or activation changes.


## Этапы / Stages

| № | Русский | English |
|---|---|---|
| 1 | Ядро и проверка безопасности заголовков | Header consensus and security checks |
| 2 | Транзакции, UTXO, coinbase, комиссии, mempool, multisig и блокировки | Transactions, UTXO, coinbase, fees, mempool, multisig and locks |
| 3 | RocksDB, восстановление, накопленная работа, форки, реорганизация и режимы узлов | Persistence, recovery, cumulative work, forks, reorgs and node modes |
| 4 | libp2p, синхронизация, защита сети и тесты нескольких узлов | Peer discovery, sync, network protection and multi-node tests |
| 5 | HD-кошелёк, Bech32m, переводы, резервные копии, CLI, ПК, браузер и телефон | HD wallet, addresses, transfers, backups, CLI, desktop, web and mobile |
| 6 | Соло-майнинг, пулы и награды | Solo mining, pools and rewards |
| 7 | Обозреватель, API, мониторинг, документация, LIP и обсуждения | Explorer, API, monitoring, documentation, proposals and discussions |
| 8 | Devnet, Testnet, нагрузка, независимый аудит и проверка экономики | Devnet, testnet, load testing, independent audit and economic review |
| 9 | Запуск Mainnet и постепенная децентрализация | Mainnet launch and gradual decentralization |

## Ближайший этап: ручной QA и настольные приложения / Next: physical QA and desktop tools

Владелец подтвердил два ПК с Windows в одной сети за одним роутером. Для ручного испытания владельцем порядок изменён: сначала готовый скачиваемый пакет Windows с графическими приложениями, затем локальный запуск на каждом ПК и только потом подключение сети. Разработка #36 и #42 и автоматические проверки продолжаются параллельно. Windows x64 — первый приоритет, Linux x64 — второй. Не открывать публичные порты и не изменять консенсус.

The owner confirmed two Windows PCs behind one router. Owner-led manual QA begins with a downloadable Windows GUI package, then local startup on each PC and only then private network pairing. Automated checks and #36/#42 development continue in parallel. Windows x64 first, Linux x64 next. No public listeners or consensus changes.

- [ ] P0 · [#42](https://github.com/idiot-dotcom/lolcoin-core/issues/42) — ручное испытание на двух реальных ПК в частной сети по [инструкции и чек-листу](docs/DEVNET_TWO_PC_QA.md): одинаковые сборки, независимые кошельки, награды, два перевода, совпадение tip и балансов, перезапуск, восстановление связи, отзыв и фиксация результатов. / Two physical PCs, private LAN, evidence recorded.
- [ ] P0 · [#62 — LOLCOIN Wallet](https://github.com/idiot-dotcom/lolcoin-core/issues/62) — отдельный настольный GUI: адрес, доступный/незрелый/зарезервированный/неподтверждённый баланс, отправка и комиссия, история и состояние узла, создание/блокировка/резервирование/восстановление зашифрованного кошелька. / Minimal desktop wallet with verified state, payments and recovery.
- [ ] P0 · [#61 — LOLCOIN Miner](https://github.com/idiot-dotcom/lolcoin-core/issues/61) — отдельный настольный GUI для solo CPU: явный запуск/остановка, адрес награды, ограничение потоков, измеряемый хешрейт, блоки, награды, сложность, состояние узла и журнал. / Minimal desktop miner with explicit controls and measured metrics.
- [ ] P0 · Общий защищённый локальный интерфейс к существующему узлу/ядру; GUI не дублируют консенсус, подписи или UTXO, не публикуют сетевой RPC и не передают пароли через аргументы/логи. Рассмотреть Rust + egui/eframe после оценки лицензий, зависимостей и сборки. / Reuse core via protected local interface; evaluate toolkit, avoid public RPC and secret exposure.
- [ ] P0 · CI-сборки Wallet, Miner и Node под Windows/Linux: согласованная версия дерева, SHA-256, инструкции, отсутствие секретов, целевые автоматические и ручные проверки на двух ПК. / Matching tested artifacts and manual QA.
- [ ] P0 · [PR #65](https://github.com/idiot-dotcom/lolcoin-core/pull/65) — первый скачиваемый Windows x64 ZIP из успешного GitHub Actions: LOLCOIN-Wallet.exe, LOLCOIN-Miner.exe и lolcoin-node.exe рядом, без установки Python/Rust; зафиксировать версию и SHA-256 каждого файла, инструкции и отсутствие секретов. Упаковка PyInstaller предложена в PR; дождаться реального успешного запуска обоих EXE в CI и проверить доступность артефакта. / First downloadable Windows ZIP with both launchers and adjacent node, no runtime installation; verify frozen GUI smoke and artifact. Не считать неподписанный пакет полноценным установщиком / Unsigned QA bundle, not a production installer.
- [ ] P0 · После успешной сборки владелец скачивает один и тот же пакет на оба ПК, проверяет хеши, распаковывает и запускает Wallet/Miner по очереди локально, не меняя сеть. Затем выполняется #42: закрытый LAN, независимые кошельки, майнинг, двусторонний платёж, синхронизация и перезапуск. / Download matching bundle, local GUI smoke on both PCs, then private LAN manual trial.
- [ ] P0 · Довести #61/#62 до критериев приёмки: реальные хешрейт/сложность, управление потоками и остановка майнера, история и подтверждения транзакций, защищённый локальный интерфейс. Первая версия использует два EXE для двух представлений общего приложения/узла; не считать задачи закрытыми до полного выполнения критериев. / Finish measured miner metrics, controls, wallet history and confirmation tracking; shared-shell MVP is not completion.
- [ ] P1 · Закрыть критические дефекты #36/#42, проверить безопасность и отказоустойчивость кошелька независимо; только затем переходить к публичному Testnet. / Resolve blockers and independently review security before public Testnet.
- [ ] P1 · API и обозреватель, мониторинг, полноценный solo mining, затем пулы; мобильный и браузерный кошельки после настольного этапа. / API, explorer, monitoring, production mining, pools and later mobile/web.

Приоритет дизайна: функциональность, точность данных, читаемость, минимальный интерфейс. Не показывать фиктивные метрики. Не считать desktop/физический стенд готовым по результатам CI без соответствующих проверок. / Functional, truthful, minimal UI; do not mark physical or desktop QA complete on CI alone.

Открытые критические дефекты блокируют переход к следующему этапу. Локальные тестовые монеты не переносятся в другие сети.

Open critical defects block progression. Local demo rewards never migrate to other networks.
