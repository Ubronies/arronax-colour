# Arronax Colour

Arronax Colour 0.2.0 — приложение для Windows на Rust и Slint. В нём можно выбрать или сгенерировать набор, собрать палитру на круге и извлечь цвета из изображения. Инструкция и снимки всех трёх режимов есть в [README](README.md).

## Исходники и данные

Корень проекта на NAS — `Z:\Arronax\projects\standalone\ArronaxColour`. [Репозиторий](https://github.com/Ubronies/arronax-colour) публичный. Основная ветка — `main`.

| Файл | Назначение |
| --- | --- |
| [ui/main.slint](ui/main.slint) | Навигация, галерея, редактор, просмотр изображения и строка статуса |
| [src/main.rs](src/main.rs) | Обработчики, модель палитр, отрисовка круга, буфер обмена, диалоги, приём файла через winit и экспорт |
| [src/color.rs](src/color.rs) | HEX, RGB, HSV, HSL, переход в OKLab и пять гармоний |
| [src/generator.rs](src/generator.rs) | Пять тем, выбор тонов и светлоты, закрепление цветов |
| [src/extract.rs](src/extract.rs) | Выборка пикселей, k-means++, объединение близких оттенков и расчёт долей |
| [src/palette.rs](src/palette.rs) | 16 пресетов, чтение и атомарная запись библиотеки |
| [src/update.rs](src/update.rs) | Проверка GitHub Releases, сравнение версий, загрузка и замена EXE |

Библиотека находится в `%APPDATA%\ArronaxColour\palettes.json`. Для проверки записи и удаления задавайте отдельный `APPDATA` только для тестового процесса. В приложении нет токена GitHub.

## Сборка и проверка

Запуск из исходников — `cargo run --release`. Выполните `cargo test`, `cargo clippy --all-targets --locked -- -D warnings` и `cargo build --release`. Версию берём из [Cargo.toml](Cargo.toml). Для проверки окна используйте локальный EXE и одного исполнителя с `cua-driver`. Сценарии и результаты приведены в [НАЧНИ-ЗДЕСЬ.md](НАЧНИ-ЗДЕСЬ.md).

Пакеты для Windows лежат в `publish/` вне Git. Обновление ищет в последнем стабильном релизе файл с точным именем `arronax-colour.exe`. Публикация требует поручения владельца. Не меняйте чужие проекты, настройки T3, провайдеров и MCP.
