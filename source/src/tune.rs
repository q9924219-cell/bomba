use crate::{
    analysis::{Kind, Report},
    ride::Ride,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub const NAMES: [&str; 13] = [
    "Fork compression",
    "Fork slow compression",
    "Fork rebound",
    "Fork slow rebound",
    "Fork spring rate",
    "Fork preload",
    "Fork oil level",
    "Shock compression",
    "Shock slow compression",
    "Shock rebound",
    "Shock slow rebound",
    "Shock spring rate",
    "Shock preload",
];
pub fn key(i: usize) -> String {
    NAMES[i].to_lowercase().replace(' ', "_") + "_adjustment"
}
#[derive(Debug, Clone)]
pub struct Change {
    pub index: usize,
    pub old: f64,
    pub new: f64,
    pub reason: String,
    pub confidence: &'static str,
}
#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub notices: Vec<String>,
    pub verdict: String,
}
#[path = "tuning_config.rs"]
mod cfg;
#[path = "conditions.rs"]
pub mod conditions;
#[path = "full.rs"]
pub mod full;
use crate::analysis::{analyze, Hit};
use cfg::*;
pub use cfg::{Class, Guide, Profile};
#[cfg(test)]
const TEST: Profile = Profile(Guide::MX, Class::C250);
#[cfg(test)]
const BASE: [f64; 13] = [
    90., 63., 80., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
];

type Settings = [f64; 13];
fn significant(h: &Hit) -> bool {
    h.above > 1 || h.peak >= GLANCING_LIMIT
}
fn weight(h: &Hit) -> f64 {
    1. + (h.peak - HIT_THRESHOLD).max(0.) * PEAK_WEIGHT + h.ticks as f64 / DURATION_SCALE
}
fn rate(n: f64, r: &Report) -> f64 {
    n * 60. / r.seconds.max(1.)
}
fn score(r: &Report) -> f64 {
    let mut sum = 0.;
    for end in 0..2 {
        let mut costs: Vec<_> = r
            .hits
            .iter()
            .filter(|h| {
                significant(h)
                    && h.end == end
                    && (h.kind != Kind::Landing || r.landings.len() >= MIN_LANDINGS)
            })
            .map(weight)
            .collect();
        costs.sort_by(f64::total_cmp);
        costs.pop();
        sum += costs.iter().sum::<f64>() + r.packing[end] as f64;
    }
    rate(sum, r)
}
#[derive(Clone, Copy)]
enum ResultKind {
    First,
    Variation,
    Better,
    Worse(Settings),
    Unclear,
}
#[derive(Clone, Copy)]
struct Trial {
    settings: Settings,
    score: f64,
    result: ResultKind,
    delta: f64,
}
#[derive(Default)]
struct History {
    recent: std::collections::VecDeque<Trial>,
    failed: Vec<(Settings, usize, f64)>,
    elsewhere: [bool; 2],
}
impl History {
    fn assess(&self, s: Settings, value: f64) -> Trial {
        let mut t = Trial {
            settings: s,
            score: value,
            result: ResultKind::First,
            delta: 0.,
        };
        let Some(last) = self.recent.back() else {
            return t;
        };
        let reverted = matches!(last.result,ResultKind::Worse(before) if before==s);
        if last.settings == s || reverted {
            let mut matching = self.recent.iter().rev().filter(|x| x.settings == s);
            let baseline = if reverted {
                let (total, n) = matching.fold((0., 0usize), |(sum, n), x| (sum + x.score, n + 1));
                total / n.max(1) as f64
            } else {
                matching.next().unwrap().score
            };
            t.delta = value - baseline;
            t.result = ResultKind::Variation;
        } else {
            t.delta = value - last.score;
            let limit = MIN_DELTA.max(last.score * REL_DELTA);
            t.result = if t.delta >= limit {
                ResultKind::Worse(last.settings)
            } else if t.delta <= -limit {
                ResultKind::Better
            } else {
                ResultKind::Unclear
            };
        }
        t
    }
    fn observe(&mut self, current: &Ride, old: &Ride, m: &Report) {
        if current.model < 0
            || current.model != old.model
            || current.bike != old.bike
            || old.track < 0
            || current.track < 0
        {
            return;
        }
        if old.track != current.track {
            for h in &m.hits {
                self.elsewhere[h.end] = true
            }
            return;
        }
        let Some(s) = old.settings else { return };
        if m.seconds < MIN_SECONDS {
            return;
        }
        let trial = self.assess(s, score(m));
        if let ResultKind::Worse(before) = trial.result {
            for i in 0..13 {
                let change = (before, i, s[i]);
                if before[i] != s[i] && !self.failed.contains(&change) {
                    self.failed.push(change)
                }
            }
        }
        if self.recent.len() == HISTORY_SIZE {
            self.recent.pop_front();
        }
        self.recent.push_back(trial);
    }
}

