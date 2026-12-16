"""Summarize one real Ctrl+L/Enter trial. Applicative costs are not compositor frame timing."""
import argparse
import json
import math
import re
from pathlib import Path

RE = re.compile(r'\b(OPEN_STREAM_APPLY|OPEN_STREAM_FIRST)\s+(.*)')
COUNTERS = ('old', 'count', 'vis', 'apply_us', 'opening_us')


def nearest(values, quantile):
    return sorted(values)[math.ceil(len(values)*quantile)-1] if values else None


def summarize(text, expected_entries, expected_visible=None):
    if not expected_entries or expected_entries < 1:
        raise ValueError('fixture must contain at least one entry')
    if expected_visible is None:
        expected_visible = expected_entries
    groups = {}
    for line in text.splitlines():
        m = RE.search(line)
        if not m:
            continue
        tag, pairs = m.groups()
        values = dict(re.findall(r'(\w+)=(\w+)', pairs))
        group = groups.setdefault(int(values['generation']), {'apply': [], 'first': []})
        if tag == 'OPEN_STREAM_FIRST':
            group['first'].append((int(values['vis']), int(values['opening_us'])))
        else:
            assert values['done'] in ('true', 'false') and values['error'] in ('true', 'false')
            group['apply'].append({k: int(values[k]) for k in COUNTERS} |
                                  {'done': values['done'] == 'true', 'error': values['error'] == 'true'})
    if len(groups) != 1:
        raise ValueError('one exact-root generation per log; use a fresh profile/process for each attempt')
    generation, group = next(iter(groups.items()))
    rows, first = group['apply'], group['first']
    if (len(first) != 1 or first[0][0] <= 0 or not rows or
            any(r['done'] for r in rows[:-1]) or not rows[-1]['done'] or
            any(r['error'] for r in rows)):
        raise ValueError('no unique successful completion and first rendered rows')
    final = rows[-1]
    if final['count'] != expected_entries or final['vis'] != expected_visible:
        raise ValueError('fixture counts differ; reject partial or wrong result')
    if (any(not 0 <= r['vis'] <= r['count'] or not 0 <= r['old'] <= r['count'] or
            not 0 <= r['apply_us'] <= r['opening_us'] for r in rows) or
            any(a['count'] != b['old'] or a['opening_us'] > b['opening_us'] for a, b in zip(rows, rows[1:]))):
        raise ValueError('inconsistent entries or timing')
    partial = [r for r in rows if not r['done']]
    costs = [r['apply_us'] for r in rows]
    return {
        'generation': generation,
        'entries': final['count'],
        'visible': final['vis'],
        'first_render_build_us': first[0][1],
        'first_render_visible_rows': first[0][0],
        'final_model_apply_us_from_nav': final['opening_us'],
        'first_build_after_final_apply': first[0][1] > final['opening_us'],
        'max_interim_visible': max((r['vis'] for r in partial), default=0),
        'apply_samples': len(costs),
        'partial_apply_samples': len(partial),
        'partial_apply_p95_us': nearest([r['apply_us'] for r in partial], .95),
        'all_apply_max_us': max(costs),
        'all_apply_total_us': sum(costs),
        'apply_spans_over_8ms': sum(t > 8000 for t in costs),
        'apply_spans_over_16ms': sum(t > 16000 for t in costs),
        'metric_scope': 'UI-thread model apply and first detail rows constructed; not GPU/desktop present, end-to-end input latency or FPS',
    }


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('log', type=Path)
    p.add_argument('--expect', type=int, required=True)
    p.add_argument('--expected-visible', type=int)
    a = p.parse_args()
    print(json.dumps(summarize(a.log.read_text(encoding='utf-8-sig'), a.expect, a.expected_visible), indent=2))
