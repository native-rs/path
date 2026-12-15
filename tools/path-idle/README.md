# Path 0.3.72 DirectLook idle A/B (research only)

The two-file Rust candidate enables no new preference. Space, an explicit Open, or Compare
still starts directlook.exe through existing IPC. It skips speculative startup only when
there is no system-wide Space hook to register. The Windows logon/standalone path is separate
and unchanged. In .72 the retained DirectLook tray field is not read outside configuration.

Use the explicit diagnostic branch **bench/path-072-directlook-idle**, based on
06adeaf67eafd74067c10e2618a6c7a31d00fd47. No packaging, release creation, installation or
shell rerouting is part of the read-only workflow. Baseline is the exact published
Path 0.3.72 binary extracted from the verified installer without ever running Setup.
Both runs use the same released DirectLook binary and settings seed. The helper
PathAB.cs is copied byte-for-byte from 47df5dad372befb39b2b4398b218af2f9d1727f1,
the checkout of the earlier successful benchmark run 49573569231. Its SHA-256 is
490234e5d95e8f22d870e659fa130dabbeb31b34f518acba190c77d0632efc20.

For a separate disposable Windows 11 desktop, the equivalent runner uses Windows
PowerShell in STA:

~~~powershell
powershell.exe -STA -NoLogo -NoProfile -File tools/path-idle/measure-directlook.ps1 -BaselinePath C:\verified-072\Path.exe -CandidatePath C:\candidate-072\Path.exe -CandidateSha256 '<CI-produced SHA-256>' -ProbeSource tools\path-idle\PathAB.cs -Result C:\runner-temp\path-idle-pairs.json -Pairs 3 -IdleSeconds 120
~~~

Both variants retain indexing on the identical byte-verified 10,000-file NTFS folder and use
a fresh isolated settings profile and matching real Details rows/viewport. All process
CPU is from Windows Job accounting. Once per second, the report samples PID, creation time,
CPU (user/kernel/total), private bytes and working set separately for the app, DirectLook
and any other owned descendants. The per-instance CPU delta uses PID plus creation time;
the signed residual against the Job total captures unsampled short-lived activity and
measurement timing. Working-set sums can double-count shared pages. CPU and memory are
not compared to Explorer's shared shell process here.

First Space must find zero existing DirectLook processes for the candidate and a ready
existing one for the baseline. The report retains the process snapshots and UTC input
timestamp, plus the identity and creation time of the process that displayed the actual
two-color PNG. A visible title or placeholder alone doesn't pass. The artifact includes
one real proof crop per variant, raw 120-second traces, paired deltas, and any first failure,
but neither binary nor a user-facing installer.

The first SSD walk can begin after Path's five-second index start. A minimum around 60
seconds of inactivity applies to a replay failure/rebuild of a loaded index or a spinning
disk, not to all startup. This fixture uses isolated index roots and fresh profiles;
separate established-index resume cases are required before generalizations.

This is Windows CI screening, not release authorization. Require a reproducible drop in
idle private bytes, no idle CPU regression, normal browse/scroll readiness and acceptable
first-preview cost before merging. Three pairs are a screen, not a population p95 claim.
For a release decision use additional alternating pairs on matched Windows 11 hardware,
and confirm explicitly enabled system-wide Space and normal preview/exit behavior.

### Recheck of Windows run 49586471103

The archive `16905955986` (verified GitHub ZIP SHA-256 `5f9dc28f735320e61d21bd9ac4814cb27e67b161a6516eff46ca885e0d912271`) contains one baseline idle series and error `Did not navigate to the isolated preview fixture`, not candidate results or screenshots. The old probe accepted a bare filename or `.txt`; this fixture is `preview-proof.png` and the released settings default shows extensions. The corrected probe distinguishes folder navigation from a visible owned, exact known PNG row. A failed trial logs the exact stage and exception and, when owned foreground exists, the live window image. The test still requires actual Space and both known fixture colors on an owned DirectLook window; it does not treat an HWND alone as success.

`bench/path-072-directlook-idle-recheck` runs a **non-performance baseline preflight** through the same scroll, navigation and actual first Space before starting the ~25 minute candidate build. The earlier workflow did not retain the candidate executable, only its digest `985e340c…2069`; it is not recoverable from that artifact. Rebuild only `Path.exe` from exact old candidate source `d08be69346abf33da4c3525fe5303c529be97f1a`, check that it is not the public baseline, and upload the new executable, SHA-256 and provenance before any paired timing. Equality to the old unretained digest is logged, not assumed. Retrieve this retained candidate for any later harness-only recheck. The real benchmark still uses 3 alternating pairs, 120 seconds per trial, the same pinned shipping payload/helper/settings, and PID + creation-time accounting. No app, installation, update, user registry or release changes are made by this branch.

The follow-up preflight `49594587930` did navigate and click the right PNG. Its failure screenshot shows the selected `preview-proof.png` and both fixture colors already painted in the DirectLook overlay, but the test still looked for the bare initial window title. Path 0.3.72 `look/viewers/image.rs:54–70` prepares `192×96: preview-proof.png` when dimensions are known, and `look/window.rs:340–346` applies that ready title. `bench/path-072-directlook-idle-recheck-v2` requires this exact decoded title **and** the existing DirectLook job/image owner and both actual screen colors. No fallback to a filename-only title, Path-owned pixels, or a synthetic preview. Failure evidence records owned visible-window captions and bounds; a screenshot from the failed run is not an elapsed-time measurement or candidate performance result.

The next selection-only recheck establishes the exact PNG row is selected (`SelectionItem.IsSelected`) before sending physical Space. The single-file fixture permits a bounded real Home selection if the click only focuses the list. The owned HWND, decoded caption and same on-screen red/green pixels remain independent mandatory gates.
