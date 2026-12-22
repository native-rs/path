# Peek, Find and Disk: isolated Design 2.11 candidate

Based directly on the published lightweight source tag `light-v0.3.7` (44b7f81e), not on the full Path product. No version bump, release, installer replacement, Hub catalogue change or new shell integration. The installer recipes remain version 0.1.2 for disposable testing only. Do not distribute these QA packages as updates.

| Layer | Actual runtime input |
| --- | --- |
| UI / contract / installer | [SDK 67d01a27](https://github.com/native-rs/sdk/commit/67d01a2783b73f288c7a04e0262c3ce936ded147), pinned in Cargo.toml, Cargo.lock and the candidate packaging contract |
| Design | [2.11.0 / e488e7f6](https://github.com/native-rs/design/commit/e488e7f63f20c4ba1b91cd7e6abf94af548e8d39); both UI and desktop token blobs must match the SDK at build time |
| Handoff | `native-contracts` validates the request, intended recipient, operation and path via the installed component catalogue. Neither Bridge nor Shell is required for a standalone launch. There is no vendored Bridge update. |

Direct file/folder arguments and a normal Path handoff enter the same appearance setup. The SDK reads the user's profile, including independent accents (`accent.peek`, `accent.find`, `accent.disk`), density and material. If no shared theme has been selected, existing Core theme preferences still apply. The actual component ICO resources and traditional compact frame are unchanged; no icon tile, coloured plate or new logo was added. The Design token map currently specifies no unique default accent for these three, so the SDK fallback applies unless the person chooses one.

The candidate branch workflow builds all three exact x64 PEs and the pinned SDK setup, verifies sealed byte receipts, tests the pure appearance rules and exercises real standalone launch/install/uninstall, followed by the published Path 0.3.77 UI with each candidate. The tests drive Ctrl+Shift+P: absent or disabled means Path's built-in UI; enabled means the exact locally-built external program must become a foreground window. Screenshots are QA artifacts, not evidence from Windows 11 hardware.
