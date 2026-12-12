use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallMode {
    Portable,
    Preview,
    Stable,
}

impl InstallMode {
    pub fn from_marker(marker: Option<&str>) -> Self {
        match marker.map(str::trim) {
            Some("native.Path") => Self::Stable,
            Some("native.Path.Preview") => Self::Preview,
            _ => Self::Portable,
        }
    }

    pub fn app_id(self) -> &'static str {
        match self {
            Self::Stable => "native.Path",
            Self::Portable | Self::Preview => "native.Path.Preview",
        }
    }

    pub fn instance_name(self, executable: &Path) -> String {
        match self {
            Self::Stable => self.app_id().into(),
            Self::Preview => format!("{}.Setup", self.app_id()),
            Self::Portable => {
                let mut hash = DefaultHasher::new();
                executable.hash(&mut hash);
                format!("{}.{:x}", self.app_id(), hash.finish())
            }
        }
    }

    pub fn installs_updates(self) -> bool {
        self == Self::Stable
    }

    pub fn preferences_path(self, executable: &Path, config_dir: Option<&Path>) -> Option<PathBuf> {
        let product = match self {
            Self::Stable => "Path",
            Self::Preview => "Path Preview",
            Self::Portable => return Some(executable.with_file_name("path-settings.json")),
        };
        config_dir.map(|dir| dir.join("native.").join(product).join("settings.json"))
    }
}

/// Protect stable and unrecognised installations during a preview setup.
pub fn can_replace_from_preview(existing_marker: Option<&str>) -> bool {
    InstallMode::from_marker(existing_marker) == InstallMode::Preview
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn preview_may_only_replace_another_preview() {
        assert!(can_replace_from_preview(Some("native.Path.Preview\r\n")));
        for marker in [None, Some("native.Path"), Some("other")] {
            assert!(!can_replace_from_preview(marker));
        }
    }

    #[test]
    fn preview_setup_gets_its_own_settings_and_never_uses_stable_updates() {
        let exe = Path::new(r"C:\Apps\Path Preview\Path.exe");
        let data = Path::new(r"C:\Users\User\AppData\Local");
        let preview = InstallMode::from_marker(Some("native.Path.Preview\r\n"));
        let stable = InstallMode::from_marker(Some("native.Path"));
        assert_eq!(preview, InstallMode::Preview);
        assert_eq!(stable, InstallMode::Stable);
        assert_eq!(preview.app_id(), "native.Path.Preview");
        assert_eq!(stable.app_id(), "native.Path");
        assert!(!preview.installs_updates());
        assert!(stable.installs_updates());
        assert_eq!(
            preview.preferences_path(exe, Some(data)).unwrap(),
            data.join("native.")
                .join("Path Preview")
                .join("settings.json")
        );
        assert_eq!(
            stable.preferences_path(exe, Some(data)).unwrap(),
            data.join("native.").join("Path").join("settings.json")
        );
        assert_ne!(preview.instance_name(exe), stable.instance_name(exe));
    }

    #[test]
    fn unknown_or_missing_marker_uses_the_portable_installation_identity() {
        let exe = Path::new(r"C:\Tools\Path.exe");
        for marker in [None, Some(""), Some("native.Path.dev")] {
            let mode = InstallMode::from_marker(marker);
            assert_eq!(mode, InstallMode::Portable);
            assert!(!mode.installs_updates());
            assert_eq!(
                mode.preferences_path(exe, None),
                Some(exe.with_file_name("path-settings.json"))
            );
        }
    }
}
