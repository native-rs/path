# Две сборки Path

Основной проводник Rebuilt собирается из корня. Его версия указана в `installer/preview-version.txt`. Сборка включает DirectLook и библиотеки диалогов x86 и x64.

В [preview](preview/) находится самостоятельная рабочая область Rust для лёгкого Path из комплекта Hub 0.6.0 и [Peek, Find и Disk](preview/FILE-TOOLS.md). Выполняйте команды для этих четырёх программ из каталога `preview`. У них отдельные Cargo.lock, ресурсы и установщик.

Снимок в `reference/path-preview-0.3.1` оставлен для сравнения.