#[cfg(test)]
mod pairing_checks {
    use super::*;
    use crate::tune::full::{Choice, Details, Style, Track};
    fn expected(n: usize, a: u8, b: u8, small: bool) -> bool {
        let list: &[u8] = match (n, a) {
            (0, 85) => &[75, 80, 85],
            (0, 90 | 92) => &[75, 80, 81, 82, 83, 84, 85],
            (1, 70) => &[32, 35, 40],
            (1, 75) => &[30, 32, 35, 40, 45],
            (1, 80) => &[32, 35, 40, 45],
            (1, 85) => &[35, 40, 45],
            (2, 85) => &[80, 82, 83, 85, 86, 90],
            (2, 90) => &[80, 81, 82, 83, 84, 85, 90],
            (2, 92) => &[81],
            (3, 55) => &[50, 55],
            (3, 60) => &[50, 55, 60, 65, 70],
            (3, 65) => &[50, 55, 60, 65, 70, 75],
            (3, 70) => &[49, 55, 60, 65, 70, 75, 80],
            (4, 60) if small => &[35],
            (4, 65) => &[35, 40, 45],
            (4, 70) => &[35, 40],
            (4, 75) => &[35],
            (5, 45) if small => &[40],
            (5, 50) if small => &[45],
            (5, 55) if small => &[55],
            (5, 60 | 65) => &[60, 65, 70],
            (5, 63) => &[70],
            (5, 70) => &[60, 65, 70, 75, 80],
            (5, 75) => &[65, 70],
            _ => &[],
        };
        list.contains(&b)
    }
    #[test]
    fn hybrid_all_pairs_every_integer_start_including_off_list() {
        for class in [Class::C250, Class::C450] {
            let h = Profile(Guide::Hybrid, class);
            let sx = Profile(Guide::SX, class);
            let mx = Profile(Guide::MX, class);
            let inside = |i: usize, value: f64| mx.table()[i].iter().any(|&v| v as f64 == value);
            let listed = |i: usize, value: f64| h.table()[i].iter().any(|&v| v as f64 == value);
            let steps = |i: usize, old: f64, new: f64| {
                h.table()[i]
                    .iter()
                    .filter(|&&v| {
                        let v = v as f64;
                        if old < new {
                            v > old && v <= new
                        } else {
                            v < old && v >= new
                        }
                    })
                    .count()
            };
            for i in 0..13 {
                let mut list = [sx.table()[i], mx.table()[i]].concat();
                list.sort_unstable();
                list.dedup();
                assert_eq!(h.table()[i], list);
            }
            for (n, (a, b)) in PAIRS.into_iter().enumerate() {
                for x in 0..=100 {
                    for y in 0..=100 {
                        let mut s = BASE;
                        s[a] = x as f64;
                        s[b] = y as f64;
                        for (i, j) in [(a, b), (b, a)] {
                            for up in [false, true] {
                                for double in [false, true] {
                                    let Some(moves) = h.step(s, i, up, double) else {
                                        continue;
                                    };
                                    let mut new = s;
                                    for &(k, v) in &moves {
                                        assert!(k == i || k == j);
                                        assert!(listed(k, v));
                                        assert!(listed(k, s[k]) || (s[k] - v).abs() <= 5.);
                                        new[k] = v
                                    }
                                    let primary = steps(i, s[i], new[i]);
                                    assert!(primary == 1 || (double && primary == 2));
                                    assert_eq!(up, new[i] > s[i]);
                                    assert!(steps(j, s[j], new[j]) <= 1);
                                    let is_mx = |v: &Settings| inside(a, v[a]) && inside(b, v[b]);
                                    if is_mx(&new) {
                                        assert!(expected(
                                            n,
                                            new[a] as u8,
                                            new[b] as u8,
                                            class == Class::C250
                                        ))
                                    }
                                    if !is_mx(&s) || !is_mx(&new) {
                                        assert_eq!(moves.len(), 1);
                                        assert_eq!(primary, 1);
                                        assert_eq!(s[j], new[j])
                                    }
                                    assert!(h.legal(&s, &new));
                                }
                            }
                        }
                    }
                }
            }
            for x in 0..=100 {
                for up in [false, true] {
                    for double in [false, true] {
                        let mut s = BASE;
                        s[6] = x as f64;
                        if let Some(m) = h.step(s, 6, up, double) {
                            let v = m[0].1;
                            assert!(listed(6, v));
                            assert!(listed(6, s[6]) || (s[6] - v).abs() <= 5.);
                            if !inside(6, s[6]) || !inside(6, v) {
                                assert_eq!(steps(6, s[6], v), 1)
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn hybrid_save_rejects_double_move_and_partner_outside_mx() {
        for class in [Class::C250, Class::C450] {
            let profile = Profile(Guide::Hybrid, class);
            let mut s = BASE;
            s[11] = 45.;
            s[12] = 80.;
            assert_eq!(profile.step(s, 11, true, true), Some(vec![(11, 50.)]));
            for values in [
                vec![(11, 55.)],
                vec![(11, 50.), (12, 75.)],
                vec![(11, 65.), (12, 45.)],
            ] {
                let plan = Plan {
                    changes: values
                        .into_iter()
                        .map(|(index, new)| Change {
                            index,
                            new,
                            old: s[index],
                            reason: String::new(),
                            confidence: "",
                        })
                        .collect(),
                    ..Default::default()
                };
                let err = save_setup(
                    Path::new(""),
                    PathBuf::new(),
                    "",
                    s,
                    &plan,
                    profile,
                    Choice(Track::Hybrid, Style::Charge),
                    &Details {
                        full: true,
                        ..Default::default()
                    },
                )
                .unwrap_err();
                assert!(err == "Incompatible suspension pair" || err == "Change outside guide")
            }
        }
    }
    #[test]
    fn all_guides_enforce_five_point_limit() {
        for class in [Class::C250, Class::C450] {
            for guide in [Guide::MX, Guide::SX, Guide::Hybrid] {
                let profile = Profile(guide, class);
                for i in 0..13 {
                    for start in 0..=100 {
                        if profile.table()[i].contains(&start) {
                            continue;
                        }
                        let mut s = BASE;
                        s[i] = start as f64;
                        for up in [false, true] {
                            for double in [false, true] {
                                if let Some(moves) = profile.step(s, i, up, double) {
                                    for (j, v) in moves {
                                        if !profile.table()[j].contains(&(s[j] as u8)) {
                                            assert!((s[j] - v).abs() <= 5.)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_pairs_all_starts_both_directions_and_step_sizes() {
        for class in [Class::C250, Class::C450] {
            let p = Profile(Guide::MX, class);
            let small = class == Class::C250;
            assert_eq!(p.table()[6], &[80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90]);
            for (n, (a, b)) in PAIRS.into_iter().enumerate() {
                for x in 0..=100u8 {
                    for y in 0..=100u8 {
                        let mut s = BASE;
                        s[a] = x as f64;
                        s[b] = y as f64;
                        assert_eq!(p.pair_ok(n, &s), expected(n, x, y, small));
                        for (i, j) in [(a, b), (b, a)] {
                            for up in [false, true] {
                                for double in [false, true] {
                                    let Some(moves) = p.step(s, i, up, double) else {
                                        continue;
                                    };
                                    let mut v = s;
                                    for (index, z) in moves {
                                        v[index] = z
                                    }
                                    assert!(expected(n, v[a] as u8, v[b] as u8, small));
                                    assert_ne!((v[11], v[12]), (75., 40.));
                                    let one = p.next(i, s[i], up).unwrap();
                                    assert!(
                                        v[i] == one || double && Some(v[i]) == p.next(i, one, up)
                                    );
                                    if v[j] != s[j] {
                                        assert_eq!(Some(v[j]), p.next(j, s[j], v[j] > s[j]));
                                        if matches!(j, 4 | 11) {
                                            assert!(v[j] > s[j])
                                        }
                                        let mut unchanged = v;
                                        unchanged[j] = s[j];
                                        assert!(!p.pair_ok(n, &unchanged));
                                    }
                                    assert!(p.legal(&s, &v));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn spring_and_compression_restrictions() {
        for class in [Class::C250, Class::C450] {
            let p = Profile(Guide::MX, class);
            assert!(p.step(BASE, 7, true, false).is_none());
            assert!(p.step(BASE, 12, true, false).is_none());
            let mut pair = BASE;
            pair[9] = 82.;
            assert_eq!(p.step(pair, 7, true, false), Some(vec![(7, 92.), (9, 81.)]));
            pair[9] = 81.;
            assert_eq!(p.step(pair, 7, true, false), Some(vec![(7, 92.)]));
            let mut bad = BASE;
            bad[12] = 40.;
            assert!(!p.legal(&BASE, &bad));
            for track in [Track::MX, Track::Sand] {
                let c = Choice(track, Style::Practice);
                let plan = Plan {
                    changes: vec![Change {
                        index: 12,
                        old: 35.,
                        new: 40.,
                        reason: String::new(),
                        confidence: "",
                    }],
                    ..Default::default()
                };
                let err = save_setup(
                    Path::new(""),
                    PathBuf::new(),
                    "",
                    BASE,
                    &plan,
                    p,
                    c,
                    &Details::default(),
                )
                .unwrap_err();
                assert_eq!(err, "Incompatible suspension pair")
            }
            let sx = Profile(Guide::SX, class);
            assert_eq!(sx.step(BASE, 12, true, false), Some(vec![(12, 40.)]));
        }
    }
    #[test]
    fn invalid_pairs_are_not_normalized_without_evidence() {
        let mut s = BASE;
        s[4] = 71.;
        s[5] = 31.;
        assert_eq!(TEST.step(s, 4, true, false), Some(vec![(4, 75.), (5, 30.)]));
        let mut after = s;
        after[6] = 81.;
        assert!(TEST.legal(&s, &after));
        after[5] = 35.;
        assert!(!TEST.legal(&s, &after))
    }
}
#[cfg(test)]
mod guide_tests {
    use super::*;
    use crate::analysis::Hit;
    const ALL: [Profile; 4] = [
        Profile(Guide::SX, Class::C250),
        Profile(Guide::SX, Class::C450),
        Profile(Guide::MX, Class::C250),
        Profile(Guide::MX, Class::C450),
    ];
    fn support(profile: Profile, end: usize, s: Settings) -> Plan {
        let ride = Ride {
            settings: Some(s),
            ..Ride::default()
        };
        let mut r = Report {
            seconds: 60.,
            ..Report::default()
        };
        for kind in [Kind::Bump, Kind::Sustained] {
            for _ in 0..4 {
                r.hits.push(Hit {
                    kind,
                    end,
                    peak: 1.02,
                    first: 0,
                    last: 4,
                    ticks: 5,
                    above: 5,
                })
            }
        }
        advise(&ride, &r, &History::default(), profile)
    }
    #[test]
    fn every_limit_and_adjacent_pair() {
        for p in ALL {
            for (i, row) in p.table().iter().enumerate() {
                let first = row[0] as f64;
                let last = *row.last().unwrap() as f64;
                assert_eq!(p.next(i, first, false), None);
                assert_eq!(p.next(i, last, true), None);
                assert_eq!(p.next(i, first - 1., true), Some(first));
                assert_eq!(p.next(i, last + 1., false), Some(last));
                for pair in row.windows(2) {
                    let (a, b) = (pair[0] as f64, pair[1] as f64);
                    assert!(a < b);
                    for (old, up, expected) in [
                        (a, true, b),
                        (b, false, a),
                        ((a + b) / 2., true, b),
                        ((a + b) / 2., false, a),
                    ] {
                        assert_eq!(p.next(i, old, up), Some(expected));
                    }
                }
            }
        }
    }
    #[test]
    fn every_sx_support_fallback() {
        for p in ALL.into_iter().filter(|x| x.0 == Guide::SX) {
            for (end, order) in [&[4, 1, 0, 5, 6][..], &[11, 8, 7, 12][..]]
                .into_iter()
                .enumerate()
            {
                let mut s = p.table().map(|row| row[0] as f64);
                for &i in order {
                    let plan = support(p, end, s);
                    assert_eq!(plan.changes.len(), 1);
                    let c = &plan.changes[0];
                    assert_eq!((c.index, c.new), (i, p.table()[i][1] as f64));
                    assert!(checked_settings(s, &plan, p).is_ok());
                    s[i] = *p.table()[i].last().unwrap() as f64;
                }
                assert!(support(p, end, s).changes.is_empty())
            }
        }
    }
    #[test]
    fn five_point_limit_for_both_sides_and_second_steps() {
        for class in [Class::C250, Class::C450] {
            let mx = Profile(Guide::MX, class);
            let sx = Profile(Guide::SX, class);
            assert_eq!(mx.mismatch(&BASE), None);
            assert_eq!(sx.mismatch(&BASE), None);
            assert_eq!(mx.mismatch(&[1.; 13]), Some(Guide::Hybrid));
            let mut s = BASE;
            s[11] = 45.;
            s[12] = 80.;
            assert!(mx.step(s, 11, true, true).is_none());
            let mut bad = s;
            bad[11] = 65.;
            bad[12] = 45.;
            assert!(!mx.legal(&s, &bad));
            s[11] = 65.;
            s[12] = 80.;
            assert!(mx.step(s, 11, true, false).is_none());
            s[12] = 45.;
            assert_eq!(
                mx.step(s, 11, true, false),
                Some(vec![(11, 70.), (12, 40.)])
            );
            s[6] = 75.;
            assert_eq!(mx.step(s, 6, true, true), Some(vec![(6, 80.)]));
            s[6] = 74.;
            assert!(mx.step(s, 6, true, true).is_none());
            assert_eq!(sx.next(4, 90., true), Some(100.));
            assert_eq!(sx.next(4, 94., true), None);
            assert_eq!(sx.next(4, 95., true), Some(100.));
            let mut old = BASE;
            old[6] = 74.;
            let bad_plan = Plan {
                changes: vec![Change {
                    index: 6,
                    old: 74.,
                    new: 80.,
                    reason: String::new(),
                    confidence: "",
                }],
                ..Default::default()
            };
            let err = save_setup(
                Path::new(""),
                PathBuf::new(),
                "",
                old,
                &bad_plan,
                mx,
                full::Choice::default(),
                &full::Details::default(),
            )
            .unwrap_err();
            assert_eq!(err, "Change outside guide");
        }
    }
    #[test]
    fn mx_shock_limit_only_slow_compression() {
        for class in [Class::C250, Class::C450] {
            let p = Profile(Guide::MX, class);
            let plan = support(p, 1, BASE);
            assert_eq!(plan.changes.len(), 1);
            let c = &plan.changes[0];
            assert_eq!(
                (NAMES[c.index], c.old, c.new),
                ("Shock slow compression", 60., 65.)
            );
        }
    }
    #[test]
    fn save_guard_and_untouched_values() {
        for p in ALL {
            for i in 0..13 {
                let mut s = [17.; 13];
                let row = p.table()[i];
                s[i] = row[0] as f64;
                let mut plan = Plan {
                    changes: vec![Change {
                        index: i,
                        old: s[i],
                        new: row[1] as f64,
                        reason: String::new(),
                        confidence: "Low",
                    }],
                    ..Default::default()
                };
                let result = checked_settings(s, &plan, p).unwrap();
                for j in 0..13 {
                    if j != i {
                        assert_eq!(s[j], result[j])
                    }
                }
                for v in [s[i], s[i] + 0.5, 101.] {
                    plan.changes[0].new = v;
                    assert!(checked_settings(s, &plan, p).is_err())
                }
                if row.len() > 2 {
                    plan.changes[0].new = row[2] as f64;
                    assert!(checked_settings(s, &plan, p).is_err())
                }
            }
        }
    }
    #[test]
    fn rollback_never_writes_unlisted_or_skips() {
        let now = Ride {
            settings: Some(BASE),
            track: 13,
            model: 28,
            ..Default::default()
        };
        let mut old = now.clone();
        old.settings.as_mut().unwrap()[0] = 89.;
        old.settings.as_mut().unwrap()[4] = 95.;
        let prior = Report {
            seconds: 60.,
            ..Report::default()
        };
        let r = Report {
            packing: [5, 0],
            seconds: 60.,
            ..Report::default()
        };
        let p = plan(&now, &r, Some((&old, &prior)));
        let changed = checked_settings(BASE, &p, TEST).unwrap();
        assert_eq!(changed[0], 90.);
        assert_eq!(changed[4], 75.);
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    use crate::{analysis::Landing, ride::Point};
    fn base() -> Ride {
        Ride {
            model: 28,
            track: 13,
            settings: Some(BASE),
            ..Default::default()
        }
    }
    fn report() -> Report {
        Report {
            seconds: 60.,
            peak: [0.8; 2],
            ..Default::default()
        }
    }
    fn hits(m: &mut Report, kind: Kind, n: usize) {
        for _ in 0..n {
            m.hits.push(Hit {
                end: 0,
                kind,
                peak: 1.01,
                first: 0,
                last: 2,
                ticks: 3,
                above: 3,
            })
        }
    }
    #[test]
    fn same_setup_gets_normal_advice() {
        let a = base();
        let mut m = report();
        m.packing[0] = 4;
        let p = plan(&a, &m, Some((&a, &report())));
        assert_eq!(p.verdict, "Same setup, riding varied");
        assert!(p
            .notices
            .iter()
            .any(|s| s.contains("Normal variation +4.00")));
        assert_eq!(p.changes[0].index, 2);
    }
    #[test]
    fn failed_test_revert_and_next_option() {
        let a = base();
        let mut b = base();
        b.settings.as_mut().unwrap()[4] = 75.;
        let mut history = History::default();
        let mut m = report();
        history.observe(&a, &a, &m);
        m.packing[0] = 2;
        history.observe(&a, &a, &m);
        m.packing[0] = 9;
        history.observe(&a, &b, &m);
        let t = history.assess(a.settings.unwrap(), 3.);
        assert_eq!(t.delta, 2.);
        let mut now = report();
        hits(&mut now, Kind::Sustained, 4);
        let p = advise(&a, &now, &history, TEST);
        assert_eq!(p.verdict, "Same setup, riding varied");
        assert_eq!(p.changes[0].index, 1);
        for _ in 0..20 {
            history.observe(&a, &a, &now)
        }
        assert_eq!(history.recent.len(), HISTORY_SIZE);
        assert_eq!(advise(&a, &now, &history, TEST).changes[0].index, 1);
        let mut other = base();
        other.track = 27;
        let mut separate = History::default();
        separate.observe(&other, &a, &report());
        separate.observe(&other, &b, &m);
        assert_eq!(advise(&other, &now, &separate, TEST).changes[0].index, 4);
    }
    #[test]
    fn rate_and_minimum_for_all_four() {
        for category in 0..4 {
            for (n, seconds, expected) in [
                (2, 60., false),
                (3, 90., true),
                (3, 91., false),
                (6, 180., true),
            ] {
                let mut m = report();
                m.seconds = seconds;
                match category {
                    0 => hits(&mut m, Kind::Bump, n),
                    1 => hits(&mut m, Kind::Sustained, n),
                    2 => m.packing[0] = n,
                    _ => m.dive = vec![0.35; n],
                }
                assert_eq!(!plan(&base(), &m, None).changes.is_empty(), expected)
            }
        }
    }
    #[test]
    fn glancing_hits() {
        let mut m = report();
        hits(&mut m, Kind::Bump, 8);
        for h in &mut m.hits {
            h.above = 1;
            h.ticks = 1;
            h.peak = 0.999
        }
        assert_eq!(score(&m), 0.);
        assert!(plan(&base(), &m, None).changes.is_empty());
        for h in &mut m.hits {
            h.peak = 1.
        }
        assert_eq!(plan(&base(), &m, None).changes.len(), 1)
    }
    #[test]
    fn softening_and_warning() {
        let a = base();
        let mut m = report();
        m.peak = [0.749, 0.75];
        for i in 0..8 {
            m.landings.push(Landing {
                index: i,
                air: 1.,
                impact: if i < 3 { 25. } else { 24. },
                travel: m.peak,
                bounce: [0.; 2],
            })
        }
        let mut elsewhere = base();
        elsewhere.track = 27;
        let mut old = report();
        hits(&mut old, Kind::Bump, 1);
        let p = plan(&a, &m, Some((&elsewhere, &old)));
        let c = &p.changes[0];
        assert_eq!(p.changes.len(), 1);
        assert_eq!((c.index, c.new, c.confidence), (1, 60., "Low"));
        assert!(p.notices[0].contains("Warning"));
        elsewhere.model += 1;
        assert!(plan(&a, &m, Some((&elsewhere, &old))).notices.is_empty());
        m.landings[0].impact = 24.99;
        assert!(plan(&a, &m, None).changes.is_empty());
        m.landings[0].impact = 25.;
        let l = m.landings.pop().unwrap();
        assert!(plan(&a, &m, None).changes.is_empty());
        m.landings.push(l);
        hits(&mut m, Kind::Bump, 1);
        assert!(plan(&a, &m, None).changes.is_empty());
        m.peak[1] = 0.7;
        // LSC 55 requires a partner more than one step away.
        assert_eq!(plan(&a, &m, None).changes[0].index, 11)
    }
    #[test]
    fn latest_long_ride_from_disk() {
        let dir = std::env::temp_dir().join(format!(
            "mx-history-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let mut files = vec![];
        for (id, n, v) in [
            (1, 7680, 45.),
            (2, 7680, 50.),
            (3, 7679, 65.),
            (5, 7680, 75.),
        ] {
            let mut a = base();
            a.settings = Some(if id == 2 { BASE } else { [v; 13] });
            a.points = (0..n)
                .map(|tick| Point {
                    tick,
                    epoch: 1,
                    raw: [0.4; 2],
                    speed: 40.,
                    ..Default::default()
                })
                .collect();
            let path = dir.join(format!("Ride-{id}.mxr"));
            a.save(&path).unwrap();
            files.push(path)
        }
        files.reverse();
        let mut m = report();
        m.packing[0] = 6;
        let p = evaluate(&base(), &m, &files, Some(&dir.join("Ride-4.mxr")), TEST);
        for file in files {
            fs::remove_file(file).unwrap()
        }
        fs::remove_dir(dir).unwrap();
        assert_eq!(p.verdict, "Same setup, riding varied");
    }
    #[test]
    fn full_revert() {
        let mut old = base();
        old.settings = Some([
            85., 45., 75., 40., 70., 32., 80., 85., 55., 80., 50., 65., 35.,
        ]);
        let mut current = base();
        current.settings = Some([
            90., 50., 80., 45., 75., 35., 81., 90., 60., 81., 55., 70., 40.,
        ]);
        let mut m = report();
        m.packing[0] = 3;
        let p = plan(&current, &m, Some((&old, &report())));
        assert_eq!(p.changes.len(), 13);
        for (i, c) in p.changes.iter().enumerate() {
            assert_eq!((c.index, c.new), (i, old.settings.unwrap()[i]))
        }
    }
    #[test]
    fn only_strongest_stiffening() {
        let mut m = report();
        hits(&mut m, Kind::Bump, 4);
        hits(&mut m, Kind::Sustained, 3);
        for h in &mut m.hits[4..] {
            h.ticks = 100
        }
        let p = plan(&base(), &m, None);
        assert_eq!(p.changes.len(), 1);
        assert_eq!(p.changes[0].index, 4);
    }
    #[test]
    fn peak_label_leaves_graph_capped() {
        let x = Point {
            raw: [1.1052, 1.046],
            ..Default::default()
        };
        assert_eq!(peak_label(x.raw[0], false), "110.5%");
        assert_eq!(peak_label(x.raw[1], false), "104.6%");
        assert_eq!(x.display(), [1.; 2]);
        assert_eq!(peak_label(1., true), "100.0% *")
    }
}
// Ride files are the durable journal. Rebuild only observations available at the selected ride.
pub fn evaluate(
    ride: &Ride,
    r: &Report,
    files: &[PathBuf],
    path: Option<&Path>,
    profile: Profile,
) -> Plan {
    if ride
        .settings
        .is_some_and(|s| profile.mismatch(&s).is_some())
    {
        return Plan::default();
    }
    let mut history = History::default();
    let mut older: Vec<_> = files
        .iter()
        .filter(|f| path.is_none_or(|p| f.as_path() < p))
        .collect();
    older.sort_unstable();
    older.dedup();
    for file in older {
        if let Ok(old) = Ride::load(file) {
            if old.model == ride.model && old.bike == ride.bike {
                history.observe(ride, &old, &analyze(&old))
            }
        }
    }
    advise(ride, r, &history, profile)
}
#[cfg(test)]
fn plan(ride: &Ride, r: &Report, prior: Option<(&Ride, &Report)>) -> Plan {
    let mut h = History::default();
    if let Some((old, m)) = prior {
        h.observe(ride, old, m)
    }
    advise(ride, r, &h, TEST)
}
fn advise(ride: &Ride, r: &Report, history: &History, profile: Profile) -> Plan {
    let mut p = Plan {
        verdict: "No comparable previous ride".into(),
        ..Plan::default()
    };
    let n = r.landings.len();
    if n < MIN_LANDINGS {
        p.notices.push(format!(
            "{} more landings needed for landing advice.",
            MIN_LANDINGS - n
        ))
    }
    if r.seconds < MIN_SECONDS {
        p.notices.push(format!(
            "Ride for {:.0} more moving seconds.",
            (MIN_SECONDS - r.seconds).ceil()
        ));
        return p;
    }
    let Some(s) = ride.settings else {
        p.notices.push("No setup attached to this ride.".into());
        return p;
    };
    let trial = history.assess(s, score(r));
    let delta = trial.delta;
    match trial.result {
        ResultKind::First => {}
        ResultKind::Variation => {
            p.verdict = "Same setup, riding varied".into();
            p.notices.push(format!(
                "Normal variation {delta:+.2} points/min (score {:.2}, baseline {:.2}).",
                trial.score,
                trial.score - delta
            ));
        }
        ResultKind::Unclear => p.verdict = "No clear change".into(),
        ResultKind::Better => p.verdict = "Better".into(),
        ResultKind::Worse(before) => {
            p.verdict = "Worse — return to the previous setup".into();
            for i in 0..13 {
                if before[i] != s[i] {
                    let Some(target) = profile.next(i, s[i], before[i] > s[i]) else {
                        continue;
                    };
                    if (before[i] - target) * (before[i] - s[i]) < 0.
                        || history.failed.contains(&(s, i, target))
                    {
                        continue;
                    }
                    p.changes.push(Change {
                        index: i,
                        old: s[i],
                        new: target,
                        reason: format!(
                            "Load score rose from {:.1} to {:.1} per minute.",
                            trial.score - delta,
                            trial.score
                        ),
                        confidence: "Moderate",
                    })
                }
            }
            let mut after = s;
            for c in &p.changes {
                after[c.index] = c.new
            }
            if !profile.legal(&s, &after) {
                p.changes.clear()
            }
            return p;
        }
    }
    for e in 0..2 {
        if history.elsewhere[e]
            && !r.hits.iter().any(|h| h.end == e)
            && r.peak[e] < SOFT_PEAK
            && n >= SOFT_LANDINGS
            && r.landings.iter().filter(|l| l.impact >= HARD_SPEED).count() >= HARD_COUNT
        {
            p.notices.push(format!(
                "Warning — {} bottomed on another track with this bike.",
                ["Fork", "Rear"][e]
            ))
        }
    }
    p.changes = full::single_run(ride, r, profile, history).changes;
    if p.changes.is_empty() {
        p.notices
            .push("Keep this setup. No eligible change this ride.".into())
    }
    p
}
pub fn peak_label(peak: f64, capped: bool) -> String {
    format!(
        "{:.1}%{}",
        100. * peak.max(0.),
        if capped { " *" } else { "" }
    )
}
pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("MX Simulator")
        .join("setups")
}
pub fn render(data: &[u8], bike: &str, s: [f64; 13]) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    let mut seen = [0u8; 13];
    let mut same = false;
    for line in data.split_inclusive(|x| *x == 10) {
        let mut edited = false;
        if let Some(idx) = line.iter().position(|x| *x == b'=') {
            let field = &line[..idx];
            if field == b"bike" {
                same = std::str::from_utf8(&line[idx + 1..]).unwrap_or("").trim() == bike
                    && !bike.is_empty()
            }
            for (i, &val) in s.iter().enumerate() {
                if field == key(i).as_bytes() {
                    if !(0.0..=100.).contains(&val) || seen[i] > 0 {
                        return Err("Invalid suspension field".into());
                    }
                    seen[i] += 1;
                    edited = true;
                    out.extend_from_slice(format!("{}={val:.6}", key(i)).as_bytes());
                    out.extend_from_slice(if line.ends_with(b"\r\n") {
                        b"\r\n"
                    } else if line.ends_with(b"\n") {
                        b"\n"
                    } else {
                        b""
                    });
                }
            }
        }
        if !edited {
            out.extend_from_slice(line)
        }
    }
    if !same || seen.contains(&0) {
        return Err("Bike or template mismatch. Save a matching setup first.".into());
    }
    Ok(out)
}
#[cfg(test)]
fn checked_settings(mut s: Settings, plan: &Plan, profile: Profile) -> Result<Settings, String> {
    let mut seen = [false; 13];
    for c in &plan.changes {
        let i = c.index;
        if i >= 13
            || seen[i]
            || c.old != s[i]
            || profile.next(i, c.old, c.new > c.old) != Some(c.new)
        {
            return Err("Change outside guide".into());
        }
        seen[i] = true;
        s[i] = c.new;
    }
    Ok(s)
}
pub fn game_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_file())
                && e.metadata().is_ok_and(|m| m.len() <= 1048576)
        })
        .map(|e| e.path())
        .collect();
    files.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    files
}
pub const STARTERS: [(&str, &str, &str); 3] = [
    ("125", "rm125", "RM125"),
    ("250", "250sxf(2018)", "250SXF"),
    ("450", "fc450(2017)", "FC450"),
];
pub fn matching_template(dir: &Path, bike: &str, s: Settings) -> Result<Vec<u8>, String> {
    let mut files = game_files(dir);
    let preferred = STARTERS
        .iter()
        .find(|(_, b, _)| *b == bike)
        .map(|(name, _, _)| dir.join(name));
    files.sort_by_key(|p| Some(p) != preferred.as_ref());
    for file in files {
        if STARTERS
            .iter()
            .any(|(name, b, _)| file == dir.join(name) && *b != bike)
        {
            continue;
        }
        if let Ok(data) = fs::read(file) {
            if let Ok(bytes) = render(&data, bike, s) {
                return Ok(bytes);
            }
        }
    }
    Err("Missing matching template".into())
}
pub fn save_setup(
    dir: &Path,
    folder: PathBuf,
    bike: &str,
    mut s: Settings,
    plan: &Plan,
    profile: Profile,
    choice: full::Choice,
    details: &full::Details,
) -> Result<String, String> {
    let profile = choice.0.profile(profile.1, &s);
    if profile.mismatch(&s).is_some() {
        return Err("Setup matches another guide".into());
    }
    if plan.changes.is_empty() {
        return Err("No matching changes".into());
    }
    let mut seen = [false; 13];
    for c in &plan.changes {
        let i = c.index;
        if i >= 13 || seen[i] || c.old != s[i] || !(0.0..=100.).contains(&c.new) {
            return Err("Invalid setting".into());
        }
        let up = c.new > c.old;
        let one = profile.next(i, c.old, up);
        let two = one.and_then(|v| profile.next(i, v, up));
        if !details.revert
            && one != Some(c.new)
            && !(details.full && choice.1 != full::Style::Consistent && two == Some(c.new))
        {
            return Err("Change outside guide".into());
        }
        seen[i] = true;
        s[i] = c.new;
    }
    let mut before = s;
    for c in &plan.changes {
        before[c.index] = c.old
    }
    if !profile.legal(&before, &s) {
        return Err("Incompatible suspension pair".into());
    }
    if !details.revert {
        for c in &plan.changes {
            if let Some((_, j)) = profile.partner(c.index) {
                if seen[j]
                    && profile.next(c.index, c.old, c.new > c.old) != Some(c.new)
                    && profile.next(j, before[j], s[j] > before[j]) != Some(s[j])
                {
                    return Err("Partner moved too far".into());
                }
            }
        }
    }
    let result = matching_template(&folder, bike, s)?;
    let local = dir.join("setups");
    for dest in [&local, &folder] {
        fs::create_dir_all(dest).map_err(|e| e.to_string())?
    }
    for n in 1..=99999 {
        let mut stem = choice.stem();
        if choice.0 == full::Track::Sand && profile.0 == Guide::Hybrid {
            stem = stem.replacen("sand_", "sand_hybrid_", 1)
        }
        let name = format!("{stem}_{n:02}");
        if local.join(&name).exists() || folder.join(&name).exists() {
            continue;
        }
        for dest in [&local, &folder] {
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(dest.join(&name))
                .map_err(|e| e.to_string())?;
            file.write_all(&result).map_err(|e| e.to_string())?
        }
        return Ok(format!("/readsetup {name}"));
    }
    Err("No free setup name".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{Hit, Landing};
    fn sample() -> (Ride, Report) {
        (
            Ride {
                model: 28,
                track: 13,
                settings: Some(BASE),
                ..Ride::default()
            },
            Report {
                seconds: 60.,
                ..Report::default()
            },
        )
    }
    fn hit(k: usize, kind: Kind) -> Hit {
        Hit {
            end: k,
            first: 0,
            last: 0,
            peak: 1.05,
            kind,
            ticks: 3,
            above: 3,
        }
    }
    #[test]
    fn requirements() {
        let (a, mut r) = sample();
        for _ in 0..4 {
            r.hits.push(hit(0, Kind::Landing));
            r.landings.push(Landing {
                index: 0,
                air: 1.,
                impact: 20.,
                travel: [1.; 2],
                bounce: [0.; 2],
            })
        }
        assert!(plan(&a, &r, None).changes.is_empty());
        r.landings.push(Landing {
            index: 0,
            air: 1.,
            impact: 20.,
            travel: [1.; 2],
            bounce: [0.; 2],
        });
        assert_eq!(plan(&a, &r, None).changes.len(), 1);
        r.hits.truncate(1);
        assert!(plan(&a, &r, None).changes.is_empty());
        r.packing = [3, 4];
        r.seconds = 59.99;
        assert!(plan(&a, &r, None).changes.is_empty())
    }
    #[test]
    fn limits() {
        let (mut a, mut r) = sample();
        a.settings.as_mut().unwrap()[4] = 85.;
        for _ in 0..6 {
            r.hits.push(hit(0, Kind::Bump))
        }
        r.packing = [2, 4];
        let p = plan(&a, &r, None);
        assert_eq!(p.changes.len(), 1);
        assert_eq!((p.changes[0].index, p.changes[0].new), (1, 65.))
    }
    #[test]
    fn compare() {
        let (a, mut r) = sample();
        let (mut b, m) = sample();
        r.packing = [4, 0];
        b.settings.as_mut().unwrap()[2] = 75.;
        let p = plan(&a, &r, Some((&b, &m)));
        assert!(p.verdict.starts_with("Worse"));
        assert_eq!(p.changes[0].new, 75.);
        assert_eq!(plan(&b, &m, Some((&a, &r))).verdict, "Better");
        b.track = 27;
        assert!(plan(&a, &r, Some((&b, &m)))
            .verdict
            .starts_with("No comparable"));
        b.track = 13;
        b.model = 3;
        assert!(plan(&a, &r, Some((&b, &m)))
            .verdict
            .starts_with("No comparable"))
    }
    #[test]
    fn template() {
        let mut data = String::from("bike=rm125\r\nother=keep\r\n");
        for i in 0..13 {
            data += &format!("{}=0.000000\r\n", key(i))
        }
        let edited = render(data.as_bytes(), "rm125", [10.; 13]).unwrap();
        assert_eq!(edited, data.replace("=0.", "=10.").as_bytes());
        assert!(render(&edited, "different", [10.; 13]).is_err())
    }
}
