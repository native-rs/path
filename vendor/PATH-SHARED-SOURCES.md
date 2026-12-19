# Shared sources used by full Path

| Linked by the full app | Upstream pinned source | Scope |
| --- | --- | --- |
| native-ui (no GPUI controls feature) | native-rs/sdk `464e45ac` | Colors, control states, icons and typography for Path's own GPUI layout. The token file is unchanged. The pinned SDK now also generates shared desktop dimensions. Those dimensions cover Flow, Clip and Srez; they do not redesign Path. |
| Native Design | native-rs/design `2ad196d9` | The two token files in native-ui are byte-identical to upstream. |
| native-contracts | native-rs/sdk `464e45ac` | Same package for Path and Bridge; the component transport continues to work without an installed host. |
| native-bridge | native-rs/bridge `bf3383b6` | Path already calls its appearance and Win32 chrome helpers. Full library and upstream tests are pinned; linking it does not replace Explorer, install a service, or start native-host on login. |
| native-fs | native-rs/sdk `464e45ac` | Full Path uses volume capacity. Its old vendored folder-icon hint has no callers anywhere in the released source tree; canonical SDK listing, copy, long-path rename and volume capacity were checked on Windows before removing the unused fork. |
| Native installer | native-rs/sdk `e35bcb81` | Independent, newer rollback/checkbox build. Not downgraded. |

Cloning each component is unnecessary for a normal build. `python tools/check-native-source-pins.py` checks committed upstream tree/blob identities including the complete native-fs crate. The single manifest adaptation in Bridge points it at the sibling SDK contract crate; it does not edit wire logic.

The stock Path theme and geometry are the reference. Updating the libraries here does not require replacing its UI framework or turning on a universal Windows override. Tests launch an installed full Path and exercise real providers, opt-outs, profile parsing, shared IPC, shortcuts and accessibility. A hosted Windows Server pass is not a Windows 11 visual certification.
