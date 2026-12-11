use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> Tracker {
        Tracker::new(Box::new(|_, _, _| {}), Default::default())
    }

    #[test]
    fn interrupted_replacement_replay_completes_at_exact_paths() {
        let root = std::env::temp_dir().join(format!("path-replay-recovery-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for kind in [Transfer::Copy, Transfer::Move] {
            for undoing in [true, false] {
                let source = root.join("source");
                let destination = root.join("destination");
                std::fs::write(&source, b"incoming data").unwrap();
                std::fs::write(&destination, b"previous data").unwrap();
                let incoming = root.join("staged-copy");
                let publish = if kind == Transfer::Copy {
                    std::fs::copy(&source, &incoming).unwrap();
                    &incoming
                } else {
                    &source
                };
                let history = Replacement::commit(&source, publish, &destination, |_| Ok(())).unwrap();
                if !undoing {
                    assert!(history.replay(kind, true, &tracker()).unwrap());
                }
                let state = history.versions.lock().unwrap();
                let plan = ReplayPlan::new(&history, kind, undoing, &state, None);
                drop(state);
                let journal = root.join("undo.replay");
                let writer = plan.write(&journal).unwrap();
                let steps = plan.steps();
                rename_no_replace(&steps[0].from, &steps[0].to).unwrap();
                std::mem::forget(history);
                drop(writer);

                let result = recover_replay(&journal).unwrap();
                assert_eq!(result.kind, kind);
                assert_eq!(result.undone, undoing);
                assert_eq!(std::fs::read(&destination).unwrap(), if undoing { b"previous data" } else { b"incoming data" });
                assert_eq!(source.exists(), undoing || kind == Transfer::Copy);
                assert!(result.replacement.replay(kind, !undoing, &tracker()).unwrap());
                drop(result);
                assert!(!journal.exists());
                std::fs::remove_file(destination).unwrap();
                if source.exists() {
                    std::fs::remove_file(source).unwrap();
                }
            }
        }
        std::fs::remove_dir(&root).unwrap();
    }
}
