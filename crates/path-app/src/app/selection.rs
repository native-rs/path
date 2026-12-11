use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
};

#[derive(Default)]
pub(super) struct Selection {
    names: BTreeSet<OsString>,
    anchor: Option<OsString>,
    lead: Option<OsString>,
}

#[derive(Clone, Copy)]
pub(super) enum SelectionMode {
    Replace,
    Toggle,
    Range,
    ExtendRange,
}

impl Selection {
    pub fn contains(&self, name: &OsStr) -> bool {
        self.names.contains(name)
    }
    pub fn len(&self) -> usize {
        self.names.len()
    }
    pub fn lead(&self) -> Option<&OsStr> {
        self.lead.as_deref()
    }

    pub fn iter(&self) -> impl Iterator<Item = &OsStr> {
        self.names.iter().map(OsString::as_os_str)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn retain_visible<'a>(&mut self, names: impl IntoIterator<Item = &'a OsStr>) {
        if self.names.is_empty() {
            return;
        }
        let visible: BTreeSet<_> = names
            .into_iter()
            .filter(|name| self.names.contains(*name))
            .collect();
        self.names.retain(|name| visible.contains(name.as_os_str()));
        if self
            .lead
            .as_deref()
            .is_none_or(|name| !self.names.contains(name))
        {
            self.lead = self.names.first().cloned();
        }
        if self
            .anchor
            .as_deref()
            .is_none_or(|name| !self.names.contains(name))
        {
            self.anchor = self.lead.clone();
        }
    }

    pub fn all(&mut self, names: impl IntoIterator<Item = impl AsRef<OsStr>>) {
        self.names = names
            .into_iter()
            .map(|name| name.as_ref().to_owned())
            .collect();
        if self
            .lead
            .as_deref()
            .is_none_or(|name| !self.names.contains(name))
        {
            self.lead = self.names.first().cloned();
        }
        self.anchor = self.lead.clone();
    }

    pub fn choose<'a>(
        &mut self,
        index: usize,
        names: impl IntoIterator<Item = &'a OsStr>,
        mode: SelectionMode,
    ) {
        let mut names = names.into_iter();
        if matches!(mode, SelectionMode::Range | SelectionMode::ExtendRange) {
            let names: Vec<_> = names.collect();
            let Some(name) = names.get(index) else { return };
            let anchor = self
                .anchor
                .as_deref()
                .and_then(|anchor| names.iter().position(|name| *name == anchor))
                .unwrap_or(index);
            if matches!(mode, SelectionMode::Range) {
                self.names.clear();
            }
            self.names.extend(
                names[anchor.min(index)..=anchor.max(index)]
                    .iter()
                    .map(|name| (*name).to_owned()),
            );
            self.anchor = Some(names[anchor].to_owned());
            self.lead = Some((*name).to_owned());
            return;
        }
        let Some(name) = names.nth(index) else { return };
        if matches!(mode, SelectionMode::Replace) {
            self.names.clear();
        }
        let removed = matches!(mode, SelectionMode::Toggle) && self.names.remove(name);
        self.anchor = Some(name.to_owned());
        if removed {
            self.lead = self.names.first().cloned();
        } else {
            self.names.insert(name.to_owned());
            self.lead = Some(name.to_owned());
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Density {
    Compact,
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl Density {
    pub const fn step(self, enlarge: bool) -> Self {
        match (self, enlarge) {
            (Self::Compact, true) | (Self::Large, false) => Self::Normal,
            (Self::Normal, true) | (Self::ExtraLarge, false) => Self::Large,
            (_, true) => Self::ExtraLarge,
            (_, false) => Self::Compact,
        }
    }

    pub const fn row_height(self) -> f32 {
        let metrics = native_ui::Theme::LIGHT.metrics;
        match self {
            Self::Compact => metrics.row_height as f32,
            Self::Normal => metrics.roomy_row_height as f32,
            Self::Large => 48.,
            Self::ExtraLarge => 62.,
        }
    }

    pub const fn icon_size(self) -> f32 {
        let base = native_ui::Theme::LIGHT.metrics.icon_size as f32;
        match self {
            Self::Compact => base - 2.,
            Self::Normal => base,
            Self::Large => base + 6.,
            Self::ExtraLarge => base + 14.,
        }
    }

    pub const fn tile_width(self) -> f32 {
        match self {
            Self::Compact => 100.,
            Self::Normal => 124.,
            Self::Large => 148.,
            Self::ExtraLarge => 180.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn select_range_toggle_and_select_all_keep_a_lead() {
        let names = ["Первый", "Б", "В", "Последний"].map(OsStr::new);
        let mut selection = Selection::default();
        selection.choose(1, names, SelectionMode::Replace);
        selection.choose(3, names, SelectionMode::Range);
        assert_eq!(selection.len(), 3);
        assert_eq!(selection.lead(), Some(names[3]));
        selection.choose(2, names, SelectionMode::Toggle);
        assert_eq!(selection.len(), 2);
        assert!(!selection.contains(names[2]));
        selection.all(names);
        assert_eq!(selection.len(), 4);
        selection.clear();
        assert_eq!(selection.lead(), None);
    }

    #[test]
    fn density_is_bounded_and_changes_both_icons_and_rows() {
        let regular = Density::default();
        let mut expanded = regular;
        let mut compact = regular;
        for _ in 0..20 {
            expanded = expanded.step(true);
            compact = compact.step(false);
        }
        assert!(expanded.row_height() > regular.row_height());
        assert!(regular.row_height() > compact.row_height());
        assert!(expanded.icon_size() > regular.icon_size());
        assert_eq!(expanded, expanded.step(true));
        assert_eq!(compact, compact.step(false));
    }

    #[test]
    fn filtering_excludes_previously_selected_invisible_files() {
        let names = ["видимый.txt", "скрытый.txt"].map(OsStr::new);
        let mut selection = Selection::default();
        selection.all(names);
        selection.choose(1, names, SelectionMode::Range);
        selection.retain_visible([names[0]]);
        assert_eq!(selection.iter().collect::<Vec<_>>(), [names[0]]);
        assert_eq!(selection.lead(), Some(names[0]));
    }
}
