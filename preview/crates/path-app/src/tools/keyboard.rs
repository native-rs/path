//! Selection and focus-order logic for the independent Find/Disk result lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    Commands,
    Query,
    Results,
}

pub(super) fn stops(find: bool, have_results: bool) -> Vec<Stop> {
    let mut order = vec![Stop::Commands];
    if find {
        order.push(Stop::Query);
    }
    if have_results {
        order.push(Stop::Results);
    }
    order
}

pub(super) fn next_stop(stops: &[Stop], current: Option<Stop>, back: bool) -> Stop {
    let index = current.and_then(|stop| stops.iter().position(|&s| s == stop));
    let i = match (index, back) {
        (Some(i), false) => (i + 1) % stops.len(),
        (Some(i), true) => (i + stops.len() - 1) % stops.len(),
        (None, false) => 0,
        (None, true) => stops.len() - 1,
    };
    stops[i]
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    Up,
    Down,
    First,
    Last,
}

pub(super) fn moved(current: Option<usize>, len: usize, step: Step) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let current = current.filter(|&i| i < len);
    Some(match step {
        Step::Up => current.map_or(last, |i| i.saturating_sub(1)),
        Step::Down => current.map_or(0, |i| i.saturating_add(1).min(last)),
        Step::First => 0,
        Step::Last => last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tab_cycles_in_visual_order_and_skips_unavailable_targets() {
        let find = stops(true, true);
        assert_eq!(find, [Stop::Commands, Stop::Query, Stop::Results]);
        assert_eq!(next_stop(&find, Some(Stop::Query), false), Stop::Results);
        assert_eq!(next_stop(&find, Some(Stop::Results), false), Stop::Commands);
        assert_eq!(next_stop(&find, Some(Stop::Commands), true), Stop::Results);
        let disk = stops(false, false);
        assert_eq!(disk, [Stop::Commands]);
        assert_eq!(next_stop(&disk, Some(Stop::Results), true), Stop::Commands);
        assert_eq!(stops(false, true), [Stop::Commands, Stop::Results]);
    }

    #[test]
    fn keyboard_moves_clamp_and_never_uses_an_old_index() {
        assert_eq!(moved(Some(7), 0, Step::Down), None);
        assert_eq!(moved(Some(7), 2, Step::Down), Some(0));
        assert_eq!(moved(None, 4, Step::Up), Some(3));
        assert_eq!(moved(Some(1), 4, Step::Down), Some(2));
        assert_eq!(moved(Some(3), 4, Step::Down), Some(3));
        assert_eq!(moved(Some(0), 4, Step::Up), Some(0));
        assert_eq!(moved(Some(2), 4, Step::First), Some(0));
        assert_eq!(moved(Some(2), 4, Step::Last), Some(3));
    }
}
