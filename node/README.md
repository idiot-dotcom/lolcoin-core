# LOLCOIN · Три локальных узла / Three local peers

## Сборки для стенда / Devnet builds

В GitHub Actions откройте успешный запуск **Local node** для проверенной версии проекта. В разделе Artifacts выберите `lolcoin-devnet-debug-ubuntu-24.04` или `lolcoin-devnet-debug-windows-2022`. Срок хранения 14 дней. Для обоих узлов используйте один запуск. В архиве лежит проверенная отладочная сборка без кошельков и баз данных. Это экспериментальный стенд. Сборка не подписана.

После распаковки сравните SHA-256 файла с выводом шага **Package the tested Devnet executable** в GitHub Actions. В Linux выполните `sha256sum -c SHA256SUMS`, затем `chmod +x lolcoin-node`. В PowerShell выполните `Get-FileHash .\\lolcoin-node.exe -Algorithm SHA256`. В командах ниже укажите путь к программе. Для закрытой сети начните с раздела **Devnet wallet**, затем перейдите к **Private LAN**.

Use both debug binaries from the same successful, trusted Local node run. Check the executable against the SHA-256 in the packaging log. BUILD.txt identifies the Git tree. Artifacts are unsigned and expire in 14 days. Use disposable Devnet keys only.

## Лаборатория по умолчанию / Default lab

Только изолированные испытания на одном компьютере. Ключи участников публичны, они зависят от номера порта. Не используйте реальные средства, секреты или важные базы. В прототипе общий Genesis с v1. Это не активация сетевой Devnet. Транспортные PeerId создаются заново при старте.

Из каталога node с Rust 1.100.1, LLVM, libclang, C++ и Python 3 выполните

```sh
cargo +1.100.1 build --locked
python cluster.py
```

Сценарий создаёт три временные базы. Проверяет обмен адресами через промежуточный узел, доставку подписанных транзакций и восстановление связи после остановки и перезапуска. Временные базы удаляются после завершения сценария.

Для ручного запуска откройте три терминала PowerShell в node. Вычислите один раз `$start = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - 9000`. Скопируйте полученное число во все терминалы как значение $start и сохраните для повторного запуска. Выполните по одной команде на терминал

```powershell
.\target\debug\lolcoin-node.exe --local-demo alice 39000 $start
.\target\debug\lolcoin-node.exe --local-demo bob 39001 $start 39000
.\target\debug\lolcoin-node.exe --local-demo carol 39002 $start 39001
```

На первом введите `mine 100`, дождитесь совпадения `status` и введите `pay 39002`. Когда на втором появится `pending=1`, выполните на нём `mine 1`. Сравните `tip` в трёх терминалах. Выход по `quit`. Неподтверждённая очередь не сохраняется.

## Синхронизация по частям

Для синхронизации обновите все узлы вместе. Лаборатория использует `/lolcoin/local/v2/draft1/3`, закрытая Devnet — `/lolcoin/closed/v2/2`. Старые версии обмена несовместимы. Формат базы, ключи, Genesis и правила блоков сохранены.

Узел находит общую точку и сначала загружает до 128 заголовков за запрос. Для каждого проверяет версию, связь с родителем, ASERT, PoW, медиану времени и ограничение будущего времени. Работу обеих веток считает локально. При равной или меньшей работе тела не запрашиваются. В журнале `headers ... skip` означает отказ от загрузки, `headers ... fetch` — переход к проверке полных блоков.

Для обычного продолжения узел закрепляет конец окна и сверяет хеш каждого заголовка при загрузке до 32 полных блоков за ответ. Ветка с расхождением проверяется по заголовкам до закреплённой вершины и публикуется за одно переключение после полной проверки блоков. Смена локальной вершины другим источником, обрыв связи или несовпадение данных сбрасывают запрос.

Ограничения от выбранной общей точки — до 4096 заголовков с каждой стороны развилки и до 4 000 000 байт тел конкурирующей ветки на соседа. Заявленная высота удалённой вершины сама по себе не ограничивает загрузку. Как только проверенное окно заголовков набирает строго больше работы, узел запрашивает соответствующие тела, проверяет их и атомарно переключается. Остаток загружается как продолжение. Если в пределах лимитов более тяжёлое окно не найдено или его тела не помещаются в бюджет, переключения нет. Это ограничение прототипа, не правило консенсуса. Для недавних развилок применяется [откат UTXO](../storage/README.md), для остальных — полная перепроверка. Файловый импорт и экспорт не менялись.

## Ограничения соединений

