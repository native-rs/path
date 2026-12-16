"""Generate the combined disposable Windows QA-only list source from production candidate."""
from pathlib import Path
from instrument import add_probe
import sys
src,dst=map(Path,sys.argv[1:])
assert src.resolve()!=dst.resolve()
s=add_probe(src.read_text())
def rep(a,b):
    global s
    assert s.count(a)==1,(a[:120],s.count(a))
    s=s.replace(a,b,1)
rep('''        let stream = !soft && matches!(self.location(), Location::Path(_))
            && list_prefix::supported''','''        let qa_target = !soft && trace_stream_fixture(Some(&path));
        let qa_arm = qa_target && open_stream_qa_flag("PATH_OPEN_AB_PREFIX");
        let qa_pace = qa_target && open_stream_qa_flag("PATH_OPEN_AB_PACE");
        let stream = qa_arm && matches!(self.location(), Location::Path(_))
            && list_prefix::supported''')
rep('''                let mut all: Vec<Entry> = Vec::new();
                let r = match crate::archive_view::split(&path)''','''                let mut all: Vec<Entry> = Vec::new();
                let stream = stream && !rf_win::localized::is_network(&path);
                if qa_target {
                    log::info!("OPEN_STREAM_MODE requested={} active={} paced={}", qa_arm, stream, qa_pace);
                }
                let r = match crate::archive_view::split(&path)''')
rep('None if stream && !rf_win::localized::is_network(&path) => {','None if stream => {')
rep('''                                let _ = tx.unbounded_send(Msg::Prefix(packet));
                            }
                        });''','''                                let _ = tx.unbounded_send(Msg::Prefix(packet));
                            }
                            if qa_pace && !stopped() {
                                std::thread::sleep(Duration::from_millis(12));
                            }
                        });''')
rep('''                        let _ = tx2.unbounded_send(Msg::Batch(b));
                    })
                    .map_err(|e| e.to_string()),''','''                        let _ = tx2.unbounded_send(Msg::Batch(b));
                        if qa_pace && !cancel.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(12));
                        }
                    })
                    .map_err(|e| e.to_string()),''')
rep('''        if (done || stream) && self.try_install_view(view, stream) {
            // sorted on the listing thread
        } else if done || self.entries.len() <= list_prefix::ORDER_LIMIT || self.group != GroupBy::None {
            self.rebuild_visible();
        } else {
            // A filtered view can have fewer rows than entries already processed.''','''        let apply_kind;
        if (done || stream) && self.try_install_view(view, stream) {
            // sorted on the listing thread
            apply_kind = "worker";
        } else if done || self.entries.len() <= list_prefix::ORDER_LIMIT || self.group != GroupBy::None {
            self.rebuild_visible();
            apply_kind = "ui";
        } else {
            apply_kind = "append";
            // A filtered view can have fewer rows than entries already processed.''')
rep('''apply_us={} opening_us={}",
                generation, entries_before, self.entries.len(), self.visible.len(), done, self.error.is_some(),
                apply_us, self.load_started.elapsed().as_micros()
            );''','''apply_us={} opening_us={} mode={} prefix={}",
                generation, entries_before, self.entries.len(), self.visible.len(), done, self.error.is_some(),
                apply_us, self.load_started.elapsed().as_micros(), apply_kind, stream
            );
            if done && self.error.is_none() && open_stream_qa_flag("PATH_OPEN_AB_VERIFY") {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut h = DefaultHasher::new();
                for &i in &self.visible {
                    let e = &self.entries[i as usize];
                    (&e.name, e.size, e.modified_ms, e.created_ms, e.attrs, e.is_dir()).hash(&mut h);
                }
                log::info!("OPEN_STREAM_DIGEST generation={} digest_kind=std_default order={:016x}", generation, h.finish());
            }''')
rep('''        let Some(v) = view else { return false };
        if !v.matches(self.entries.len(), &self.filter, self.sort, self.group, self.sort_then)''','''        let Some(v) = view else { return false };
        // QA arm A keeps .72's tuple/filter-clone comparison intact. Only the
        // candidate validates its borrowed Filter snapshot via View::matches.
        let matches = if stream {
            v.matches(self.entries.len(), &self.filter, self.sort, self.group, self.sort_then)
        } else {
            v.len == self.entries.len() && v.spec == (self.filter.clone(), self.sort, self.group, self.sort_then)
        };
        if !matches''')
rep('''fn trace_stream_fixture(path: Option<&Path>)''','''fn open_stream_qa_flag(name: &str) -> bool {
    std::env::var_os(name).as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn trace_stream_fixture(path: Option<&Path>)''')
dst.write_text(s)
