# Arronax Colour

Arronax Colour 0.16.0 — приложение для Windows на Rust и Slint: наборы и генератор, цветовой круг и гармонии, извлечение 3–8 цветов из изображений, избранное и экспорт JSON, поиск референсов по палитре (Openverse с резервом Wikimedia Commons, Pinterest API/браузер), вставка `Ctrl+V` и drag-and-drop из Проводника и браузеров, установщик для текущего пользователя и автообновление. Подробная инструкция — в [README](README.md), состояние и решения — в [НАЧНИ-ЗДЕСЬ.md](НАЧНИ-ЗДЕСЬ.md).

## Исходники и данные

[Репозиторий](https://github.com/Ubronies/arronax-colour) публичный. Основная ветка — `main`. Рабочая копия может находиться на сетевом диске; пути конкретного компьютера в документации не публикуются.

| Файл | Назначение |
| --- | --- |
| [ui/main.slint](ui/main.slint) | Навигация, «Наборы» и «Избранное», цветовой круг, просмотр изображения, поиск и карточки референсов, статус |
| [src/main.rs](src/main.rs) | Обработчики, генерация комплектов, извлечение цветов, буфер и drop, экспорт, безопасное сохранение/копирование, установка и удаление |
| [src/drop_target.rs](src/drop_target.rs) | OLE `IDropTarget` и чтение буфера (`OleGetClipboard`): CF_HDROP, PNG, CF_DIBV5/CF_DIB, HTML/URL, виртуальные файлы |
| [src/dropdata.rs](src/dropdata.rs) | Разбор форматов, HTML `<img src>`, URL, data-URI, CF_DIB→BMP, безопасный разбор `file://` |
| [src/color.rs](src/color.rs) | HEX/RGB/HSV/HSL, OKLab и шесть гармоний |
| [src/generator.rs](src/generator.rs) | Пять настроений, закрепление цветов и воспроизводимая генерация |
| [src/extract.rs](src/extract.rs) | Выборка пикселей (с добором разреженных деталей), до 8 базовых групп, доли и монотонность N |
| [src/search.rs](src/search.rs) | 12 тем, перевод ключевых слов, тематическое ранжирование, фильтры качества, лицензии, пагинация Openverse/Wikimedia/Pinterest, API Pinterest |
| [src/palette.rs](src/palette.rs) | 16 пресетов, канонизация HEX, межпроцессная блокировка и атомарная запись библиотеки |
| [src/update.rs](src/update.rs) | Проверка GitHub Releases, сверка SHA-256/размера установщика, подтверждение запуска, owned-метка и безопасная очистка только файлов приложения |
| [build.rs](build.rs) | Сборка Slint, иконка EXE и VERSIONINFO |
| [assets/](assets/), [tools/make-icon.ps1](tools/make-icon.ps1) | Иконка 16–256 px и её генератор |
| [installer/arronax-colour.iss](installer/arronax-colour.iss) | Inno Setup: установка для текущего пользователя, ярлыки, удаление, ARP |
| [notes/audit-codex-2026-12-29.md](notes/audit-codex-2026-12-29.md) | Независимый аудит 0.15.0 и исходный список находок |

Библиотека избранного — `%APPDATA%\ArronaxColour\palettes.json`; токен Pinterest (если введён) — `%APPDATA%\ArronaxColour\pinterest-token.txt` в открытом виде, маскируется при вводе и не пишется в логи. Секретов в репозитории нет.

## Сборка и проверка

```powershell
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo fmt --check
cargo build --release --locked
```

Версия задаётся в `Cargo.toml` и `installer/arronax-colour.iss`; перед упаковкой проверьте, что `publish/release/arronax-colour.exe` соответствует новой версии (см. `tools/verify-package.ps1`). Пакеты лежат в `publish/` вне Git. Публикация и установка на чужие ПК требуют поручения владельца. Не меняйте чужие проекты, настройки T3, провайдеров и MCP.
