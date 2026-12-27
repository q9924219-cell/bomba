#![allow(dead_code)]
use mx_tuner::assist::{air::*, risk::*, AssistConfig};
use std::{fs, path::Path};
fn read(p: &Path) -> Vec<Motion> {
    let bytes = fs::read(p).unwrap();
    if p.extension().unwrap() == "csv" {
        return std::str::from_utf8(&bytes)
            .unwrap()
            .lines()
            .skip(1)
            .map(|line| {
                let v: Vec<_> = line.split(',').collect();
                let n = |i: usize| v[i].parse::<f64>().unwrap();
                assert_eq!(n(28), 0., "expected observer only");
                if n(29) < 0.045 && n(30) < 0.045 {
                    assert_eq!(n(35), 0.);
                    assert_eq!(n(33), 0.);
                }
                Motion {
                    tick: n(0) as i32,
                    travel: [n(29), n(30)],
                    vy: n(4),
                    roll: n(1),
                    pitch: n(2),
                }
            })
            .collect();
    }
    let extra = match &bytes[..4] {
        b"MXR2" => 0,
        b"MXR3" => 4,
        _ => panic!("Unknown ride"),
    };
    let has = bytes[20 + extra] as usize;
    bytes[56 + extra + has * 104..]
        .chunks_exact(36 + extra)
        .map(|b| {
            let n = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as f64;
            Motion {
                tick: i32::from_le_bytes(b[..4].try_into().unwrap()),
                travel: [n(8), n(12)],
                vy: n(20),
                roll: 0.,
                pitch: 0.,
            }
        })
        .collect()
}
fn low(x: Motion) -> bool {
    x.travel[0] < 0.045 && x.travel[1] < 0.045
}
fn evaluate(p: &Path) -> [usize; 6] {
    let d = read(p);
    let mut n = 0;
    let mut low_frames = 0;
    let mut evidence = 0;
    let mut commands = 0;
    let mut vetoes = 0;
    let mut eligible = 0;
    let mut broad = [0usize; 2];
    let mut reasons = [0usize; 4];
    let mut gate = Gate::default();
    let mut filters = [Filter::default(), Filter::default(), Filter::default()];
    let mut start = None;
    let mut last_touch = None;
    for (i, &x) in d.iter().enumerate() {
        let state = gate.update(x);
        if low(x) {
            low_frames += 1;
            let j = *start.get_or_insert(i);
            let span = x.tick - d[j].tick;
            if span >= 13 && ((x.vy - d[j].vy) * 128. / span as f64 + 32.17).abs() <= 12. {
                if last_touch.is_none_or(|t| d[j].tick > t + 6) {
                    n += 1
                }
                last_touch = Some(x.tick)
            }
            if (state.az + 32.17).abs() <= 12. {
                evidence += 1
            }
        } else {
            start = None
        }
        if i + 1 < d.len() && !(1..=2).contains(&(d[i + 1].tick - x.tick)) {
            start = None;
        }
        if i >= 25
            && d[i - 25..=i]
                .iter()
                .all(|q| q.travel[0].max(q.travel[1]) > 0.08 && q.pitch.abs() < 50.)
            && d[i - 25..=i].windows(2).all(|w| w[1].tick - w[0].tick == 1)
            && state.phase != "fallen"
            && state.phase != "takeoff"
        {
            broad[0] += 1;
            broad[1] += usize::from(state.gain == 0.);
        }
        if i >= 25
            && d[i - 25..=i].iter().all(|q| {
                q.travel[0].max(q.travel[1]) > 0.10
                    && q.vy.abs() <= 4.
                    && q.pitch.abs() < 15.
                    && q.roll.abs() < 68.
            })
            && d[i - 25..=i]
                .windows(2)
                .all(|w| (1..=2).contains(&(w[1].tick - w[0].tick)))
            && d[i - 25..i].windows(6).any(|w| w[5].tick - w[0].tick == 5)
        {
            eligible += 1;
            if state.gain == 0. {
                reasons[match state.phase {
                    "fallen" => 0,
                    "uncertain" if (state.az + 32.17).abs() <= 12. => 1,
                    "landing" => 2,
                    _ => 3,
                }] += 1;
                vetoes += 1
            }
        }
        // Drive the real gate with a deliberately severe risk at every tick, including legacy rides without lean.
        for (f, k) in filters.iter_mut().zip([0.8, 1., 1.25]) {
            let s = Sample {
                tick: x.tick,
                roll: 67.,
                rate: 100.,
                speed: 35.,
                grounded: true,
                accel: Some(0.),
            };
            let (_, action) = decide(f, s, AssistConfig::preset(k), state);
            if action != 0. {
                commands += 1
            }
            if low(x) || state.gain == 0. {
                assert_eq!(action, 0., "veto failed at {}", x.tick)
            }
        }
    }
    let stats = [n, low_frames, evidence, commands, eligible, vetoes];
    println!("{} {stats:?} broad loaded window [samples, off] {broad:?}, steady off [fall, ballistic, rearming, other] {reasons:?}", p.file_name().unwrap().to_string_lossy());
    stats
}
fn main() {
    let path = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    if path.extension().is_some_and(|e| e == "csv") {
        transitions(&path)
    }
    let files = if path.is_dir() {
        let mut v: Vec<_> = fs::read_dir(path)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "mxr"))
            .collect();
        v.sort();
        v
    } else {
        vec![path]
    };
    println!("File [jumps, low travel samples, ballistic samples, nonzero ground stress commands over three modes, steady loaded samples, steady off]");
    let mut totals = [0; 6];
    for f in files {
        let s = evaluate(&f);
        for i in 0..6 {
            totals[i] += s[i]
        }
    }
    println!("Total {totals:?}. Airborne commands 0. Writes 0 (offline simulation).");
    assert!(totals[0] > 0 && totals[3] > 0);
}

