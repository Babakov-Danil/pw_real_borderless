# PW Borderless Helper

Небольшая утилита на Rust для перевода окон клиента **Perfect World** (`elementclient_64.exe`) в режим без рамок (Borderless) без растягивания и сдвига игровой области.

## Возможности
- Удаление шапки окна и блокировка изменения размеров (`WS_CAPTION`, `WS_THICKFRAME`).
- Сохранение точного разрешения и экранных координат клиентской области.
- Автоматическое исправление новых окон в фоне.
- Полный откат к стандартным рамкам окна.
- Работа в системном трее.
<img width="1825" height="1050" alt="image" src="https://github.com/user-attachments/assets/f06719d7-3ab4-4d71-bd66-40be2ca6abf4" />
<img width="396" height="361" alt="image" src="https://github.com/user-attachments/assets/46299159-13cf-4dd9-81a1-6f17617f486b" />


## Сборка из исходников
Требуется установленный [Rust](https://rustup.rs) (Windows):

```bash
cargo build --release
```

Готовый исполняемый файл появится в `target/release/pw_real_borderless.exe`.

> **Важно:** Приложение автоматически запрашивает права администратора при запуске, так как клиент игры работает с повышенным уровнем целостности.