Узел принимает только локальные подключения. Одновременно разрешено восемь установленных соединений, из них до шести входящих, и одно соединение на PeerId. На стадии подключения допускается до четырёх входящих и четырёх исходящих попыток на весь узел. Пауза перед повторным подключением к тому же порту — четыре секунды. Для обнаруженных портов соединение начинает участник с большим номером, для явно указанного начального узла порядок не важен.

В простое между запросами к одному соседу проходит не менее 800 мс. При продолжении проверенной загрузки интервал сокращается до 350 мс. Таймер проверяет готовность каждые 100 мс. Для каждого соседа допускается один незавершённый запрос. После разрыва узел продолжает прямое расширение цепочки от последней записанной страницы. Незавершённое переключение ветки не публикуется.

За скользящую секунду узел обрабатывает до четырёх запросов от одного соседа и до 24 суммарно. При превышении лимита он возвращает пустой ответ до чтения истории. Смена PeerId не обнуляет общий счётчик. Если время старта или идентификатор сети не совпадают, при получении запроса узел разрывает соединение. Эти ограничения не меняют правила проверки блоков.

## Явный допуск соседей

В двух терминалах с одинаковым $start запустите по одному процессу. Используйте отдельные каталоги и свободные порты.

```powershell
.\target\debug\lolcoin-node.exe --local-demo left 39010 $start --paired
.\target\debug\lolcoin-node.exe --local-demo right 39011 $start --paired
```

В строке `ready` каждого процесса найдите значение `peer=`. Сверьте идентификаторы непосредственно в терминалах. В командах замените LEFT_ID и RIGHT_ID на эти значения.

1. Слева выполните `trust RIGHT_ID`, справа — `trust LEFT_ID`.
2. Справа выполните `connect 39010 LEFT_ID`. На обеих сторонах проверьте `status`. После подключения ожидается `peers=1`.
3. Слева выполните `mine 2` и дождитесь одинаковых вершин. Затем `revoke RIGHT_ID` слева разорвёт связь.
4. После перезапуска сравните новые PeerId, удалите устаревшие разрешения у работающего соседа и повторите допуск.

В этом режиме нет автоматического подключения и пересылки списка портов. Разрешения хранятся только в памяти. Один и тот же каталог или порт не сохраняет транспортную идентичность. Ключи подписания тестовых переводов по-прежнему публичны. Команда trust относится к транспорту и не подтверждает право тратить монеты.

## Scope

Local trusted processes only. No real funds. Each participant's signing key is public. TCP on 127.0.0.1, ports 39000–39031, Noise, Yamux and CBOR request/response. A seed introduces other local ports. A fresh transport identity is generated per process. Idle polls are spaced by at least 800 ms. A verified download cursor permits the next request after 350 ms, checked on a 100 ms timer with one request outstanding per peer. The lab uses draft1/3 and closed Devnet uses /lolcoin/closed/v2/2. Upgrade peers together. The node verifies up to 128 headers per request using local consensus checks, then fetches bodies only for strictly heavier candidates. Each block header must match the preview. Extensions commit by page, forks in a single validated switch. Each body page is limited to 32 blocks and 1,000,004 framed bytes. Fork staging permits 4096 headers on either side of the selected anchor and 4 MB of candidate block data. Failed requests reset staging. Recent forks use bounded UTXO undo. The advertised tip may be further away than the staging limit. A verified window with strictly greater work can be committed after body validation and the remainder fetched as ordinary extensions. Forks that cannot win within the header and body budgets still require operator intervention.

The transport admits eight connections, at most six inbound and one per PeerId. Pending outgoing and incoming limits are four each. Retry delay is four seconds per port. Discovered pairs dial from the higher port to the lower one. The seed can be in either direction. CBOR read limits are 16 KiB per request and 1,300,000 bytes per response. A rolling one-second window permits four requests per peer and 24 overall before history lookup. Disconnects leave the global window intact. Mismatched lab requests disconnect the peer. These are local resource limits, not consensus rules.

Use --paired instead of a seed port to start with an empty allowlist. Compare the PeerIds from both ready lines through a trusted channel. Enter trust OTHER_ID on each side, then connect OTHER_PORT OTHER_ID on one side. A dial pins the expected PeerId and uses a fresh outgoing TCP port. Revoke with revoke OTHER_ID. Both the allowlist and the transport identity are ephemeral. Discovery and automatic dials are disabled in paired mode. Payment keys remain public.

Build and run cluster.py as above. For manual testing, use the same numeric start (Unix time minus 9000 seconds) in three shells and the commands above. Mine 100 blocks on the first node, wait for matching status, then pay 39002. Mine one block on the second after it shows pending=1. Check all three tips and quit.