fn transitions(path: &Path) {
    use std::io::Write;
    let file = fs::read_to_string(path).unwrap();
    let mut csv = fs::File::create(path.with_extension("switches.csv")).unwrap();
    writeln!(
        csv,
        "tick,elapsed_s,phase,gain,loaded,roll,pitch,vy,fork,rear,az"
    )
    .unwrap();
    let mut gate = Gate::default();
    let mut filters = [Filter::default(), Filter::default(), Filter::default()];
    let mut last = None;
    let mut prev = None;
    let mut initial = None;
    let mut count = [0; 3];
    let mut full = [0; 3];
    let mut min = 180f64;
    let mut max = -180f64;
    let mut ground = 0;
    let mut falling = 0;
    for line in file.lines().skip(1) {
        let v: Vec<_> = line.split(',').collect();
        let n = |i: usize| v[i].parse::<f64>().unwrap();
        let x = Motion {
            tick: n(0) as i32,
            travel: [n(29), n(30)],
            vy: n(4),
            roll: n(1),
            pitch: n(2),
        };
        let p = gate.update(x);
        let t0 = *initial.get_or_insert(x.tick);
        let on = p.gain > 0.;
        if last != Some((on, p.phase)) {
            writeln!(
                csv,
                "{},{:.4},{},{:.4},{},{},{},{},{},{},{:.3}",
                x.tick,
                (x.tick - t0) as f64 / 128.,
                p.phase,
                p.gain,
                p.loaded,
                x.roll,
                x.pitch,
                x.vy,
                x.travel[0],
                x.travel[1],
                p.az
            )
            .unwrap();
            last = Some((on, p.phase))
        }
        if p.phase == "air" {
            min = min.min(x.roll);
            max = max.max(x.roll)
        }
        if p.phase == "ground" {
            ground += 1
        }
        if p.phase == "fallen" {
            falling += 1
        }
        let accel = if let Some((t, vx, vz)) = prev {
            let dt = (x.tick - t) as f64 / 128.;
            if on && dt <= 0.04 && n(3) >= 5. {
                let sin: f64 = (vz * n(22) - vx * n(23)) / (f64::hypot(vx, vz) * n(3)).max(0.0001);
                Some(n(3) * sin / dt)
            } else {
                None
            }
        } else {
            None
        };
        prev = on.then_some((x.tick, n(22), n(23)));
        for (i, k) in [0.8, 1., 1.25].into_iter().enumerate() {
            let s = Sample {
                tick: x.tick,
                roll: x.roll,
                rate: n(5),
                speed: n(3),
                grounded: on,
                accel,
            };
            let (_, request) = decide(&mut filters[i], s, AssistConfig::preset(k), p);
            if request != 0. {
                count[i] += 1;
                assert!(on && !low(x), "air request {}", x.tick);
                if p.phase == "takeoff" {
                    full[i] += 1
                }
            }
            if matches!(x.tick,213359..=213362|219500..=219508|220384..=220391) && t0 == 212027 {
                assert_eq!(request, 0.);
                assert_eq!(p.gain, 0.)
            }
        }
    }
    println!("Observed flight roll range {min} to {max}, fully on frames {ground}, fallen frames {falling}, projected corrections {:?}, of which fading {:?}. Actual writes 0.",count,full)
}
