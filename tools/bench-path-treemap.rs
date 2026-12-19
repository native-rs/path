#[path = "base.rs"]
mod baseline;
#[path = "candidate.rs"]
mod candidate;
use std::hint::black_box;
use std::time::Instant;
fn v(x: [f32; 4]) -> [u32; 4] {
    x.map(f32::to_bits)
}
fn verify(ws: &[u64], wh: [f32; 2]) {
    let a = baseline::squarify(ws, baseline::Rect::new(1.25, 2.5, wh[0], wh[1]));
    let b = candidate::squarify(ws, candidate::Rect::new(1.25, 2.5, wh[0], wh[1]));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b.iter()) {
        assert_eq!(v([x.x, x.y, x.w, x.h]), v([y.x, y.y, y.w, y.h]))
    }
}
fn time(ws: &[u64], repeat: usize, new: bool) -> f64 {
    let t = Instant::now();
    if new {
        for _ in 0..repeat {
            black_box(candidate::squarify(
                black_box(ws),
                candidate::Rect::new(1.25, 2.5, 1180., 720.),
            ));
        }
    } else {
        for _ in 0..repeat {
            black_box(baseline::squarify(
                black_box(ws),
                baseline::Rect::new(1.25, 2.5, 1180., 720.),
            ));
        }
    }
    t.elapsed().as_secs_f64() * 1000. / repeat as f64
}
fn main() {
    let mut count = 0;
    let mut prng = 321u64;
    for n in [0, 1, 2, 3, 7, 17, 100, 1000, 5000] {
        for case in 0..10 {
            let mut ws: Vec<u64> = (0..n)
                .map(|i| {
                    prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
                    match case % 5 {
                        0 => prng,
                        1 => prng % 7 + 1,
                        2 => u64::MAX - (i % 10) as u64,
                        3 => {
                            if i % 3 == 0 {
                                0
                            } else {
                                prng
                            }
                        }
                        _ => 4096,
                    }
                })
                .collect();
            if case < 5 {
                ws.sort_unstable_by(|a, b| b.cmp(a))
            }
            for wh in [
                [1180., 720.],
                [0., 0.],
                [8., 3000.],
                [2048., 17.],
                [1., 1.],
                [1900.3, 987.4],
            ] {
                verify(&ws, wh);
                count += 1;
            }
        }
    }
    println!("bit-exact layout checks: {}", count);
    for &(name, n, repeat, kind) in &[
        ("ordinary-24", 24, 10000, 0),
        ("mixed-300", 300, 500, 0),
        ("mixed-5000", 5000, 50, 0),
        ("equal-10000", 10000, 20, 1),
        ("mixed-100000", 100000, 2, 0),
        ("equal-100000", 100000, 2, 1),
    ] {
        let mut ws: Vec<u64> = (0..n)
            .map(|i| {
                if kind == 1 {
                    4096
                } else {
                    1 + (i as u64 * 5381 % 65521)
                }
            })
            .collect();
        ws.sort_unstable_by(|a, b| b.cmp(a));
        verify(&ws, [1180., 720.]);
        for c in [false, true] {
            time(&ws, 1, c);
        }
        let (mut aa, mut bb) = (Vec::new(), Vec::new());
        for i in 0..10 {
            if i % 2 == 0 {
                aa.push(time(&ws, repeat, false));
                bb.push(time(&ws, repeat, true));
            } else {
                bb.push(time(&ws, repeat, true));
                aa.push(time(&ws, repeat, false));
            }
        }
        let wins = aa.iter().zip(&bb).filter(|(a, b)| a > b).count();
        aa.sort_by(f64::total_cmp);
        bb.sort_by(f64::total_cmp);
        let (a, b) = ((aa[4] + aa[5]) / 2., (bb[4] + bb[5]) / 2.);
        println!(
            "{} old_ms={:.6} new_ms={:.6} ratio={:.2} wins={}/10",
            name,
            a,
            b,
            a / b,
            wins
        );
    }
}
