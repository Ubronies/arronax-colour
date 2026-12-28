# PROJECT — Arronax Colour

- **Назначение и основные пользователи:** десктопный аналог Adobe Color для владельца и всех, кому нужен быстрый подбор цветовых палитр: цветовой круг, гармонии, готовые наборы, извлечение цветов из изображений, сохранение и копирование палитр.
- **Первичные исходники и текущая версия:** `Z:\Arronax\projects\standalone\ArronaxColour` (NAS), версия `0.1.0`. Публичный репозиторий: https://github.com/Ubronies/arronax-colour.
- **Запуск:** `cargo run --release` из корня; либо готовый `arronax-colour.exe` из GitHub Release / `publish/ArronaxColour-0.1.0/`. Сохранённые палитры — `%APPDATA%\ArronaxColour\palettes.json`.
- **Проверка:** `cargo test` — 10 модульных тестов (цвета, гармонии, пресеты, k-means, сохранение, парсинг релиза и версий). Релизная сборка — `cargo build --release`. GUI: запустить приложение и проверить окно через `cua-driver` (MCP `apps`/`computer`): клик по кругу, ввод HEX, добавление цвета, гармонии, сохранение палитры, выбор изображения, копирование HEX в буфер. Один GUI-исполнитель на рабочий стол.
- **Карта:**
  - `src/color.rs` — `Rgb`, HEX↔RGB, RGB↔HSV, гармонии; тесты.
  - `src/palette.rs` — 16 пресетов, k-means (до 6 цветов), чтение/атомарная запись `palettes.json`; тесты.
  - `src/update.rs` — GitHub Releases: проверка `releases/latest`, semver-сравнение, скачивание `arronax-colour.exe`, скрытый скрипт замены; тесты разбора.
  - `src/main.rs` — состояние, обработчики Slint, генерация изображения круга, буфер обмена через `cmd /c clip`.
  - `ui/main.slint` — тёмный интерфейс: круг, ползунки, HEX, текущая палитра, гармонии, блок изображения, пресеты, сохранённые.
  - `docs/screenshot.png` — живой снимок окна для README.
  - `t3.json` — действия T3: owner-standard, тесты, team-toggle/status.
- **Что не трогать:** чужие проекты и их незакоммиченные правки; `settings.json` T3, провайдеров и MCP; секреты в git. `publish/` исключён из git, артефакты релиза прикладываются к GitHub Release.
- **Где подробности:** [README.md](README.md), [НАЧНИ-ЗДЕСЬ.md](НАЧНИ-ЗДЕСЬ.md), `notes/`.
