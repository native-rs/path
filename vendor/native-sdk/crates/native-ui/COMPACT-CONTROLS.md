# Compact control-centre composition

`Frame::flat_sidebar_frame(mark)`, `Navigation::compact_navigation()`, `NavItem::help(text)` and `Button::compact_row[_width]` are optional layout choices transferred from the shipped native Hub. They do not change the default Path layout, colors, assets or Windows associations. Use the same Design 2.9 theme with both layouts; the app owns its logo and navigation copy.

For an already laid-out custom button, use `NativeTheme::button_accessibility` to attach its semantic role, stable ID, translated label and an inset keyboard focus ring without changing resting geometry. Let GPUI deliver the existing click handler for activation; do not attach a second handler for the same key. Stock Windows controls remain the fallback when the application is not enabled. The native installer and per-capability routing are separate concerns.
