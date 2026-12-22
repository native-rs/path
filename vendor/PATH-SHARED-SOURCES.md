# Shared sources used by full Path

| Linked by the full app | Upstream pinned source | Scope |
| --- | --- | --- |
| native-ui (no GPUI controls feature) | native-rs/sdk `67d01a27` | Colors, control states, icons and typography for Path's own GPUI layout. Design 2.11 tokens are shared; full Path keeps its own GPUI layout. |
| Native Design | native-rs/design `e488e7f6` | The two token files in native-ui are byte-identical to upstream. |
| native-contracts | native-rs/sdk `67d01a27` | Same package for Path and Bridge; the component transport continues to work without an installed host. |
| native-bridge | native-rs/bridge `80cc2c43` | Path already calls its appearance and Win32 chrome helpers. Full library and upstream tests are pinned; linking it does not replace Explorer, install a service, or start native-host on login. |
| native-fs | native-rs/sdk `67d01a27` | Full Path uses volume capacity. Its old vendored folder-icon hint has no callers anywhere in the released source tree; canonical SDK listing, copy, long-path rename and volume capacity were checked on Windows before removing the unused fork. |
| Native installer | native-rs/sdk `67d01a27` | Same pinned revision as the runtime; includes the 0.3.77 retry/rollback workspace fix. |

Cloning each component is unnecessary for a normal build. `python tools/check-native-source-pins.py` checks committed upstream tree/blob identities including the complete native-fs crate. Two manifest path adaptations in Bridge point to the sibling SDK contract and window-chrome crates. Wire protocol 1.2 is unchanged.

The stock Path theme and geometry are the reference. Updating the libraries here does not require replacing its UI framework or turning on a universal Windows override. Tests launch an installed full Path and exercise real providers, opt-outs, profile parsing, shared IPC, shortcuts and accessibility. A hosted Windows Server pass is not a Windows 11 visual certification.
