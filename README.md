<picture>
  <source media="(prefers-color-scheme: dark)" srcset="media/path-dark.svg">
  <img src="media/path-light.svg" alt="Path — файловый менеджер" width="100%">
</picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="media/logo-dark.svg"><img src="media/logo-light.svg" width="24" height="24" alt=""></picture> Открой рабочую папку, найди нужный файл и разложи остальные. Файловый менеджер для повседневной работы в Windows.

В разработке · [Предложить сценарий](https://github.com/native-rs/path/issues/new)

## Что готовим

- **Меньше ходить по папкам.** Быстро возвращаться к местам, где лежат рабочие файлы, загрузки и архивы.
- **Чаще оставаться на клавиатуре.** Переходить между папками и выполнять привычные действия с файлами с клавиатуры.
- **Понимать, что происходит с копированием.** Видеть ход передачи прямо из файлового менеджера. Для этой части в native. задуман Flow.

## Пример

**Две папки и один рабочий процесс.** Открыть папку проекта, найти вчерашний файл и переместить его в архив. Отдельно продумываем навигацию с клавиатуры и связь с Flow для переноса.

## В составе native.

[Flow](https://github.com/native-rs/flow)

[Весь каталог](https://github.com/native-rs#компоненты)
