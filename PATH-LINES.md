# Какую сборку Path вы смотрите

| Линия | Откуда скачать | Что в выпуске |
|---|---|---|
| Полный Path (Rebuilt) | [Latest](https://github.com/native-rs/path/releases/latest) | Один установщик Path и его SHA-256. Внутри DirectLook и библиотеки диалогов x86/x64. `Preview` в имени файла не определяет статус GitHub-релиза. |
| Самостоятельные Peek, Find и Disk | [0.1.2 · light-v0.3.7](https://github.com/native-rs/path/releases/tag/light-v0.3.7) | Обычный выпуск, но **не Latest**. По одному установщику и SHA-256 на программу. Установщика Path здесь нет. |
| Архивная лёгкая линия | [0.3.5 Preview](https://github.com/native-rs/path/releases/tag/v0.3.5) | Лёгкий Path и три старых инструмента (0.1.0). Не использовать как источник нынешних версий. |

## Где менять код

- **Полный Path:** из корня репозитория, `crates/path-app` → `crates/rf-app`. Версия указана в [installer/preview-version.txt](installer/preview-version.txt). Для обычного выпуска используется тег `vX.Y.Z`; версия в `crates/path-app/Cargo.toml` и `Cargo.lock` должна совпадать.
- **Peek, Find и Disk:** исходники в [preview](preview/), но одного HEAD этой папки недостаточно для воспроизведения опубликованного EXE. [Манифест 0.1.2](distribution/companions/light-v0.3.7.json) фиксирует коммит приложений, SDK и Design, а также хеши готовых файлов. [Независимая публикация](distribution/companions/README.md) не передвигает Latest полного Path.
- **Лёгкий Path:** [preview/README.md](preview/README.md) и столбец сочетаний в [preview/FILE-TOOLS.md](preview/FILE-TOOLS.md) описывают эту линию, не основной Path. В полном Path передача в инструмент доступна из палитры Ctrl+Shift+P. Старый снимок `reference/path-preview-0.3.1` не является эталоном выпущенного интерфейса.

## Что показывают проверки

В [0.3.76](https://github.com/native-rs/path/releases/tag/v0.3.76) на Windows Server 2025 x64 расчёт прямоугольников карты для 100 тысяч **уже найденных** элементов занял около 1 мс вместо 9 мс в 0.3.75. Это не время сканирования диска. Отдельный Disk 0.1.2 показывает результаты верхнего уровня по мере готовности; ускорения полного обхода для него не заявлено.

[Windows-прогон .75 → .76](https://github.com/native-rs/path/actions/runs/50644451859) проверяет установку через Hub и встроенную карту. В разделе **Artifacts** находятся кадры окна из этого прогона, не утверждённые макеты. [Проверка точных файлов трёх инструментов](https://github.com/native-rs/sdk/actions/runs/50471409323) относится к самостоятельным 0.1.2. Эти прогоны не заменяют приёмку на Windows 11. Визуальный ориентир и свидетельства по компонентам: [Design](https://github.com/native-rs/design/blob/main/docs/released-ui.md#path).
