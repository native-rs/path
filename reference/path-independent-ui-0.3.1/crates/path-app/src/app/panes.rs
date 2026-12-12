use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PaneSide {
    Left,
    Right,
}

impl PaneSide {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

pub(super) struct Panes<T> {
    left: T,
    right: Option<T>,
    active: PaneSide,
}

pub(super) fn valid_transfer(files: &[PathBuf], destination: &Path) -> bool {
    let destination_name = destination.to_string_lossy().to_lowercase();
    let ancestors: Vec<_> = destination
        .ancestors()
        .map(|path| path.to_string_lossy().to_lowercase())
        .collect();
    !files.is_empty()
        && files.iter().all(|file| {
            file.is_absolute()
                && file.parent().is_some_and(|parent| {
                    parent.to_string_lossy().to_lowercase() != destination_name
                })
                && !ancestors.contains(&file.to_string_lossy().to_lowercase())
        })
}

impl<T> Panes<T> {
    pub fn new(left: T) -> Self {
        Self {
            left,
            right: None,
            active: PaneSide::Left,
        }
    }

    pub fn is_split(&self) -> bool {
        self.right.is_some()
    }

    pub fn split(&mut self, right: T) {
        self.right = Some(right);
    }

    pub fn unsplit(&mut self) {
        if let Some(right) = self.right.take()
            && self.active == PaneSide::Right
        {
            self.left = right;
        }
        self.active = PaneSide::Left;
    }

    pub fn active_side(&self) -> PaneSide {
        self.active
    }

    pub fn activate(&mut self, side: PaneSide) -> bool {
        if side == self.active || self.get(side).is_none() {
            return false;
        }
        self.active = side;
        true
    }

    pub fn get(&self, side: PaneSide) -> Option<&T> {
        match side {
            PaneSide::Left => Some(&self.left),
            PaneSide::Right => self.right.as_ref(),
        }
    }

    pub fn get_mut(&mut self, side: PaneSide) -> Option<&mut T> {
        match side {
            PaneSide::Left => Some(&mut self.left),
            PaneSide::Right => self.right.as_mut(),
        }
    }

    pub fn active(&self) -> &T {
        self.get(self.active).expect("active pane is open")
    }

    pub fn active_mut(&mut self) -> &mut T {
        self.get_mut(self.active).expect("active pane is open")
    }
}

#[derive(Clone)]
pub(super) struct Tab {
    history: Vec<PathBuf>,
    position: usize,
}

impl Tab {
    pub fn new(path: PathBuf) -> Self {
        Self {
            history: vec![path],
            position: 0,
        }
    }

    pub fn path(&self) -> &Path {
        &self.history[self.position]
    }

    pub fn go(&mut self, path: PathBuf) {
        if self.path() != path {
            self.history.truncate(self.position + 1);
            self.history.push(path);
            self.position += 1;
        }
    }

    pub fn can_step(&self, delta: isize) -> bool {
        self.position
            .checked_add_signed(delta)
            .is_some_and(|index| index < self.history.len())
    }

    pub fn step(&mut self, delta: isize) -> bool {
        if !self.can_step(delta) {
            return false;
        }
        self.position = self.position.saturating_add_signed(delta);
        true
    }
}
