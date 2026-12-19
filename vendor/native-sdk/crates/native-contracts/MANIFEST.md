# Native SDK · local discovery, schema 1

Install a trusted program under `%LOCALAPPDATA%\Programs\native\apps\peek\`. Place `peek.exe` first and publish `native.json` last. Remove the manifest first when uninstalling. A standalone launch requires neither Hub nor Bridge.

```json
{
  "id": "native.peek",
  "name": "Peek",
  "group": "files",
  "help": "Предпросмотр файлов",
  "about": "Просматривай изображения и текст без запуска редактора.",
  "tags": "просмотр фото текст",
  "schema": 1,
  "version": "0.1.0",
  "intents": [
    "file.preview"
  ]
}
```

The suffix of the app ID, folder and executable stem must match. Existing built-in IDs are reserved. Use UTF-8, up to 8192 bytes and a numeric three-part version. Allowed groups are files, tools and system. Name and help are required, up to 32 and 72 characters. Optional about and tags allow 600 and 160 characters. Use plain text. Unknown fields, duplicate intents, symbolic links and Windows reparse points are rejected. The discovery pass considers up to 513 directory entries and lists at most 96 valid manifests. Check `Catalog::snapshot().rejected` for problems.

The default action starts the executable without arguments. To offer contextual actions, choose from `file.preview`, `file.open`, `folder.search` and `folder.analyze`. Query `Catalog::providers` or send `Action::Providers` through Bridge. Request a specific target with `Action::OpenWith` and an absolute path. SDK checks the sender's integration setting and resolves the recipient again at dispatch. The child receives `--native-request` with a framed request on stdin. Check the recipient, intent and current file type, then call `runtime::acknowledge` on stdout within five seconds or the sender ends the child process. Fall back to a picker if launched independently.

These are local declarations by programs running as the same user. The directory is user-writable and discovery does not authenticate a publisher or authorize an update. Only pass paths to trusted providers. The manifest cannot supply shell commands, executable paths, installer URLs or startup commands. Hub's package allowlist is separate.

Run `cargo test -p native-contracts --test manifest` to exercise discovery and preferences.
