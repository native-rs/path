use std::sync::{Arc, Mutex};

use rf_win::ftp::StagedCut;

pub(super) static FTP_CUT: Mutex<Option<PendingCut>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State { Ready, Moving, Consumed }

pub(super) struct PendingCut {
    pub sequence: u32,
    cut: Arc<StagedCut>,
    state: State,
}

impl PendingCut {
    pub fn new(sequence: u32, cut: Arc<StagedCut>) -> Self {
        Self { sequence, cut, state: State::Ready }
    }

    pub fn busy(&self) -> bool {
        self.state != State::Ready
    }
}

/// Holds the clipboard selection through the asynchronous clipboard check, conflict prompt and transfer.
pub(crate) struct FtpPaste {
    sequence: u32,
    pub cut: Arc<StagedCut>,
}

impl FtpPaste {
    pub(super) fn claim(sequence: u32) -> Option<Self> {
        let mut guard = FTP_CUT.lock().unwrap();
        let pending = guard.as_mut()?;
        if pending.sequence != sequence || pending.busy() { return None; }
        pending.state = State::Moving;
        Some(Self { sequence, cut: pending.cut.clone() })
    }

    /// Called off the UI thread after the transfer. Cancellation before moving any staged
    /// entries leaves the same cut available, including while a conflict dialog is open.
    pub(crate) fn completed(&self, success: bool) -> bool {
        if !success && self.cut.staging_intact() { return false; }
        let mut guard = FTP_CUT.lock().unwrap();
        if let Some(pending) = guard.as_mut()
            && self.sequence == pending.sequence && Arc::ptr_eq(&self.cut, &pending.cut)
        {
            pending.state = State::Consumed;
            let seq = self.sequence;
            rf_win::sta::run(move |owner| {
                if let Err(e) = rf_win::clipboard::clear_if_current(owner, seq) {
                    log::warn!("FTP clipboard: {e:#}");
                }
            });
        }
        true
    }
}

impl Drop for FtpPaste {
    fn drop(&mut self) {
        let mut guard = FTP_CUT.lock().unwrap();
        if let Some(pending) = guard.as_mut()
            && pending.state == State::Moving && pending.sequence == self.sequence
            && Arc::ptr_eq(&pending.cut, &self.cut)
        {
            pending.state = State::Ready;
        }
    }
}
