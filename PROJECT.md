# Arronax Colour

Arronax Colour 0.14.0 — приложение для Windows на Rust и Slint с иконкой, установщиком для текущего пользователя, автообновлением через установщик, миграцией старых переносимых копий, вставкой картинок `Ctrl+V` из любого режима, перетаскиванием изображений из Проводника и браузеров и поиском референсов по палитре: Openverse (без ключей) и Pinterest (официальный API с локально хранимым OAuth-токеном; без токена — открытие Pinterest в браузере и вставка картинки из буфера как референса). Версия 0.11.0 читает буфер и drag-and-drop во всех основных форматах: PNG/JPEG/WebP/GIF/BMP, CF_HDROP, FileGroupDescriptorW+FileContents, TYMED_ISTREAM, HTML Format/URL/text/data-URI; извлечение 3–8 цветов точное и монотонное; кнопки «Кругов»: «Добавить этот цвет», «Заменить палитру комплектом», «Дополнить палитру». В 0.9.0 убраны PowerShell-скрипты из миграции, удаления и автообновления. В нём можно выбрать или сгенерировать набор, собрать палитру на круге, извлечь цвета из изображения, добавить палитру в избранное и экспортировать её в JSON. Инструкция и снимки всех трёх режимов есть в [README](README.md).

## Исходники и данные

Корень проекта на NAS — `Z:\Arronax\projects\standalone\ArronaxColour`. [Репозиторий](https://github.com/Ubronies/arronax-colour) публичный. Основная ветка — `main`.

| Файл | Назначение |
| --- | --- |
| [ui/main.slint](ui/main.slint) | Навигация, галерея и «Избранное», редактор с маркерами гармонии и связями на круге, просмотр изображения, адаптивная сетка гармоний и строка статуса |
| [src/main.rs](src/main.rs) | Обработчики, Adobe-подобный подбор комплекта, модель палитр, избранное без дублей, отрисовка круга 1024 px, буфер обмена (arboard), Ctrl+V из любого режима, обработка drop и загрузка по URL, диалоги, экспорт JSON, миграция переносимой копии и `--uninstall` на нативных Win32 API (COM-ярлыки, реестр, SHChangeNotify) без PowerShell |
| [src/drop_target.rs](src/drop_target.rs) | Собственный OLE IDropTarget (windows 0.62) и чтение буфера через `OleGetClipboard`: CF_HDROP, PNG, CF_DIB/CF_DIBV5, HTML Format, URL, text/uri-list; заменяет cf_HDROP-обработчик winit и передаёт события в UI через канал |
| [src/dropdata.rs](src/dropdata.rs) | Чистый разбор drop и буфера (`resolve_drop`, `resolve_clipboard`): HTML `<img src>`, относительные URL, data-URI base64, конвертация CF_DIB→BMP, `file://`-пути; тесты |
| [src/color.rs](src/color.rs) | HEX, RGB, HSV, HSL, переход в OKLab и шесть гармоний (включая квадрат и прямоугольник) |
| [src/generator.rs](src/generator.rs) | Пять тем, выбор тонов и светлоты, закрепление цветов |
| [src/extract.rs](src/extract.rs) | Выборка пикселей, базовые до 8 цветовых групп (k-means++), взвешенное слияние до запрошенного N и расчёт долей |
| [src/search.rs](src/search.rs) | Поиск референсов окраса: 12 тематических пресетов (животные, персонажи, арты, птицы, кошки, собаки, драконы, фурри, насекомые, морские, природа, все), перевод русских ключевых слов, фильтр нерелевантных пейзажей/закатов, ранжирование 65% палитра OKLab + 35% тема, показ совпавших тегов; Openverse API с резервом Wikimedia Commons (поиск + категории) при дневном лимите/пустой выдаче; официальный Pinterest API v5 с локальным OAuth-токеном; ссылка Pinterest для браузера; тесты |
| [src/palette.rs](src/palette.rs) | 16 пресетов, чтение и атомарная запись библиотеки |
| [src/update.rs](src/update.rs) | Проверка GitHub Releases, выбор установщика `ArronaxColour-Setup-*.exe` и прямой запуск с `/VERYSILENT /CLOSEAPPLICATIONS /AUTORESTART=1` (без PowerShell), fallback — запуск скачанного EXE из временной папки; пути установки в `%LOCALAPPDATA%\Programs\ArronaxColour` |
| [build.rs](build.rs) | Сборка Slint, иконка EXE и VERSIONINFO (версия, компания Rusty Inc) |
| [assets/arronax-colour.ico](assets/arronax-colour.ico), [assets/app-icon.png](assets/app-icon.png), [tools/make-icon.ps1](tools/make-icon.ps1) | Многоразмерная иконка 16–256 px, PNG для окна и генератор |
| [installer/arronax-colour.iss](installer/arronax-colour.iss) | Inno Setup: установка без админских прав в `%LOCALAPPDATA%\Programs\ArronaxColour`, ярлыки в «Пуск» → `Rusty Inc`, удаление и запись в «Программы и компоненты» |

Библиотека находится в `%APPDATA%\ArronaxColour\palettes.json`. Для проверки записи и удаления задавайте отдельный `APPDATA` только для тестового процесса. В приложении нет токена GitHub.

## Сборка и проверка

Запуск из исходников — `cargo run --release`. Выполните `cargo test`, `cargo clippy --all-targets --locked -- -D warnings` и `cargo build --release`. Версию берём из [Cargo.toml](Cargo.toml). Для проверки окна используйте локальный EXE и одного исполнителя с `cua-driver`. Сценарии и результаты приведены в [НАЧНИ-ЗДЕСЬ.md](НАЧНИ-ЗДЕСЬ.md).

Пакеты для Windows лежат в `publish/` вне Git. Обновление ищет в последнем стабильном релизе файл с точным именем `arronax-colour.exe`. Публикация требует поручения владельца. Не меняйте чужие проекты, настройки T3, провайдеров и MCP.





