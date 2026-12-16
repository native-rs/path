"""Conservative one-host A/A and paired A/B comparison; lack of evidence is not a pass."""
from pathlib import Path
from statistics import median
import argparse
import json

def read(*args):
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('events',type=Path)
    opt=parser.parse_args(args or None)
    ev=[json.loads(line) for line in opt.events.read_text(encoding="utf-8-sig").splitlines() if line.strip()]
    return ev

def evaluate(events):
    rows=[e['data'] for e in events if e['kind']=='trial']
    cleans=[e['data'] for e in events if e['kind']=='cleanup']
    if (len(rows)!=25 or len(cleans)!=25 or any(c['remaining'] for c in cleans) or
        any(e['kind']=='error' for e in events) or not any(e['kind']=='summary' for e in events)):
        raise ValueError('not all 25 attempted lanes completed and proved their owned cleanup')
    for lane in ('ordered-proof','grouped-proof','interact-proof'):
        proof=[r for r in rows if r['series']==lane]
        if len(proof)!=2 or not proof[0]['burst_order_digest'] or proof[0]['burst_order_digest']!=proof[1]['burst_order_digest']:
            raise ValueError('incomplete or unequal correctness digest in '+lane)
        if lane=='interact-proof' and any(not all(r[c] for c in ('selected_before_final','watcher','f5','back')) for r in proof):
            raise ValueError('incomplete interaction checks')
    trials={(r['series'],r['pair'],r['arm']):r for r in rows}
    pairs_aa=[(trials[('aa',i,'A1')],trials[('aa',i,'A2')]) for i in range(3)]
    pairs_ab=[(trials[('ab',i,'A')],trials[('ab',i,'B')]) for i in range(6)]

    def one(name, get, floor, fraction=.05, min_ab=5):
        aa=[abs(get(a)-get(b)) for a,b in pairs_aa if get(a) is not None and get(b) is not None]
        ab=[(get(a),get(b)) for a,b in pairs_ab if get(a) is not None and get(b) is not None]
        if len(aa)<2 or len(ab)<min_ab:
            return dict(name=name,status='not_enough_matched_samples',aa_pairs=len(aa),ab_pairs=len(ab))
        a_med=median(a for a,b in ab)
        noise=max(max(aa),floor,fraction*a_med)
        deltas=[b-a for a,b in ab]
        signal=median(deltas)
        return dict(name=name,status='better' if signal < -noise else 'worse' if signal > noise else 'within_noise',
                    aa_pairs=len(aa),ab_pairs=len(ab),baseline_median=a_med,
                    paired_delta_median=signal,noninferiority_tolerance=noise,paired_deltas=deltas)

    def maybe_service(r):
        x=r.get('rapid_ui')
        if not x or x['samples']<2 or x['censored'] or x['invalid'] or x['error'] or x['p95_lower_bound']: return None
        return x['p95_window_service_ms']

    def memory(r,key):
        x=r.get('rapid_ui')
        return x[key] if x and x['memory_samples']>=2 and not x['error'] else None

    metrics=[
      one("ui_apply_max_ms", lambda r:r['apply']['all_apply_max_us']/1000, 1),
      one("ui_window_service_p95_ms", maybe_service, .5),
      one("first_detail_construction_ms", lambda r:r['apply']['first_render_build_us']/1000, 3),
      one("first_external_uia_ms", lambda r:r.get('first_uia_observed_ms'), 3),
      one("final_model_application_ms", lambda r:r['apply']['final_model_apply_us_from_nav']/1000, 8),
      one("whole_job_cpu_ms", lambda r:r.get('group_cpu_ms'), 15.625),
      one("sampled_peak_private_bytes", lambda r:memory(r,'max_private_bytes'), 3*2**20),
      one("process_peak_working_set_bytes", lambda r:memory(r,'process_peak_working_set_bytes'), 3*2**20),
    ]
    table={m['name']:m['status'] for m in metrics}
    needed=("first_detail_construction_ms","first_external_uia_ms","final_model_application_ms",
            "whole_job_cpu_ms","sampled_peak_private_bytes","process_peak_working_set_bytes")
    candidate_signal=any(table[k]=='better' for k in ('ui_apply_max_ms','ui_window_service_p95_ms','whole_job_cpu_ms'))
    timing_known=all(table[k] in ('better','within_noise') for k in needed)
    timing_regression=any(table[k]=='worse' for k in needed+('ui_apply_max_ms','ui_window_service_p95_ms'))
    decision='candidate_signal_on_this_host' if (candidate_signal and timing_known and not timing_regression) else (
        'regression_observed' if timing_regression else 'not_enough_evidence')
    return dict(correctness='pass',decision=decision,metrics=metrics,
                scope='One hosted Windows Server fixture; matched in-process A/B, not production release or Win11 acceptance.')

if __name__=='__main__':
    print(json.dumps(evaluate(read()),indent=2))
