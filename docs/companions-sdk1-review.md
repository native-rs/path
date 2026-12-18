# Peek, Find and Disk: SDK 1.0 portable review

This branch adds a separate Cargo workspace for the three independent Windows x64 file tools.
It does not change the full Path product, the legacy preview build, the public component manifests,
Hub rules, installers, workflows, tags or releases. Workspace version `0.1.1` identifies this
portable candidate and its PE resources; it is **not** a published upgrade.

```powershell
Set-Location preview/companions-sdk1
cargo build --locked --profile fast --target x86_64-pc-windows-msvc --bins
```

Outputs: `target/x86_64-pc-windows-msvc/fast/{Peek,Find,Disk}.exe`.
SDK/native-ui 1.0 is pinned at
[464e45a](https://github.com/native-rs/sdk/commit/464e45acd02f2d439414db23b2709c9f49af5260);
its Design 2.9.0 token file matches
[2ad196d](https://github.com/native-rs/design/commit/2ad196d9a4d106831f4df29f02643071a7b9f803).
The tools use shared SDK window, field, button and progress components, keep result lists virtualized
and retain the existing protocol and file scanning. Find drops old results on query edit.

## Evidence and limits

- The entire `preview` Git tree is byte-identical to reviewed source `7a365d5`
  (`2e9256a4437347482499d4ad2996ea7f12d020b4`). The other parent change is outside
  `preview`: Path's Windows settings catalogue.
- [Exact MSVC build and standalone smoke](https://github.com/native-rs/path/actions/runs/50241916701):
  Peek PNG + picker cancel, Disk scan + F5 and standalone Esc passed. The original Find run lost input
  focus in its stale-row probe; the [no-build replay](https://github.com/native-rs/path/actions/runs/50243126664)
  used the same Find.exe and verified old-row invalidation, correct keyboard input focus, new match
  after Enter and copy of the correct path. Those runners were at 820×584, 96 DPI on Windows Server.
- The original programs and packages remain untouched. No clean setup, Hub/Path UI route, physical
  Windows 11/high-DPI verification, or performance claim is included.
- **Install/release gate:** do not offer these binaries as updates to NSIS 0.1.0. The shared
  installer still requires verified ownership of legacy registrations and rollback for managed
  files, ARP metadata and shortcuts, followed by a disposable Windows migration test.