## Закрытая Devnet v2 / Closed Devnet v2

Сборка из node. Запускайте каждый процесс со своим новым закрытым каталогом, портом 39000–39031 и адресом [loldev](../wallet/README.md) под вашим контролем. Укажите одинаковое время запуска в Unix-секундах. По умолчанию используется 127.0.0.1.

```text
lolcoin-node --devnet-v2 DIR PORT START_UNIX LOLDEV_ADDRESS
```

Сверьте PeerId отдельно. На каждой стороне выполните `trust ID`, затем `remember PORT ID` с портом и идентификатором второго узла. Проверьте `known` и `status`. После соединения выполните `mine 2` на одной стороне и сравните вершины. `revoke ID` удаляет постоянное разрешение и отключает соседа. Одиночный trust действует до остановки процесса. Команда pay по номеру порта отключена.

Режим `--local-demo DIR PORT START_UNIX --profile` добавляет такую же адресную книгу старой лаборатории. Режим --paired остаётся временным. Файл local-transport/identity.pb содержит незашифрованный закрытый ключ транспорта. Ограничьте доступ к каталогу текущим пользователем до запуска, особенно на Windows, где наследуются ACL. Не публикуйте каталог, не храните в синхронизируемой папке. При повреждении профиля остановите узел и восстановите собственную проверенную копию. После ошибки записи проверьте peers и peers.new до перезапуска.

Use fresh private directories, the same start time and your own payout address. Verify PeerIds independently, then trust and remember each other. Only remembered peers survive restart and are retried. Revoke removes the pin. Protect the unencrypted transport key with owner-only directory permissions, including inherited Windows ACLs. Remote listening requires --lan. No port payments or wallet key management in closed mode.

## Два компьютера / Two computers

Используйте только изолированную частную сеть /24. Ограничьте входящий TCP адресом второго компьютера. Не открывайте порт в интернет. Распакуйте проверенную сборку на каждом компьютере. Откройте терминал в отдельной приватной папке без облачной синхронизации. Укажите полный путь к программе, если она находится в другой папке.

1. На каждом ПК создайте свой кошелёк и сохраните резервную копию отдельно. Пароль вводите только по приглашению. Сверьте адрес индекса 0 после пробного восстановления по инструкции **Devnet wallet**.
2. На первом ПК получите START один раз. Передайте второму только это число, адрес узла, порт и PeerId. Часы обоих ПК должны быть синхронизированы. Используйте то же число при повторных запусках.
3. Замените START и IP в примерах своими значениями. Для двух одинаковых ОС используйте синтаксис своей оболочки и разные порты. При запуске сравните строку `address` с адресом созданного кошелька. Режим `auto` выбирает ключ по индексу из файла. Для явной проверки адреса вместо auto укажите ожидаемый адрес.
4. Сверьте PeerId из строк `ready` по независимому каналу. На первом узле введите `pair 192.168.10.12:39023 ID_B`, на втором `pair 192.168.10.11:39022 ID_A`. Команда даёт постоянный доступ. Для смены привязки сначала выполните `revoke ID`.
5. Проверьте `known` и `status`. Ожидается `peers=1`. На первом узле выполните `mine 3`, сравните высоту и tip. Завершите оба процесса командой `quit`, повторите только команды запуска. Дождитесь повторного соединения. Для отчёта сохраните версии сборок и вывод status без секретов.

**Windows PowerShell · A**

```powershell
.\lolcoin-node.exe --wallet-create own.vault
.\lolcoin-node.exe --wallet-backup own.vault backup.vault
[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
.\lolcoin-node.exe --devnet-v2 chain 39022 START auto --wallet own.vault 0 --lan 192.168.10.11
```

**Linux · B**

```sh
umask 077
./lolcoin-node --wallet-create own.vault
./lolcoin-node --wallet-backup own.vault backup.vault
./lolcoin-node --devnet-v2 chain 39023 START auto --wallet own.vault 0 --lan 192.168.10.12
```

Use the same START and separate private directories, wallet files and backups. Restrict inbound traffic to the other host on an isolated private /24. Verify the derived payout and both PeerIds independently. The commands above create and back up a wallet once per host. Repeat only the final launch command on restart. Use `pair IP:PORT ID` on each side to persist access and redial. Revoke before changing a pin. Check peers, height and tip after mining three blocks and after restarting both nodes. Never share vaults or passwords.

## Частная сеть / Private LAN

