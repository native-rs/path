"""Generate an opt-in QA overlay on the stock/candidate folder view (do not ship as-is)."""
import argparse
from pathlib import Path


def add_probe(src):
    # The marker follows the genuine soft-update guard; no watcher/search side effects.
    start = '        let entries_before = self.entries.len();\n'
    end = '''        cx.notify();
    }

    fn apply_reselect'''
    rows = '''            log::info!("live: first rows at {} ms since navigation, {} ms since process start", self.load_started.elapsed().as_millis(), rf_win::process_age_ms());'''
    helper_anchor = '/// `RUSTYFILES_TRACE_LIVE=1`: log listing and live-update timings (benchmarks).'
    assert all(src.count(marker) == 1 for marker in (start, end, rows, helper_anchor)), 'Source changed: recheck apply vs watch and first-row markers'
    src = src.replace(start, '''        let stream_probe = if trace_stream_fixture(self.location().path()) && !self.is_search() {
            Some(Instant::now())
        } else {
            None
        };
''' + start, 1)
    src = src.replace(end, '''        cx.notify();
        if let Some(started) = stream_probe {
            let apply_us = started.elapsed().as_micros();
            log::info!(
                "OPEN_STREAM_APPLY generation={} old={} count={} vis={} done={} error={} apply_us={} opening_us={}",
                generation, entries_before, self.entries.len(), self.visible.len(), done, self.error.is_some(),
                apply_us, self.load_started.elapsed().as_micros()
            );
        }
    }

    fn apply_reselect''', 1)
    src = src.replace(rows, rows + '''
            if trace_stream_fixture(self.location().path()) {
                log::info!(
                    "OPEN_STREAM_FIRST generation={} vis={} opening_us={}",
                    self.generation, self.visible.len(), self.load_started.elapsed().as_micros()
                );
            }''', 1)
    src = src.replace(helper_anchor, '''// QA overlay: only measure the exact synthetic directory supplied by the runner. No path,
 // filename, filter text or user data is emitted. Unset means no new trace records.
fn trace_stream_fixture(path: Option<&Path>) -> bool {
    static ROOT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| std::env::var_os("PATH_OPEN_QA_ROOT").map(PathBuf::from))
        .as_deref().is_some_and(|root| path == Some(root))
}

''' + helper_anchor, 1).replace('\n // filename', '\n// filename')
    return src


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('source', type=Path)
    p.add_argument('out', type=Path)
    a = p.parse_args()
    if a.source.resolve() == a.out.resolve():
        p.error('write a separate overlay path')
    a.out.write_text(add_probe(a.source.read_text()))
