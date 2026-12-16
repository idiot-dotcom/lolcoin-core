# Coding standards / Стандарты кода

- Readability, correctness and security take priority over cleverness.
- English identifiers; Russian explanatory comments, with English summaries for public APIs.
- Explain why, invariants, units, byte order and failure cases rather than repeating syntax.
- Small focused functions, named constants, checked arithmetic for money.
- No unsafe code in the core; use reviewed cryptographic libraries.
- Tests use descriptive names and cover positive and negative scenarios.
- Format with rustfmt; run clippy and tests before merging.
- Prototype rules must be explicitly marked and must not silently become production consensus.

Главный принцип: код должен быть понятен человеку, который впервые открывает проект. Комментарии объясняют причины решений, ограничения и проверяемые условия. Не усложняем код ради краткости.
