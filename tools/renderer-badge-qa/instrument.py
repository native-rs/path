"""Temporary on-runner markers and UIA labels; not part of the production patch."""
from pathlib import Path


def insert(path, changes):
    p = Path(path)
    code = p.read_text(encoding='utf-8')
    for old, new in changes:
        if code.count(old) != 1:
            raise SystemExit(f'Source drift: {path}: {old[:100]!r}')
        code = code.replace(old, new)
    p.write_text(code, encoding='utf-8')


workspace = 'crates/rf-app/src/workspace.rs'
insert(workspace, [
    (
        '        self.renderer_badge_watch = Some(cx.spawn(async move |this, cx| {\n',
        '        log::info!(target: "rustyfiles::renderer_badge_qa", "BADGE_QA start");\n'
        '        self.renderer_badge_watch = Some(cx.spawn(async move |this, cx| {\n',
    ),
    (
        '    fn sync_renderer_badge_watch(&mut self, visible: bool, cx: &Context<Self>) {\n'
        '        if !visible {\n            self.renderer_badge_watch = None;\n',
        '    fn sync_renderer_badge_watch(&mut self, visible: bool, cx: &Context<Self>) {\n'
        '        if !visible {\n'
        '            if self.renderer_badge_watch.is_some() {\n'
        '                log::info!(target: "rustyfiles::renderer_badge_qa", "BADGE_QA stop");\n'
        '            }\n'
        '            self.renderer_badge_watch = None;\n',
    ),
    (
        '            if !s.show_perf_info || !s.show_statusbar {\n                this.renderer_badge_watch = None;\n',
        '            if !s.show_perf_info || !s.show_statusbar {\n'
        '                if this.renderer_badge_watch.is_some() {\n'
        '                    log::info!(target: "rustyfiles::renderer_badge_qa", "BADGE_QA stop");\n'
        '                }\n'
        '                this.renderer_badge_watch = None;\n',
    ),
    (
        '                let now = (gpui_windows::hybrid::switch_count(), gpui_windows::hybrid::mode());\n',
        '                log::info!(target: "rustyfiles::renderer_badge_qa", "BADGE_QA tick");\n'
        '                let now = (gpui_windows::hybrid::switch_count(), gpui_windows::hybrid::mode());\n',
    ),
    (
        '        .id("renderer-badge")\n',
        '        .id("renderer-badge")\n        .role(Role::Button).aria_label("QA visible renderer badge")\n',
    ),
])

settings = 'crates/rf-app/src/settings_view.rs'
insert(settings, [
    (
        '    let id: ElementId = id.into();\n    let track: AnyElement = if p.liquid {\n',
        '    let id: ElementId = id.into();\n'
        '    let qa_badge_preference = id == ElementId::from("perf-info");\n'
        '    let track: AnyElement = if p.liquid {\n',
    ),
    (
        '        let track = h_flex()\n            .id(id)\n            .w(px(f32::from(m.switch_width)))\n',
        '        let track = h_flex()\n            .id(id)\n'
        '            .when(qa_badge_preference, |d| d.role(Role::Button).aria_label("QA renderer badge preference"))\n'
        '            .w(px(f32::from(m.switch_width)))\n',
    ),
])
