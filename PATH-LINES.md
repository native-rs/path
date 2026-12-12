# Две сборки Path

Основной проводник Rebuilt собирается из корня. Его версия указана в `installer/preview-version.txt`. Сборка включает DirectLook и библиотеки диалогов x86 и x64.

В [preview](preview/) находится самостоятельная рабочая область Rust для лёгкого Path из комплекта Hub 0.6.0 и [Peek, Find и Disk](preview/FILE-TOOLS.md). Выполняйте команды для этих четырёх программ из каталога `preview`. У них отдельные Cargo.lock, ресурсы и установщик.

Снимок в `reference/path-preview-0.3.1` оставлен для сравнения.

## Публикация Preview

После слияния в `main` GitHub Actions проверяет изменённую линию, собирает установщики и загружает в [Releases](https://github.com/native-rs/path/releases) каждый EXE вместе с SHA-256. Уже опубликованные файлы сохраняются.

- **Rebuilt** получает тег `vX.Y.Z` из `installer/preview-version.txt`. Синхронизируй версию в `crates/path-app/Cargo.toml` и `Cargo.lock`.
- **Лёгкая сборка** получает тег `light-vX.Y.Z` из `preview/Cargo.toml`. Выпуск 0.3.5 сохранил тег `v0.3.5`. При изменении Peek, Find или Disk обнови версию инструмента в `preview/assets`, версию комплекта и `preview/Cargo.lock`. В один выпуск входят все четыре установщика.

Для повторного запуска выбери в [Actions](https://github.com/native-rs/path/actions) нужную сборку и нажми **Run workflow** для `main`.