Только для изолированного стенда. Пример для двух компьютеров в одном частном сегменте /24. До запуска ограничьте входящие TCP-соединения адресом второго компьютера в локальном межсетевом экране. Не включайте проброс портов. Адреса замените на свои, START на одно и то же число Unix-секунд, PAYOUT_A и PAYOUT_B на свои адреса loldev. Для каждого узла нужен отдельный порт из диапазона 39000–39031.

```text
lolcoin-node --devnet-v2 data-a 39022 START PAYOUT_A --lan 192.168.10.11
lolcoin-node --devnet-v2 data-b 39023 START PAYOUT_B --lan 192.168.10.12
```

На первом узле после сверки идентификаторов выполните `trust ID_B` и `remember 192.168.10.12:39023 ID_B`. На втором выполните `trust ID_A` и `remember 192.168.10.11:39022 ID_A`. Проверьте `peers=1`, затем `mine 3` и совпадение tip в `status`. Для однократной попытки используйте `connect IP:PORT ID`. Для смены режима сначала отзовите сохранённые разрешения через revoke. Запуск с несовместимой адресной книгой прерывается.

Use separate private directories and distinct ports on two machines in an isolated private /24. Restrict inbound TCP to the other machine at the firewall. The /24 rule applies to operator-supplied dial targets. Incoming connections require a trusted PeerId. No DNS, wildcard bind, automatic discovery or port forwarding. Compare the tip after mining. The CI LAN test uses an internal Docker network and separate network namespaces on a single runner. The test stops both nodes during initial sync, reopens separate data directories and checks pinned redial and the first resumed block range before payments. Each container sees only its own read-only encrypted test wallet. The peers mine 100 blocks, transfer 1 LOL, return 0.2 LOL and check both balances and the common tip at height 102 before revocation.

## Devnet wallet

Только для закрытой Devnet v2. Используйте отдельный длинный уникальный пароль и приватный каталог вне репозитория и облачной синхронизации. Не переносите ключи других сетей. Не используйте опубликованный адрес из тестов. Введите пароль в скрытом приглашении. Не передавайте его в аргументах. Нужна сборка из node.

```text
lolcoin-node --wallet-create alice.vault
lolcoin-node --wallet-address alice.vault 1
lolcoin-node --wallet-backup alice.vault backup.vault
lolcoin-node --wallet-restore backup.vault restored.vault
lolcoin-node --wallet-address restored.vault 1
```

Создание выводит адрес индекса 0. Перед майнингом проверьте восстановление в новый файл и сравните адреса для своих индексов. Храните копию отдельно, запишите использованные индексы и сохраните пароль отдельно от файла. Потеря пароля или всех копий делает средства недоступными. Копия содержит тот же зашифрованный seed. История платежей определяется активной цепочкой. Копия не включает базу, очередь и транспортную идентичность.

```text
lolcoin-node --devnet-v2 DIR PORT START ADDRESS_0 --wallet alice.vault 0
balance
balance ADDRESS_1
send ADDRESS_1 100000000 1000
lock
```

Замените ADDRESS_0 и ADDRESS_1 своими адресами. В режиме --wallet указанный адрес награды обязан совпадать с ключом. Параметр --lan IP при необходимости идёт последним. Без --wallet узел наблюдает за балансом и может добывать блоки. Команда lock удаляет выбранный ключ из текущего сеанса. Для повторного доступа нужен перезапуск. Не предоставляйте другим лицам доступ к вводу работающего узла. Каждая команда send с разблокированным кошельком подписывает платёж немедленно.

Суммы и комиссия задаются целыми минимальными единицами. 100000000 единиц соответствуют 1 LOL. Пример отправляет 1 LOL с комиссией 1000 единиц. Комиссия вводится вручную. Текущий майнер запрашивает только субсидию. Выборка до 256 подтверждённых доступных входов. Сдача возвращается на исходный адрес. submitted означает приём в локальную очередь. Дождитесь включения в цепочку. Неподтверждённые платежи могут исчезнуть при перезапуске или реорганизации.

- available — доступно для следующего блока.
- immature — незрелые награды.
- reserved — полные суммы входов, занятых локальной очередью.
- pending — ещё не потраченные неподтверждённые выходы, включая сдачу. Не прибавляйте их к зарезервированным входам при расчёте состояния после подтверждения.

Учитываются только точные условия 1 из 1 без дополнительных блокировок. Адрес не отображает другие условия, даже если в них участвует тот же ключ.

### Wallet format and usage

