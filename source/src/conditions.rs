use super::{
    full::{Choice, Track},
    *,
};
use std::io;
pub type Row = (&'static str, &'static [&'static str]);
const CONDITION: Row = (
    "Condition",
    &["Smooth", "Light chop", "Choppy", "Rough", "Destroyed"],
);
const RUTS: Row = ("Ruts", &["None", "Shallow", "Medium", "Deep", "Very deep"]);
const SIZE: &[&str] = &["Small", "Medium", "Big", "Huge"];
const AMOUNT: &[&str] = &["Few", "Some", "Lots", "Nonstop"];
const BUMPS: &[&str] = &["None", "Small", "Medium", "Big", "Huge"];
const FACES: Row = ("Faces", &["Smooth", "Steep", "Kickers"]);
const SHORT: Row = ("Landing short", &["Never", "Sometimes", "Often"]);
const TURNS: Row = ("Turns", &["Flat", "Mixed", "Berms", "Bowls"]);
const FIRM: Row = (
    "Firmness",
    &["Very plush", "Plush", "Balanced", "Firm", "Very firm"],
);
const HANDLE: Row = (
    "Handling",
    &[
        "Turns best",
        "Turns well",
        "Balanced",
        "Stable",
        "Most stable",
    ],
);
// Keep the surface slot for old ride snapshots. Display order is independent of file order.
const MX: [Row; 18] = [
    ("Surface", &["Hard", "Loam", "Soft", "Mud"]),
    CONDITION,
    RUTS,
    ("Size", SIZE),
    ("Amount", AMOUNT),
    ("Landings", &["Downslope", "Mixed", "Mostly flat", "Flat"]),
    ("Braking", BUMPS),
    ("Acceleration", BUMPS),
    ("Hills", &["Flat", "Small", "Medium", "Big", "Huge"]),
    ("Speed", &["Slow", "Medium", "Fast", "Very fast"]),
    FACES,
    SHORT,
    ("Shape", &["Rolling", "Mixed", "Square edge"]),
    ("Spacing", &["Far apart", "Mixed", "Tight"]),
    ("Rollers", &["None", "Few", "Some", "Lots"]),
    TURNS,
    FIRM,
    HANDLE,
];
const SX: [Row; 15] = [
    ("Surface", &["Hard", "Tacky", "Soft"]),
    CONDITION,
    RUTS,
    ("Size", BUMPS),
    ("Shape", &["Rounded", "Mixed", "Steep"]),
    ("Style", &["Skim", "Mixed", "Jump through"]),
    ("Rhythm sections", AMOUNT),
    ("Triples", SIZE),
    ("Landings", &["Clean", "Mixed", "Flat"]),
    TURNS,
    ("Amount", &["Few", "Some", "Lots"]),
    FACES,
    SHORT,
    FIRM,
    HANDLE,
];
pub fn groups(t: Track) -> &'static [(&'static str, &'static [usize])] {
    if t == Track::SX {
        &[
            ("Track", &[1, 2]),
            ("Whoops", &[3, 10, 4, 5]),
            ("Jumps", &[7, 6, 11, 8, 12]),
            ("Turns", &[9]),
            ("Feel", &[13, 14]),
        ]
    } else {
        &[
            ("Track", &[1, 9, 2, 8]),
            ("Jumps", &[3, 4, 10, 5, 11]),
            ("Bumps", &[6, 7, 12, 13, 14]),
            ("Turns", &[15]),
            ("Feel", &[16, 17]),
        ]
    }
}

#[test]
fn old_and_new_profiles() {
    let old = [0, 3, 3, 3, 3, 3, 3, 3, 3, 0];
    let mx = migrate(old, false).unwrap();
    assert_eq!(&mx[..9], &[0, 4, 4, 3, 3, 4, 4, 4, 4]);
    let sx = migrate([0, 3, 3, 4, 2, 2, 3, 3, 3, 3], true).unwrap();
    assert_eq!(&sx[..13], &[0, 4, 4, 4, 3, 3, 3, 3, 0, 4, 0, 0, 3]);
    let p = std::env::temp_dir().join(format!("mx-track-{}-v1", std::process::id()));
    fs::write(&p, "MTC1 false\n14\nOld\n0 3 3 3 3 3 3 3 3 0\nlegacy.mxp\n").unwrap();
    let mut a = Conditions::load(&p, Track::Hybrid).unwrap();
    assert_eq!(a.v, mx);
    a.v[16] = 5;
    a.v[17] = 1;
    a.save(&p).unwrap();
    assert_eq!(Conditions::load(&p, Track::MX), Some(a));
    fs::remove_file(p).unwrap();
    for t in [Track::MX, Track::SX, Track::Hybrid, Track::Sand] {
        let mut c = Conditions::auto(t);
        let n = rows(t).len();
        c.v[n - 1] = 5;
        c.v[n - 2] = 1;
        for e in 0..2 {
            for k in 0..8 {
                assert_eq!(c.factor(t, e, k, [0.; 2]), 1.)
            }
        }
    }
}
fn migrate(old: [usize; 10], sx: bool) -> Option<[usize; 18]> {
    let mut v = [0; 18];
    v[..10].copy_from_slice(&old);
    v[1] = *[0, 1, 3, 4].get(old[1])?;
    v[2] = *[0, 1, 2, 4].get(old[2])?;
    if sx {
        v[4] = *[0, 1, 3].get(old[4])?;
        v[5] = *[0, 1, 3].get(old[5])?;
        v[8] = if old[8] == 1 { 1 } else { 0 };
        v[12] = *[0, 0, 2, 3].get(old[8])?;
        v[9] = *[0, 1, 3, 4].get(old[9])?;
    } else {
        v[5] = *[0, 1, 2, 4].get(old[5])?;
        for i in [6, 7, 8] {
            v[i] = *[0, 1, 2, 4].get(old[i])?
        }
        v[9] = 0;
    }
    Some(v)
}
pub fn rows(t: Track) -> &'static [Row] {
    if t == Track::SX {
        &SX
    } else {
        &MX
    }
}
pub fn family(t: Track) -> &'static str {
    if t == Track::SX {
        "SX"
    } else {
        "MX"
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Conditions {
    pub sx: bool,
    pub name: String,
    pub id: u128,
    pub v: [usize; 18],
    pub link: String,
}
impl Conditions {
    pub fn auto(t: Track) -> Self {
        Self {
            sx: t == Track::SX,
            name: "Auto".into(),
            ..Default::default()
        }
    }
    pub fn visible(&self, t: Track, i: usize) -> bool {
        i < rows(t).len()
            && !(t == Track::Sand && i == 0)
            && !(t == Track::SX && self.v[3] == 1 && matches!(i, 4 | 5 | 10))
    }
    pub fn summary(&self, t: Track) -> String {
        let n = (1..rows(t).len())
            .filter(|&i| self.visible(t, i) && self.v[i] != 0)
            .count();
        if n == 0 {
            "All auto".into()
        } else {
            format!("{n} set")
        }
    }
    pub fn same(&self, other: &Self, t: Track) -> bool {
        self.sx == other.sx
            && self.sx == (t == Track::SX)
            && (t == Track::Sand || self.v[0] == other.v[0])
            && self.v[1] == other.v[1]
    }
    pub fn factor(&self, t: Track, e: usize, k: usize, p95: [f64; 2]) -> f64 {
        if self.sx != (t == Track::SX) {
            return 1.;
        }
        let v = self.v;
        let mut w = 1.;
        let mut boost = |on: bool, keys: &[usize], factor: f64| {
            if on && keys.contains(&k) {
                w *= factor
            }
        };
        if self.sx {
            let whoops = v[3] != 1;
            let hard = whoops && (v[3] >= 4 || v[4] == 3 || v[10] == 3);
            boost(hard, &[3, 4], STRONG);
            boost(hard && e == 1, &[1, 2, 7], EMPHASIS);
            boost(whoops && v[5] == 1, &[3, 7], EMPHASIS);
            boost(
                whoops && v[5] == 1 && p95[e] > p95[1 - e] + PROFILE_BALANCE,
                &[0, 1, 2, 3, 7],
                EMPHASIS,
            );
            boost(whoops && v[5] == 3, &[0, 4], EMPHASIS);
            boost(v[6] >= 3, &[3, 4], EMPHASIS);
            boost(
                v[7] >= 3 || v[8] == 3 || v[12] >= 2 || v[11] >= 2,
                &[0],
                if v[8] == 3 { STRONG } else { EMPHASIS },
            );
            boost(v[9] >= 3, &[2, 7], EMPHASIS);
            boost(v[1] >= 3, &[1, 3], STRONG);
            boost(v[2] >= 4, &[2, 7], EMPHASIS);
            boost(v[1] == 1, &[6], LIGHT);
        } else {
            boost(
                v[3] >= 3 || v[5] >= 3 || v[10] >= 2 || v[11] >= 2,
                &[0, 4],
                EMPHASIS,
            );
            boost(v[4] >= 3, &[0, 4], LIGHT);
            boost(
                e == 0 && v[6] >= 2,
                &[0, 1, 2, 3, 5],
                if v[6] >= 4 { STRONG } else { LIGHT },
            );
            boost(
                e == 1 && v[7] >= 2,
                &[0, 1, 2, 3, 4],
                if v[7] >= 4 { STRONG } else { LIGHT },
            );
            boost(
                v[1] >= 2,
                &[1, 3, 4],
                if v[1] >= 4 { STRONG } else { LIGHT },
            );
            boost(v[2] >= 4 || v[8] >= 4 || v[15] >= 3, &[2, 7], EMPHASIS);
            boost(v[9] >= 3 || v[12] == 3, &[1, 4], LIGHT);
            boost(v[12] == 1 || v[14] >= 3, &[2, 7], LIGHT);
            boost(v[13] == 3 || v[14] >= 3, &[3, 4], EMPHASIS);
            boost(v[15] == 1 && e == 0, &[5], LIGHT);
            boost(t != Track::Sand && v[0] >= 3, &[7], EMPHASIS); // Sand already weights deep travel
            boost((t != Track::Sand && v[0] == 1) || v[1] == 1, &[6], STRONG);
        }
        w
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if self.name.trim().is_empty()
            || self.name.contains(['\n', '\r'])
            || self.link.contains(['\n', '\r', '/', '\\', ':'])
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(path.parent().unwrap())?;
        let data = format!(
            "MTC2 {}\n{}\n{}\n{}\n{}\n",
            self.sx,
            self.id,
            self.name,
            self.v.map(|i| i.to_string()).join(" "),
            self.link
        );
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&tmp, data)?;
        fs::rename(tmp, path)
    }
    pub fn load(path: &Path, t: Track) -> Option<Self> {
        let data = fs::read_to_string(path).ok()?;
        let mut l = data.lines();
        let header = l.next()?;
        let id = l.next()?.parse().ok()?;
        let name = l.next()?.to_string();
        let data = l
            .next()?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<usize>, _>>()
            .ok()?;
        let sx = t == Track::SX;
        let v: [usize; 18] = if header == format!("MTC1 {sx}") {
            migrate(data.try_into().ok()?, sx)?
        } else if header == format!("MTC2 {sx}") {
            data.try_into().ok()?
        } else {
            return None;
        };
        if rows(t)
            .iter()
            .enumerate()
            .any(|(i, row)| v[i] > row.1.len())
        {
            return None;
        }
        let link = l.next()?.to_owned();
        Some(Self {
            sx: t == Track::SX,
            name,
            id,
            v,
            link,
        })
    }
    pub fn file(dir: &Path, t: Track, id: u128) -> PathBuf {
        dir.join("setups")
            .join(format!("{}-{id}.profile", family(t)))
    }
    pub fn preference(dir: &Path, t: Track, track: i32) -> PathBuf {
        dir.join("setups")
            .join(format!("{}-{track}.selected", family(t)))
    }
    pub fn selected(dir: &Path, t: Track, track: i32) -> Self {
        let p = Self::preference(dir, t, track);
        let Some(c) = Self::load(&p, t).or_else(|| {
            (!p.exists() && track != -1)
                .then(|| Self::load(&Self::preference(dir, t, -1), t))
                .flatten()
        }) else {
            return Self::auto(t);
        };
        if c.id == 0 {
            return c;
        }
        Self::load(&Self::file(dir, t, c.id), t).unwrap_or_else(|| Self::auto(t))
    }
    pub fn recorded(path: &Path, t: Track) -> Self {
        Self::load(&path.with_extension(family(t)), t).unwrap_or_else(|| Self::auto(t))
    }
    pub fn record(&self, path: &Path, t: Track) -> io::Result<()> {
        self.save(&path.with_extension(family(t)))
    }
}
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Update {
    pub row: usize,
    pub value: usize,
    pub text: String,
}
fn metrics(ride: &Ride, r: &Report) -> [f64; 5] {
    let quant = |mut a: Vec<f64>| {
        a.sort_by(f64::total_cmp);
        a.get(a.len() * 3 / 4).copied().unwrap_or_default()
    };
    let mut m = [
        quant(r.landings.iter().map(|l| l.impact).collect()),
        quant(r.landings.iter().map(|l| l.air).collect()),
        0.,
        0.,
        0.,
    ];
    let mut last = None;
    for (i, a) in ride.points.iter().enumerate().skip(12) {
        let b = ride.points[i - 12];
        if a.epoch != b.epoch
            || a.tick - b.tick > 18
            || last.is_some_and(|j| i - j < 25)
            || !(0..2).any(|e| a.raw[e] >= BUMP_PEAK && a.raw[e] - b.raw[e] >= BUMP_RISE)
            || r.landings.iter().any(|l| l.index.abs_diff(i) < 35)
        {
            continue;
        }
        last = Some(i);
        m[2] += 1.;
        if b.speed - a.speed > BUMP_SLOWDOWN {
            m[3] += 1.
        }
        if a.throttle > BUMP_THROTTLE {
            m[4] += 1.
        }
    }
    for v in &mut m[2..] {
        *v *= 60. / r.seconds.max(1.)
    }
    m
}
fn limits(t: Track, history: &[[f64; 5]]) -> [f64; 7] {
    let mut out = ESTIMATED_LIMITS[usize::from(t == Track::SX)];
    for (i, col) in [0, 0, 1, 1, 2, 2, 3].into_iter().enumerate() {
        let mut values: Vec<_> = history
            .iter()
            .map(|m| if i == 6 { m[3].max(m[4]) } else { m[col] })
            .filter(|v| *v > 0.)
            .collect();
        if values.len() < CALIBRATION_RIDES {
            continue;
        }
        values.sort_by(f64::total_cmp);
        let lo = values[values.len() / 4];
        let hi = values[3 * values.len() / 4];
        if hi > lo {
            out[i] = if i % 2 == 1 || i == 6 { hi } else { lo }
        }
    }
    out
}
pub fn disagreement(
    c: &Conditions,
    t: Track,
    ride: &Ride,
    r: &Report,
    files: &[PathBuf],
    path: &Path,
) -> Option<Update> {
    if r.seconds < AUTO_SECONDS {
        return None;
    }
    let m = metrics(ride, r);
    let mut history = vec![];
    for p in files {
        if p.as_path() >= path || Choice::read(p).is_none_or(|x| family(x.0) != family(t)) {
            continue;
        }
        let Ok(old) = Ride::load(p) else { continue };
        if old.bike != ride.bike || old.model != ride.model {
            continue;
        }
        let report = analyze(&old);
        if report.seconds >= AUTO_SECONDS {
            let mut a = metrics(&old, &report);
            if report.landings.len() < AUTO_LANDINGS {
                a[0] = 0.;
                a[1] = 0.
            }
            history.push(a)
        }
    }
    let [low, high, short, long, choppy, rough, big] = limits(t, &history);
    let mut observed = vec![];
    if r.landings.len() >= AUTO_LANDINGS {
        let size = if m[0] >= high && m[1] >= long {
            3
        } else if m[0] <= low && m[1] <= short {
            1
        } else {
            2
        };
        if t != Track::SX {
            observed.push((3, size, "Jumps"))
        }
    }
    if t != Track::SX {
        observed.push((
            1,
            if m[2] >= rough {
                4
            } else if m[2] < choppy {
                1
            } else {
                2
            },
            "Condition",
        ));
        for (i, n) in [(6, m[3]), (7, m[4])] {
            observed.push((
                i,
                if n >= big {
                    4
                } else if n == 0. {
                    1
                } else {
                    2
                },
                rows(t)[i].0,
            ))
        }
    } else if m[2] >= rough {
        observed.push((1, 4, "Condition"))
    }
    for (row, value, key) in observed {
        if c.v[row] != 0 && c.v[row].abs_diff(value) >= 2 {
            return Some(Update {
                row,
                value,
                text: format!(
                    "{key} measured {}. Update?",
                    rows(t)[row].1[value - 1].to_lowercase()
                ),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::full::TRACKS;
    use super::*;
    #[test]
    fn auto_neutral_and_no_cross_family_leak() {
        for t in TRACKS {
            let a = Conditions::auto(t);
            let mut wrong = Conditions::auto(if t == Track::SX { Track::MX } else { Track::SX });
            wrong.v = [3; 18];
            for end in 0..2 {
                for k in 0..8 {
                    for c in [&a, &wrong] {
                        assert_eq!(c.factor(t, end, k, [0.2, 0.9]), 1.)
                    }
                }
            }
        }
    }
    #[test]
    fn hidden_rows_and_surface_condition_keys() {
        let mut c = Conditions::auto(Track::SX);
        c.v[3] = 1;
        c.v[4] = 2;
        c.v[5] = 2;
        assert!(!c.visible(Track::SX, 4) && !c.visible(Track::SX, 5));
        assert_eq!(c.factor(Track::SX, 1, 4, [0.; 2]), 1.);
        let mut v = Conditions::auto(Track::MX);
        assert!(!v.visible(Track::Sand, 0));
        let a = v.clone();
        v.v[0] = 1;
        assert!(v.same(&a, Track::Sand));
        assert!(!v.same(&a, Track::Hybrid));
        v.v[1] = 3;
        assert!(!v.same(&a, Track::Sand));
        assert!(!v.same(&c, Track::SX));
    }
    #[test]
    fn measured_bumps_braking_and_throttle_and_limits() {
        let mut r = Ride::default();
        for i in 0..240 {
            r.points.push(crate::ride::Point {
                tick: i,
                raw: if i % 40 == 30 { [0.85; 2] } else { [0.3; 2] },
                speed: 50. - (i % 40) as f64,
                throttle: 0.7,
                ..Default::default()
            })
        }
        let a = Report {
            seconds: 60.,
            ..Default::default()
        };
        assert_eq!(metrics(&r, &a), [0., 0., 6., 6., 6.]);
        assert_ne!(limits(Track::MX, &[]), limits(Track::SX, &[]));
        let data: Vec<_> = (1..=8).map(|i| [i as f64; 5]).collect();
        assert_eq!(limits(Track::MX, &data)[1], 7.);
    }
    #[test]
    fn disagreement_needs_evidence_and_never_updates_on_its_own() {
        let mut a = Conditions::auto(Track::MX);
        a.v[3] = 1;
        let mut r = Report {
            seconds: 61.,
            ..Default::default()
        };
        let prompt =
            |m: &Report| disagreement(&a, Track::MX, &Ride::default(), m, &[], Path::new("test"));
        assert!(prompt(&r).is_none());
        for i in 0..6 {
            r.landings.push(crate::analysis::Landing {
                index: i,
                air: 1.,
                impact: 32.,
                travel: [0.; 2],
                bounce: [0.; 2],
            })
        }
        assert_eq!(prompt(&r).unwrap().value, 3);
        assert_eq!(a.v[3], 1);
    }
}
