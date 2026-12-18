# Блоки v2 / Block activation proposal

Черновик #25. Действующие узлы v1 продолжают отклонять заголовки версии 2. Эксперимент сейчас использует общий Genesis и отдельное состояние в памяти. Высота активации не задана.

## Предложение владельцу

1. Для сетевых испытаний запустить отдельную Devnet v2 с новым пустым Genesis и собственным идентификатором сети. Не переносить баланс v1. Первый блок с наградой имеет высоту 1. Не применять эти правила к Testnet и Mainnet.
2. После Genesis принимать только заголовки v2 и [формат блока v2](WIRE_V2.md). Подписывать с идентификатором новой сети. Унаследовать PoW, ASERT, MTP, лимит блока и зрелость v1. Для первых испытаний оставить один выход coinbase и выплату от одной минимальной единицы до 50 LOL плюс комиссии. Недобор не переносить.
3. Проверять порог подписей и обе заданные блокировки совместно. Высоту считать по принимаемому блоку, время по медиане предыдущих заголовков. Разрешать равенство на границе. После смены вершины перепроверять очередь.
4. До запуска утвердить байты Genesis и тестовые векторы, проверить отказ при повторе подписи из другой сети, блоки на границе размера, зависимые переводы и восстановление после перезапуска. При расхождении остановить испытание и сохранить проблемные блоки. Не переключать правила на живой цепочке.

## Owner review required

The current in-memory experiment shares genesis with v1. No activation height is set. Keep v1 unchanged. For network trials start a separate v2 Devnet with a distinct empty genesis, a new signing network ID and no inherited balances. Rewards start at height one. This proposal excludes Testnet and Mainnet.

After genesis require v2 headers and [v2 framing](WIRE_V2.md). Retain v1 PoW, ASERT, MTP, block size and maturity. Allow one reward output from one atomic unit through 50 LOL plus fees. No carry-over. Require the signature threshold and all configured locks, inclusive at candidate height and previous MTP. Revalidate the pool on tip changes.

Before launch approve genesis bytes and vectors, verify cross-network replay rejection, size boundaries, dependent transfers and restart recovery. Halt trials and preserve divergent blocks if results differ. Never switch rules on the running chain.

## Проверки до запуска / Pre-launch checks

В Linux-тесте dependent_block_rolls_back_on_late_failure_and_accepts_retry Python и OpenSSL независимо строят Genesis текущего эксперимента, 105 блоков с наградами и блок 106 с двумя связанными переводами. Rust сравнивает идентификатор последнего перевода и полные байты блока. Интервал ровно 60 секунд сохраняет исходную цель ASERT.

Тест foreign_signature_is_rejected_without_reserving_the_local_input меняет один бит идентификатора сети при неизменных UTXO. Он проверяет подпись в обоих направлениях, отказ очереди и блока, затем приём местного перевода. После выбора нового Genesis нужны повторные проверки с реальными идентификаторами обеих сетей.

On Linux, Python and OpenSSL independently build the current experimental genesis, 105 reward blocks and block 106 with a parent and child. Rust compares the final transaction ID and every block byte. Exact 60-second spacing keeps ASERT at its initial target.

The domain test flips one network ID bit with identical UTXOs. It checks both signing directions, pool and block rejection, then a valid local spend. Repeat with the actual network IDs once the new genesis is defined.
