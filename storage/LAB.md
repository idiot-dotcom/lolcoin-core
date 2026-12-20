# LOLCOIN · Локальный узел / Local node

Только для экспериментов. Ключи воспроизводятся из публичного номера участника. Не используйте их для кошелька. Нет сетевого слушателя, переноса наград или активации v2. В прототипе общий Genesis с v1, но отдельные правила и базы.

Нужны Rust 1.100.1, компилятор C++, LLVM и libclang. На Windows используйте Visual Studio Build Tools с C++ и укажите каталог LLVM bin в LIBCLANG_PATH. Из корня репозитория в PowerShell выполните

```powershell
cargo +1.100.1 build --locked --release --manifest-path storage/Cargo.toml --bin lolcoin-node
$start = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - 9000
$start
.\storage\target\release\lolcoin-node.exe --local-demo alice 1 $start
```

Сохраните число start. Для повторного запуска и второго участника используйте то же число. Для каждого участника нужен отдельный новый путь. Узел сам создаёт каталог.

| Команда | Результат |
|---|---|
| `mine 100` | Создать 100 блоков с шагом 60 секунд. За команду допускается от 1 до 100. |
| `pay 2` | Подписать перевод первого доступного выхода участнику 2 за вычетом одной минимальной единицы. |
| `mine 1` | Подтвердить перевод в блоке 101. |
| `status` | Показать высоту, хеш, число UTXO и длину очереди. |
| `export alice.bin` | Сохранить подтверждённые блоки в новый файл. |
| `quit` | Завершить процесс. Неподтверждённая очередь не сохраняется. |

Запустите второй экземпляр с аргументами `--local-demo bob 2 $start`. Выполните `import alice.bin`, затем `status`. Сравните хеши. Получатель может выполнить `pay 1`, затем `mine 1`. Файл для обмена ограничен 4096 блоками и 4 000 000 байтами записей. Проверяются полные истории. Равная работа не меняет вершину. Ошибка диска требует повторного запуска. При слишком быстром майнинге действует ограничение будущих меток времени.

## English

Local test only. Public demo keys are derived from the numeric participant ID. Never use these as wallet keys. The lab uses the v1 genesis with separate state, synthetic time and draft v2 validation. No network listener. Use Rust 1.100.1, C++, LLVM and libclang. On Linux, from the repository root run

```sh
cargo +1.100.1 build --locked --release --manifest-path storage/Cargo.toml --bin lolcoin-node
start=$(($(date +%s)-9000))
echo "$start"
storage/target/release/lolcoin-node --local-demo alice 1 "$start"
```

Save the printed start and reuse it for every restart and participant. Run the commands in the table in order. Launch a second instance with `--local-demo bob 2 "$start"`, then run `import alice.bin` and compare tips. The recipient can use `pay 1` then `mine 1`. Payment spends one available output less one atomic unit. Export creates a new file and excludes the volatile pool. Import checks up to 4096 blocks and 4,000,000 framed bytes. Both histories are fully verified. Ties leave the tip unchanged. Restart on disk error. Mining uses 60-second steps and obeys the future timestamp bound.
