use serde::{Deserialize, Deserializer, Serialize};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(super) struct Pins(#[serde(deserialize_with = "restore")] Vec<PathBuf>);

impl Pins {
    pub fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|entry| same_path(entry, path))
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().map(PathBuf::as_path)
    }

    pub fn toggle(&mut self, path: &Path) -> bool {
        if let Some(index) = self.0.iter().position(|entry| same_path(entry, path)) {
            self.0.remove(index);
            return false;
        }
        if path.is_absolute() {
            self.0.push(path.to_owned());
            return true;
        }
        false
    }
}

fn restore<'de, D: Deserializer<'de>>(data: D) -> Result<Vec<PathBuf>, D::Error> {
    let mut pins = Pins::default();
    for path in Vec::<PathBuf>::deserialize(data)? {
        if path.is_absolute() && !pins.contains(&path) {
            pins.0.push(path);
        }
    }
    Ok(pins.0)
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    let left: Vec<_> = left.as_os_str().encode_wide().collect();
    let right: Vec<_> = right.as_os_str().encode_wide().collect();
    unsafe { CompareStringOrdinal(&left, &right, true) == CSTR_EQUAL }
}
