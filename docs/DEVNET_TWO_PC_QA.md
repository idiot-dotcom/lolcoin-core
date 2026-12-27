# Devnet v2 · ручной QA на двух ПК / Two physical PCs

Только закрытая Devnet v2. Два физических компьютера в доверенном изолированном частном IPv4-сегменте /24. Не использовать реальные средства, ключи других сетей, публичные IP, проброс портов, UPnP или отключение firewall. Владелец согласовал испытание на двух ПК; публичная активация не разрешена.

## 1. Подготовка (Windows)

- Оба ПК подключены к одной частной сети, желательно к доверенному отдельному роутеру. Выполните `ipconfig` на каждом и запишите частный IPv4 и маску (255.255.255.0). При разных подсетях, гостевом Wi-Fi или неизвестных правилах сети остановитесь и согласуйте стенд.
- В [Actions](https://github.com/idiot-dotcom/lolcoin-core/actions) выберите один успешный **Local node** для обоих ПК. Проверенный пример с текущими командами — [run 52148072395](https://github.com/idiot-dotcom/lolcoin-core/actions/runs/52148072395) ([Windows](https://github.com/idiot-dotcom/lolcoin-core/actions/runs/52148072395/artifacts/17991364256), [Ubuntu](https://github.com/idiot-dotcom/lolcoin-core/actions/runs/52148072395/artifacts/17991666904); срок хранения 14 дней). Это неподписанные debug-сборки, не устанавливайте их как доверенное ПО общего назначения. Если артефакт истёк, берите свежую проверенную сборку и сверяйте команды с документацией её дерева.
- Распакуйте каждый архив локально, например в `%LOCALAPPDATA%\LOLCOIN-Devnet-QA\bin`. Не нужен Rust, Git или IDE, если бинарник скачан. В PowerShell перейдите в папку с exe и выполните `Get-FileHash .\lolcoin-node.exe -Algorithm SHA256`; сверяйте с шагом Package the tested Devnet executable в Actions, также сверяйте BUILD.txt на обоих ПК. Не запускайте при несовпадении.
- Создайте отдельный приватный каталог данных вне репозитория и облачной синхронизации. Ограничьте ACL текущим пользователем (Свойства → Безопасность → Дополнительно; отключите наследование и уберите доступ посторонних; сохраните доступ владельца). Не публикуйте vault и незашифрованный transport identity. На каждом ПК свой каталог и свой кошелёк.

## 2. Сеть

В примере A = 192.168.10.11, B = 192.168.10.12, замените обоими фактическими адресами. Порты A=39022, B=39023. До запуска разрешите входящий TCP только от второго IPv4 на соответствующий локальный адрес/порт и только для профиля Private. Проверьте, что нет более широкого входящего разрешения для этого exe; не соглашайтесь на широкое автоматическое разрешение Windows. Если не уверены в настройках firewall, остановитесь. В PowerShell администратора пример для A:

```powershell
New-NetFirewallRule -DisplayName "LOLCOIN Devnet QA A" -Direction Inbound -Action Allow -Protocol TCP -LocalAddress 192.168.10.11 -LocalPort 39022 -RemoteAddress 192.168.10.12 -Profile Private
```

На B поменяйте адреса местами, порт на 39023 и имя правила на B. Проверить профиль можно через `Get-NetConnectionProfile`. Только доверенная частная сеть, не перенастраивайте чужую сеть.

## 3. Создать кошельки и запустить

Дальше команды выполняются в обычном (не администраторском) PowerShell, из приватного рабочего каталога, с абсолютным путём к проверенному exe, например:

```powershell
$exe = "$env:LOCALAPPDATA\LOLCOIN-Devnet-QA\bin\lolcoin-node.exe"
& $exe --wallet-create alice.vault
```

На B замените alice.vault на bob.vault. Введите разные уникальные тестовые пароли в скрытом приглашении. Скопируйте адреса индекса 0 (loldev…). Пароли и файлы не отправляйте в чат. Перед майнингом проверьте резервную копию (пример A):

```powershell
& $exe --wallet-backup alice.vault alice-backup.vault
& $exe --wallet-restore alice-backup.vault alice-restored.vault
& $exe --wallet-address alice-restored.vault 0
```

Сравните адрес с исходным. На A один раз вычислите время старта:

```powershell
$start = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - 9000
$start
```

Запишите ровно это число, используйте его на B и при всех перезапусках. Синхронизируйте системные часы. Пример команд (замените ADDRESS_A/B, IP и START на реальные значения; на A $start уже задан):

```powershell
# A
& $exe --devnet-v2 data-a 39022 $start ADDRESS_A --wallet alice.vault 0 --lan 192.168.10.11
# B — в отдельном PowerShell на втором ПК, $start = число, полученное на A
& $exe --devnet-v2 data-b 39023 $start ADDRESS_B --wallet bob.vault 0 --lan 192.168.10.12
```

Оба узла должны вывести ready и свой PeerId (peer=). Сверьте PeerId лично, не доверяйте неизвестным. Далее команды вводятся в работающий LOLCOIN, не в PowerShell:

| A | B |
|---|---|
| trust ID_B | trust ID_A |
| remember 192.168.10.12:39023 ID_B | remember 192.168.10.11:39022 ID_A |
| status | status |

Ожидается peers=1 и одинаковый tip. Если нет связи, не открывайте публичные порты: проверьте IP, маску, профиль, правило, PeerId и сообщения узла.

## 4. Чек-лист / Acceptance

- [ ] На A `mine 100`, на обоих дождаться одинаковых height и tip, проверить `balance`. Награды созревают после 100 блоков; баланс показывает доступность для следующего блока.
- [ ] На A `send ADDRESS_B 100000000 1000` (1 LOL, комиссия 0.00001 LOL). На B дождаться pending=1, выполнить `mine 1`, дождаться одинаковой вершины и сверить балансы на обоих.
- [ ] На B `send ADDRESS_A 20000000 1000` (0.2 LOL, комиссия 0.00001 LOL); когда A увидит pending=1, на A `mine 1`. Проверить подтверждение, одинаковую вершину и балансы. Учитывайте награды, зрелость, сдачу и комиссии; текущий CLI майнер забирает только субсидию.
- [ ] На B `quit`, на A `mine 3`, запустить B прежней командой, подтвердить автоматическое переподключение с прежним PeerId, синхронизацию и одинаковый tip. Повторить штатный перезапуск обоих.
- [ ] Проверить отклонение неверного адреса, недостатка средств и блокировку кошелька (`lock`; повторная разблокировка требует перезапуска). Вводить только тестовые данные. Убедиться, что отказ не меняет состояние.
- [ ] На A `revoke ID_B`, подтвердить прекращение связи. Завершить оба процесса `quit`. При необходимости удалить только созданные правила firewall: `Remove-NetFirewallRule -DisplayName "LOLCOIN Devnet QA A"` (B аналогично).
- [ ] В #42 приложить результаты: ОС, версия из BUILD.txt, контрольные суммы, идентификатор сети, высоты/хеши tip, наблюдения по балансам и переподключению; исключить пароли, seed, vault, приватные ключи и файлы базы. При дефекте — шаги, ожидаемый/фактический результат, обезличенный журнал.

Не отмечать многомашинное испытание завершённым до выполнения на двух реальных ПК. CLI-проверка не заменяет GUI-проверки #61/#62. Полное описание команд — [node/README.md](../node/README.md).

## English summary

Use matching tested unsigned debug artifacts and verify the executable hash against CI packaging logs. Two trusted physical hosts on a private /24 only; restrict inbound firewall to the other host and specified port, never forward ports. Separate protected directories, vaults, passwords and PeerIds, shared recorded start time. Create/restore wallet, bind private IP explicitly, mutually trust and remember pinned peers. Verify 100 blocks, 1 LOL payment, 0.2 LOL return, confirmed balances, common tip, disconnect/restart/catch-up, invalid input, lock and revocation. Record sanitized evidence in #42. No real money or public network activation. For Linux use the same run's Ubuntu artifact and refer to node/README.md for executable and firewall setup; do not apply Windows commands to Linux.
