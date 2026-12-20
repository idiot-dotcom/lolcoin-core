# LOLCOIN · Три локальных узла / Three local peers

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

## Scope

Local trusted processes only. No real funds. Each participant's signing key is public. TCP on 127.0.0.1, ports 39000–39031, Noise, Yamux and CBOR request/response. A seed introduces other local ports. A fresh transport identity is generated per process. The polling interval is 800 ms. The transport requests a complete bounded history on a tip mismatch, plus pending transfers. No peer-supplied work is trusted. The lab replays blocks and compares cumulative work locally. Same start and network ID are required. Maximum 4096 blocks, 4 MB framed history, 256 KB volatile mempool. No incremental range sync, persistent side branches, independent v2 genesis, LAN deployment or public network protection.

Build and run cluster.py as above. For manual testing, use the same numeric start (Unix time minus 9000 seconds) in three shells and the commands above. Mine 100 blocks on the first node, wait for matching status, then pay 39002. Mine one block on the second after it shows pending=1. Check all three tips and quit.
