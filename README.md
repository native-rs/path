<p>
  <picture>
    <source media="(prefers-reduced-motion: no-preference)" srcset="media/showcase.webp" type="image/webp">
    <img src="media/showcase.png" alt="Path — файловый менеджер" width="1160">
  </picture>
</p>

Открой рабочую папку, найди нужный файл и разложи остальные. Файловый менеджер для повседневной работы в Windows.

В разработке · [Предложить сценарий](https://github.com/native-rs/path/issues/new)

## Что готовим

- **Меньше ходить по папкам.** Быстро возвращаться к местам, где лежат рабочие файлы, загрузки и архивы.
- **Чаще оставаться на клавиатуре.** Переходить между папками и выполнять привычные действия с файлами с клавиатуры.
- **Понимать, что происходит с копированием.** Видеть ход передачи прямо из файлового менеджера. Для этой части в native. задуман Flow.

## Пример

**Две папки и один рабочий процесс.** Открыть папку проекта, найти вчерашний файл и переместить его в архив. Отдельно продумываем навигацию с клавиатуры и связь с Flow для переноса.

## В составе native.

- [Flow](https://github.com/native-rs/flow) — очередь и ход файловых операций.
- [Pack](https://github.com/native-rs/pack) — отдельный архиватор native. Path показывает содержимое архива в файловой панели. Интеграция для запуска операций сжатия и распаковки из Path запланирована после проверки интерфейса Pack.

[Весь каталог](https://github.com/native-rs#компоненты)

## Локальная сборка Preview

Path 0.3.11 Preview для Windows x64 включает вкладки, две панели, настраиваемую боковую панель, контекстное меню и предпросмотр. Светлая и тёмная палитры используют токены native SDK. Навигация, команды и настройки используют Gravity UI Icons. Значки и миниатюры файлов и папок загружаются из Windows Shell. Замена файлов сохраняет обе версии для отмены и повтора. При следующем запуске Path предлагает продолжить прерванную операцию.

Для сборки нужны Rust 1.100.1, MSVC и Windows SDK для x64 и x86. Сборка приложения использует компилятор шейдеров `fxc.exe`. Для установщика нужен Inno Setup 6. Команды запускаются из папки репозитория.

```powershell
cargo build --locked --profile fast --target x86_64-pc-windows-msvc -p rf-app --bin rustyfiles --bin directlook
cargo build --locked --profile fast --target x86_64-pc-windows-msvc -p rf-dialog --lib
cargo build --locked --profile fast --target i686-pc-windows-msvc -p rf-dialog --lib
.\tools\package-preview.ps1 -BuildDirectory .\target\x86_64-pc-windows-msvc\fast -X86BuildDirectory .\target\i686-pc-windows-msvc\fast
```

Установщик появится в папке `dist`. Настройка «Dock и оболочка» → «Интеграция с Windows» → «Сделать диспетчером файлов по умолчанию» перенаправляет открытие папок в Path для текущей учётной записи Windows. На некоторых сборках Windows 11 перехват Win+E требует запущенного Path.

На первом запуске Setup можно включить интеграцию папок и системных диалогов отдельно. Path обслуживает стандартные диалоги COM в 64-битных и 32-битных приложениях, сохраняет их подписи и возвращает состояние дополнительных флажков, которые приложение читает после закрытия диалога. Настройки интеграции доступны после установки в разделе «Интеграция с Windows».

Эта ветка адаптирует основу [RustyFiles, ревизия 0a638aa](https://github.com/gelenmedya/rustyfiles/tree/0a638aa62b340f90cfd3138972535c84c0621192). [Лицензия MIT](LICENSE) и [лицензия Gravity UI Icons](crates/rf-app/assets/gravity/LICENSE) входят в установщик. Ревизия [native SDK](https://github.com/native-rs/sdk) закреплена в `vendor/native-sdk.source`.