Closed Devnet only. No independent security audit. LOLDEV01 stores an OS-generated 32-byte seed encrypted with XChaCha20-Poly1305. The authenticated header consists of the 8-byte version, 16-byte salt and 24-byte nonce. Argon2id v1.3 uses 64 MiB, three passes, one lane. Derivation follows [SLIP-0010](https://github.com/satoshilabs/slips/blob/master/slip-0010.md), Ed25519 path m/0'/index' with 0 ≤ index < 2^31. This is a Devnet-only path. Never reuse this seed across networks.

Back up the encrypted file to a separate device, keep its password separately and verify derived addresses after restoring to a fresh path. Record used indices. Only the chosen child is kept for signing. Protect the console while unlocked. Lock or stop after use. The optional leading --password-stdin is for a trusted private pipe only, one newline-terminated password line, twice for creation. Do not use a terminal, command-line password or a logged shell pipeline. The remaining input controls the node.

Amounts and fees are integer atoms. Only confirmed available outputs can fund payments. Check the active chain after submission. Pending change is separate from reserved inputs. No automatic resubmission after restart.

## Forks

Команда `forks` показывает число сохранённых альтернативных веток и лимит. Для каждой записи выводятся высота общего блока (`base`), высота и хеш проверенной вершины и работа после общей точки (`suffix_work`). Ветки с разными точками отсчёта нельзя сравнивать по этому числу напрямую.

Узел сохраняет в оперативной памяти до восьми альтернативных последовательностей, каждая до 4096 заголовков, вместе с контекстом проверки времени и работы. Запись создаётся для проверенного участка, пока его работа не превышает работу активной ветки. Продолжение заменяет свой префикс. При переполнении первой удаляется самая старая запись. Индекс не содержит полных блоков, UTXO, адресов или разрешений соседей.

Временный разрыв связи и замена соседа не стирают этот индекс. Когда другая сторона подтверждает сохранённую точку, строка `resume height=232 reused=130` означает, что узел продолжает с блока 233, используя 130 проверенных заголовков. Если местная цепочка выросла, работа активного участка пересчитывается перед продолжением. При смене ветки со снятием прежней вершины узел очищает индекс. Состояние незавершённой загрузки тел по-прежнему сбрасывается при разрыве связи. Для переключения требуются все полные блоки после уточнённой общей точки и их обычная проверка.

При штатном выходе через `quit` или Ctrl+C узел сохраняет заголовки в `forks-v1.bin` рядом с базой. При запуске он сверяет сеть, время старта и активную вершину, заново проверяет заголовки и вычисляет работу. Ошибка чтения, повреждение или несовместимость снимка оставляют индекс пустым. После аварийного завершения последние записи могут потеряться. Файл можно удалить при остановленном узле.

The `forks` command lists up to eight alternative header paths with their shared height, tip and suffix work. Work is relative to the indicated base. The node advertises cached tips in its existing block locator. A replacement peer can extend the same path after disconnect. Header equality with the active chain refines sparse locators before body requests. Locally extended chains require updated active work. Detaching the local tip clears the index. Clean shutdown atomically replaces an optional forks-v1.bin snapshot. Startup requires matching network, epoch and active tip and revalidates the raw headers, recomputing work. Invalid snapshots are discarded. A crash can lose cache updates. Only validated header state is reusable. Block validation and peer admission are unchanged.

## Block explorer

Введите `block 0` для Genesis или `block 101` для блока на высоте 101 активной цепочки. Ответ начинается с `block ` и содержит одну строку JSON. Затем узел печатает обычный status. Команда работает через локальный стандартный ввод без сетевого API. При ошибке возвращается `block-error`. После реорганизации повторите запрос по высоте и сравните hash.

- `hash`, `previous`, `network`, `tip` и `merkle_root` — хеши в hex. `confirmations` включает сам блок.
- `timestamp` — время из заголовка Devnet. `reward_atoms` — фактическая сумма выхода награды.
- `transfers` исключает награду. `txids` содержит до 32 идентификаторов в порядке блока. Для следующей страницы используйте `block 101 32`, если в блоке больше 32 переводов. Сверяйте hash между страницами. Идентификатор из `submitted` можно найти в этом массиве.

Use `block HEIGHT [OFFSET]` on local stdin. The line prefixed by `block ` carries JSON for the active chain, followed by status. Errors start with `block-error`. Each read checks the stored block against the active header and its Merkle root. Genesis has no reward. Confirmations include the block itself. Timestamp uses the Devnet header clock. Transfers exclude the reward. Each page lists up to 32 transaction IDs starting at the zero-based offset. Compare block hashes across pages and recheck after a reorganization. No HTTP listener or transaction index is required.
