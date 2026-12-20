# Сравнение веток / Branch work draft

Предложение для #36. Модуль devnet::v2::branches сравнивает независимые экземпляры экспериментальной цепочки. Действующие правила v1 и v2 не меняются. Сравнение не переключает вершину и не изменяет базы данных.

Для общего Genesis счётчик начинается с нуля. До приёма блока вычисляется цель T по ASERT на истории его родителя. Работа блока равна целой части 2^256 / (T + 1), поскольку допустимы значения от нуля до T включительно. Сумма BigUint увеличивается только после полной проверки блока. При равенстве возвращается Equal. Конкретный выбор при равенстве, формула и учёт Genesis подлежат согласованию.

Пример начинается со 105 блоков с интервалом 60 секунд. Их суммарная работа 26 880. Ветка с 21 блоком по расписанию достигает 32 256. Ветка с 20 блоками с интервалом в одну секунду достигает 32 586. Время синтетическое. Проверяем разные траты, медианы, повторную проверку очереди и восстановление короткой ветки от Genesis.

Для каждой ветки требуется собственный набор UTXO и история заголовков. Сравнение ищет общий префикс линейно. Не предназначено для неограниченного приёма веток из сети. Остаются индекс веток, лимиты ресурсов и атомарная запись с восстановлением на диске.

### Симуляция смены ветки

Simulation заново проверяет всю предложенную историю от первого блока. Ошибка, меньшая работа или равенство оставляют состояние без изменений. Для более тяжёлой ветки сначала проверяются обычные переводы из отключённых блоков по порядку, затем прежняя очередь. Так ожидающий потомок может найти своего родителя. Награды в очередь не попадают. Действуют прежние проверки и лимит очереди. Отказ в приёме перевода не отменяет смену ветки. Новая история и очередь заменяют старые вместе. Объём памяти растёт с обеими историями, включая сохранённые подписанные переводы.

## English

Proposal for #36. Branch compares independent fully validated draft chains without switching the active tip or writing storage. Common genesis contributes zero. Use the parent history to compute the ASERT target T. Credit floor(2^256 / (T + 1)) only after successful admission, using BigUint totals. Equal does not resolve ties. The exact formula, genesis contribution and tie policy await approval.

After 105 scheduled blocks (26,880 work), 21 more scheduled blocks give 32,256 total. Twenty one-second blocks give 32,586. Tests compare distinct spends and median times, refresh a mempool and replay the shorter chain. Each branch owns its headers and UTXOs. Common prefix lookup is linear. No network fork admission, resource policy or persistent reorganization is enabled.

### Switch simulation

Simulation validates the complete candidate from height one. Errors, lower work and ties preserve all state. For a heavier branch it stages detached non-reward transfers in block order before old pending entries so pending children can find their parents. Existing admission and capacity rules apply. A rejected transfer does not veto a switch. History and queue are replaced together in memory. Memory grows with both histories, including retained signed transfers.
