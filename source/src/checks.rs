use crate::{analysis::*, memory::Frame, ride::*};
fn ride(n: usize) -> Ride {
    Ride {
        model: 28,
        track: 13,
        points: (0..n)
            .map(|i| Point {
                tick: i as i32,
                speed: 30.,
                raw: [0.2, 0.3],
                ..Point::default()
            })
            .collect(),
        ..Ride::default()
    }
}
#[test]
fn merging() {
    let mut r = ride(80);
    for i in [1, 16, 32] {
        r.points[i].raw[0] = 0.97
    }
    r.points[16].raw[0] = 1.1;
    let m = analyze(&r);
    assert_eq!(m.hits.len(), 2);
    assert_eq!(m.hits[0].ticks, 16);
    assert_eq!(m.hits[0].peak, 1.1);
    assert_eq!(m.hits[1].kind, Kind::Bump);
    assert_eq!(r.points[16].display()[0], 1.)
}
#[test]
fn sustained() {
    let mut r = ride(100);
    for p in &mut r.points[10..70] {
        p.raw[1] = 1.04
    }
    let m = analyze(&r);
    assert_eq!(m.hits[0].kind, Kind::Sustained);
    assert_eq!(m.hits[0].ticks, 60);
    assert_eq!(m.peak[1], 1.04)
}
#[test]
fn landing() {
    let mut r = ride(120);
    for p in &mut r.points[10..45] {
        p.raw = [0.; 2];
        p.vy = -17.
    }
    r.points[50].raw = [1.08, 1.2];
    r.points[70].raw = [0.7, 0.8];
    let m = analyze(&r);
    assert_eq!(m.landings.len(), 1);
    assert_eq!(m.landings[0].impact, 17.);
    assert_eq!(m.landings[0].travel, [1.08, 1.2]);
    assert!(m.landings[0].bounce[0] > 0.4);
    assert!(m.hits.iter().all(|h| h.kind == Kind::Landing))
}
#[test]
fn splits_and_roundtrip() {
    let mut rec = Recorder::default();
    let mut r = Ride::default();
    let mut f = Frame {
        model: 28,
        track: 13,
        vel: [20., 0., 0.],
        settings: [50.; 13],
        rear_raw: 1.06,
        ..Frame::default()
    };
    for t in [1, 2, 4, 22, 23, 1, 2, 3] {
        f.tick = t;
        assert!(rec.push(&mut r, &f))
    }
    let m = analyze(&r);
    assert_eq!(m.runs, 4);
    assert_eq!(m.hits.len(), 3);
    f.vel = [0.; 3];
    f.tick = 4;
    rec.push(&mut r, &f);
    assert_eq!(r.points.len(), 8);
    f.model += 1;
    assert!(!rec.push(&mut r, &f));
    let path = std::env::temp_dir().join(format!(
        "mx-{}-{}.mxr",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    r.save(&path).unwrap();
    assert!(r.save(&path).is_err());
    let b = Ride::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(b.settings, r.settings);
    assert_eq!(b.points.len(), 8);
    assert!((b.points[0].raw[1] - 1.06).abs() < 1e-6);
    assert!(b.compatible(&r));
    r.model += 1;
    assert!(!b.compatible(&r));
    r.model -= 1;
    r.track += 1;
    assert!(!b.compatible(&r));
}
#[test]
fn packing_dive() {
    let mut r = ride(100);
    for i in 0..100 {
        r.points[i].speed = 40. - i as f64 * 0.2;
        r.points[i].raw[0] = 0.1 + 0.065 * (i / 20) as f64;
        if i % 20 == 0 {
            r.points[i].raw[0] = 0.8
        }
    }
    let m = analyze(&r);
    assert!(m.packing[0] > 0);
    assert!(m.dive.iter().any(|x| *x > 0.2));
    assert!(m.compression[0] > 0. && m.rebound[0] > 0.);
    assert_eq!(m.peak[0], 0.8)
}
#[test]
fn empty() {
    assert_eq!(analyze(&Ride::default()).seconds, 0.)
}
#[test]
fn actual_files() {
    let Some(dir) = std::env::var_os("MX_TEST_DATA") else {
        return;
    };
    let mut rides = vec![];
    for i in 1..=4 {
        let r =
            Ride::csv(&std::path::PathBuf::from(&dir).join(format!("MX-ride-{i}.csv"))).unwrap();
        let m = analyze(&r);
        assert_eq!(r.capped, i != 4);
        assert_eq!(r.track, if i == 4 { 27 } else { 13 });
        assert_eq!(r.model, 28);
        assert!(m.seconds > 20.);
        assert!(m.hits.iter().all(|h| h.peak >= 0.97 && h.ticks > 0));
        if i == 4 {
            assert!(m.peak[1] > 1.045);
            assert!(m.hits.iter().any(|h| h.end == 1
                && r.points[h.first].tick <= 16033
                && r.points[h.last].tick >= 15917
                && h.kind == Kind::Sustained))
        } else {
            assert!(m.peak[1] <= 1.)
        }
        rides.push(r)
    }
    assert!(rides[0].compatible(&rides[2]));
    assert!(!rides[0].compatible(&rides[3]));
}

fn replay(n: i32, adjust: impl Fn(i32, &mut Frame)) -> Ride {
    let mut r = Ride::default();
    let mut rec = Recorder::default();
    for tick in 0..n {
        let mut f = Frame {
            tick,
            vel: [20., 0., 0.],
            travel: [0.3; 2],
            rear_raw: 0.3,
            ..Default::default()
        };
        adjust(tick, &mut f);
        assert!(rec.push(&mut r, &f));
    }
    r
}
#[test]
fn crash_window_stationary_and_recovery() {
    let r = replay(260, |i, f| {
        if (36..200).contains(&i) {
            f.rear_raw = 1.2;
            f.travel[0] = 1.1
        }
        if (40..63).contains(&i) {
            f.vel[1] = -18.;
            f.rear_raw = 0.;
            f.travel[0] = 0.
        }
        if (100..128).contains(&i) {
            f.lean = -71.
        }
        if (103..160).contains(&i) {
            f.vel = [0.; 3]
        }
        if (160..200).contains(&i) {
            f.lean = 30.
        }
    });
    assert_eq!(r.falls, 1);
    assert_eq!((r.points[35].tick, r.points[36].tick), (35, 200));
    assert_ne!(r.points[35].epoch, r.points[36].epoch);
    let a = analyze(&r);
    assert_eq!(a.seconds, 96. / HZ);
    assert!(a.landings.is_empty() && a.hits.is_empty() && a.dive.is_empty());
    assert_eq!(a.packing, [0; 2]);
}
#[test]
fn thresholds_air_and_recovered_turns() {
    for (duration, lean, air, falls) in [
        (25, 80., false, 0),
        (26, 80., false, 1),
        (50, 70., false, 0),
        (70, -60., false, 0),
        (80, 97., true, 0),
    ] {
        let r = replay(240, |i, f| {
            if (100..=100 + duration).contains(&i) {
                f.lean = lean;
                if air {
                    f.travel = [0.; 2];
                    f.rear_raw = 0.;
                    f.vel[1] = -12.
                }
            }
        });
        assert_eq!(r.falls, falls);
        if falls == 0 {
            assert_eq!(r.points.len(), 240)
        }
        if air {
            assert_eq!(analyze(&r).landings.len(), 1)
        }
    }
}
#[test]
fn loaded_lean_vs_short_bump() {
    for (roll, expected) in [
        (40., Kind::Sustained),
        (-35., Kind::Sustained),
        (2., Kind::Bump),
    ] {
        let r = replay(90, |i, f| {
            f.lean = roll;
            f.rear_raw = if i == 40 { 1.01 } else { 0.80 }
        });
        assert_eq!(analyze(&r).hits[0].kind, expected);
    }
}
#[test]
fn fc450_lean_trace() {
    let Some(dir) = std::env::var_os("MX_TEST_DATA") else {
        return;
    };
    let mut rec = Recorder::default();
    let mut r = Ride::default();
    let csv =
        std::fs::read_to_string(std::path::PathBuf::from(dir).join("FC450-lean.csv")).unwrap();
    for line in csv.lines().skip(1) {
        let v: Vec<f64> = line
            .split(',')
            .map(|x| x.trim_matches('"').parse().unwrap())
            .collect();
        let f = Frame {
            tick: v[0] as i32,
            lean: v[1],
            vel: [v[4], v[5], 0.],
            throttle: v[6],
            travel: [v[7], v[8]],
            rear_raw: v[8],
            ..Default::default()
        };
        assert!(rec.push(&mut r, &f));
    }
    println!("FC450 ignored {} falls", r.falls);
    assert_eq!(r.falls, 7);
    for t in [94370, 115322] {
        assert!(r
            .points
            .iter()
            .any(|x| x.tick == t && x.lean.unwrap().abs() <= 60.))
    }
    // Between the prior fall and tick 116900 the minimum lean was 36.26°.
    // The 57° point there is still part of recovery, not a new clean turn.
    for t in [94819, 95450, 112730, 116900] {
        assert!(!r.points.iter().any(|x| x.tick == t))
    }
}
#[test]
fn old_rides_no_falls_same_advice() {
    use crate::tune::*;
    let Some(first) = std::env::var_os("MX_TEST_RIDE") else {
        return;
    };
    for file in std::fs::read_dir(std::path::Path::new(&first).parent().unwrap())
        .unwrap()
        .flatten()
    {
        let path = file.path();
        if path.extension().is_none_or(|e| e != "mxr")
            || !std::fs::read(&path).unwrap().starts_with(b"MXR2")
        {
            continue;
        }
        let mut r = Ride::load(&path).unwrap();
        assert_eq!(r.falls, 0);
        assert!(r.points.iter().all(|x| x.lean.is_none()));
        if r.settings.is_none() {
            continue;
        }
        let advice = |r: &Ride| {
            format!(
                "{:?}",
                evaluate(
                    r,
                    &analyze(r),
                    &[],
                    None,
                    Profile(Guide::Hybrid, Class::C450)
                )
            )
        };
        let old = advice(&r);
        for p in &mut r.points {
            p.lean = Some(0.)
        }
        assert_eq!(old, advice(&r), "{}", path.display());
    }
}
