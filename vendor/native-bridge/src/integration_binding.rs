//! Refresh a running app's own opt-in Windows binding. This is not a launch command.
//! The caller separately attests a supported installed build/receipt before discovery.
//! The receiver reads its own stored preference and releases only resources it owns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner {
    Clip,
    Srez,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Binding {
    /// This component does not own its replacement key; not proof that no third party owns it.
    NotOwned,
    Owned,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Applied(Binding),
    /// A matching current owner cannot apply the desired state or the preference has changed.
    Conflict,
    /// No receiver visible on this desktop. No process was started.
    Deferred,
    /// The matching process did not acknowledge the protocol.
    Unsupported,
    /// Identity, reply or timeliness could not be established. Never retry automatically.
    Unconfirmed,
}

// Private, draft protocol. Acknowledgements are not booleans. Unknown never means success.
#[cfg(any(windows, test))]
const FREE: isize = 0x4e421001;
#[cfg(any(windows, test))]
const HELD: isize = 0x4e421002;
#[cfg(any(windows, test))]
const CONFLICT: isize = 0x4e421003;

#[cfg(any(windows, test))]
fn reply(
    want: bool,
    persisted: Option<bool>,
    apply: impl FnOnce(bool) -> Option<Binding>,
) -> isize {
    if persisted != Some(want) {
        return CONFLICT;
    }
    match (want, apply(want)) {
        (_, Some(Binding::NotOwned)) => FREE,
        (true, Some(Binding::Owned)) => HELD,
        _ => CONFLICT,
    }
}
#[cfg(any(windows, test))]
fn decode(want: bool, value: usize) -> Outcome {
    match value as isize {
        FREE => Outcome::Applied(Binding::NotOwned),
        HELD if want => Outcome::Applied(Binding::Owned),
        CONFLICT => Outcome::Conflict,
        0 => Outcome::Unsupported,
        _ => Outcome::Unconfirmed,
    }
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{Message, synchronize};
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_verified_effect_is_accepted() {
        for want in [false, true] {
            for stored in [None, Some(!want)] {
                assert_eq!(
                    decode(
                        want,
                        reply(want, stored, |_| panic!("stale request applied")) as usize
                    ),
                    Outcome::Conflict
                );
            }
            assert_eq!(
                decode(want, reply(want, Some(want), |_| None) as usize),
                Outcome::Conflict
            );
            assert_eq!(
                decode(
                    want,
                    reply(want, Some(want), |_| Some(Binding::NotOwned)) as usize
                ),
                Outcome::Applied(Binding::NotOwned)
            );
            assert_eq!(decode(want, 0), Outcome::Unsupported);
            assert_eq!(decode(want, 1), Outcome::Unconfirmed);
        }
        assert_eq!(decode(false, HELD as usize), Outcome::Unconfirmed);
        assert_eq!(
            decode(
                false,
                reply(false, Some(false), |_| Some(Binding::Owned)) as usize
            ),
            Outcome::Conflict
        );
        assert_eq!(
            decode(true, HELD as usize),
            Outcome::Applied(Binding::Owned)
        );
    }
}
