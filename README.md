# LOLCOIN Core

Экспериментальная цепочка заголовков на Rust. Локальная devnet хранит одну ветку в памяти. Транзакции, кошельки и выбор между конкурирующими ветками пока отсутствуют. Проект не предназначен для реальных средств.

## Проверки

Из корня репозитория выполните команды для стабильной версии Rust.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --release --test chain_load -- --ignored --nocapture
```

Для проверки зависимостей и короткого прогона генератора входных данных используйте Linux с rustup.

```sh
cargo install cargo-audit --locked
cargo generate-lockfile && cargo audit
(cd fuzz && cargo generate-lockfile && cargo audit)
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz --locked
cargo +nightly fuzz run difficulty -- -max_total_time=30 -max_len=96
```

Зависимости разрешаются заново при генерации Cargo.lock. Результат аудита относится к версиям конкретного запуска. Для повторения сбоя передайте путь к файлу из `fuzz/artifacts/difficulty/` после `cargo +nightly fuzz run difficulty`.

## Проверка заголовков

Для добавления блока используйте `Chain::append`. Метод проверяет связь с предыдущим заголовком, версию, выполненную работу, медиану последних 11 меток времени и допустимое опережение часов узла (7200 секунд). Метод `append_at` принимает время от вызывающего кода. В тестах это позволяет обойтись без системных часов. Не используйте время из входящего блока в качестве часов узла.

ASERT рассчитывает порог по родителю. Интервал devnet равен 60 секундам, период полураспада равен 3600 секундам. Для проверки целочисленного округления взяты семь случаев из [Bitcoin Cash Node, calculate_args](https://github.com/bitcoin-cash-node/bitcoin-cash-node/blob/master/src/test/pow_tests.cpp). В них отдельно проверяется математика с периодом 172800 секунд. Параметры devnet при этом сохраняются.
