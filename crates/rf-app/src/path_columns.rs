//! Layout metadata for the Path file table. Saved column names are part of the settings format.

/// The Details columns after Name that can be put in another order. (Name stays first: it stands still while the others scroll.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColKey {
    Tags,
    Git,
    Sync,
    GitMessage,
    GitAuthor,
    GitDate,
    GitHash,
    Modified,
    Created,
    Kind,
    Size,
}

impl ColKey {
    /// Keep the primary file metadata next to the fixed Name column.
    pub(crate) const DEFAULT: [ColKey; 11] = [
        ColKey::Size,
        ColKey::Modified,
        ColKey::Kind,
        ColKey::Created,
        ColKey::Tags,
        ColKey::Git,
        ColKey::Sync,
        ColKey::GitMessage,
        ColKey::GitAuthor,
        ColKey::GitDate,
        ColKey::GitHash,
    ];

    /// The name the order is saved under.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ColKey::Tags => "tags",
            ColKey::Git => "git",
            ColKey::Sync => "sync",
            ColKey::GitMessage => "git_message",
            ColKey::GitAuthor => "git_author",
            ColKey::GitDate => "git_date",
            ColKey::GitHash => "git_hash",
            ColKey::Modified => "modified",
            ColKey::Created => "created",
            ColKey::Kind => "type",
            ColKey::Size => "size",
        }
    }

    pub(crate) fn of_name(name: &str) -> Option<ColKey> {
        ColKey::DEFAULT.into_iter().find(|k| k.name() == name)
    }

    /// The commit column `i` (message, author, date, hash).
    pub(crate) fn commit(i: usize) -> ColKey {
        [ColKey::GitMessage, ColKey::GitAuthor, ColKey::GitDate, ColKey::GitHash][i.min(3)]
    }
}

/// The order the columns stand in: the saved names first (unknown ones and repeats skipped), then every column they do not name, in
/// its default place. Pure.
pub(crate) fn col_order(saved: &[String]) -> Vec<ColKey> {
    let mut out: Vec<ColKey> = Vec::with_capacity(ColKey::DEFAULT.len());
    for k in saved.iter().filter_map(|n| ColKey::of_name(n)) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    for k in ColKey::DEFAULT {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The order after the column `from` was dropped on the column `to`: it takes `to`'s place, and `to` and those between move one
/// place towards where `from` was (as Explorer moves a header). Pure.
pub(crate) fn col_moved(order: &[ColKey], from: ColKey, to: ColKey) -> Vec<ColKey> {
    let mut v = order.to_vec();
    let (Some(a), Some(b)) = (v.iter().position(|k| *k == from), v.iter().position(|k| *k == to)) else { return v };
    let k = v.remove(a);
    v.insert(b, k);
    v
}

#[cfg(test)]
mod col_order_tests {
    use super::{ColKey, col_moved, col_order};

    #[test]
    fn primary_file_metadata_has_priority_in_the_default_order() {
        let columns = col_order(&[]);
        assert_eq!(&columns[..3], &[ColKey::Size, ColKey::Modified, ColKey::Kind]);
    }

    #[test]
    fn the_saved_order_comes_first_and_the_rest_keep_their_places() {
        assert_eq!(col_order(&[]), ColKey::DEFAULT.to_vec());
        let saved: Vec<String> = ["size", "type", "nonsense", "size"].iter().map(|s| s.to_string()).collect();
        let o = col_order(&saved);
        assert_eq!(&o[..2], &[ColKey::Size, ColKey::Kind]);
        assert_eq!(o.len(), ColKey::DEFAULT.len(), "every column once");
        assert_eq!(o[2], ColKey::Modified, "then the default order");
    }

    #[test]
    fn a_dropped_header_takes_the_place_of_the_one_it_was_dropped_on() {
        let o = [ColKey::Modified, ColKey::Created, ColKey::Kind, ColKey::Size];
        // Name, Size, Type, Date modified (the Discord wish)
        assert_eq!(col_moved(&o, ColKey::Size, ColKey::Modified), vec![ColKey::Size, ColKey::Modified, ColKey::Created, ColKey::Kind]);
        assert_eq!(col_moved(&o, ColKey::Modified, ColKey::Size), vec![ColKey::Created, ColKey::Kind, ColKey::Size, ColKey::Modified]);
        assert_eq!(col_moved(&o, ColKey::Kind, ColKey::Kind), o.to_vec(), "on itself: nothing");
    }
}
