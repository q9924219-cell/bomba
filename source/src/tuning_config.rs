// Tuner policy. Rates use moving minutes, travel uses fractions, impact is ft/s.
pub const MIN_SECONDS: f64 = 60.;
pub const MIN_EVENTS: usize = 3;
pub const MIN_RATE: f64 = 2.;
pub const MIN_LANDINGS: usize = 5;
pub const MIN_LANDING_HITS: usize = 2;
pub const LANDING_FRACTION: f64 = 0.25;
pub const MIN_BOUNCES: usize = 3;
pub const BOUNCE: f64 = 0.28;
pub const BOUNCE_FRACTION: f64 = 0.5;
pub const DIVE: f64 = 0.35;
pub const SOFT_PEAK: f64 = 0.75;
pub const SOFT_LANDINGS: usize = 8;
pub const HARD_COUNT: usize = 3;
pub const HARD_SPEED: f64 = 25.;

pub const HISTORY_SIZE: usize = 16;
pub const MIN_DELTA: f64 = 1.;
pub const REL_DELTA: f64 = 0.20;
pub const PEAK_WEIGHT: f64 = 6.;
pub const DURATION_SCALE: f64 = 64.;
pub const GLANCING_LIMIT: f64 = 1.;
pub const HIT_THRESHOLD: f64 = 0.97;

// Memory order: fork HSC, LSC, HSR, LSR, spring, preload, oil,
// followed by shock HSC, LSC, HSR, LSR, spring, preload.
pub type Table = [&'static [u8]; 13];
pub const SX250: Table = [
    &[90, 92, 95],
    &[72, 75, 80, 85],
    &[80, 81, 82, 83, 84, 85, 90],
    &[55, 60, 65, 70],
    &[80, 85, 90, 100],
    &[45, 50, 55, 60, 65, 70],
    &[75, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 100],
    &[85, 90],
    &[70, 75, 80, 85],
    &[83, 85, 88, 90, 100],
    &[80, 85, 88, 90, 100],
    &[45, 50, 55, 60, 65],
    &[35, 40, 45, 50, 55, 60, 65],
];
pub const SX450: Table = {
    let mut t = SX250;
    t[4] = &[90, 100];
    t[12] = &[35, 40, 45, 50, 55, 60, 65, 70, 75, 80];
    t
};
// Paired MX and Sand settings. Each row is a primary value and legal partners.
pub type Rows = &'static [(u8, &'static [u8])];
pub const PAIRS: [(usize, usize); 6] = [(0, 2), (4, 5), (7, 9), (8, 10), (11, 12), (1, 3)];
const FORK_FAST: Rows = &[
    (85, &[75, 80, 85]),
    (90, &[75, 80, 81, 82, 83, 84, 85]),
    (92, &[75, 80, 81, 82, 83, 84, 85]),
];
const FORK_SPRING: Rows = &[
    (70, &[32, 35, 40]),
    (75, &[30, 32, 35, 40, 45]),
    (80, &[32, 35, 40, 45]),
    (85, &[35, 40, 45]),
];
const SHOCK_FAST: Rows = &[
    (85, &[80, 82, 83, 85, 86, 90]),
    (90, &[80, 81, 82, 83, 84, 85, 90]),
    (92, &[81]),
];
const SHOCK_SLOW: Rows = &[
    (55, &[50, 55]),
    (60, &[50, 55, 60, 65, 70]),
    (65, &[50, 55, 60, 65, 70, 75]),
    (70, &[49, 55, 60, 65, 70, 75, 80]),
];
const SHOCK_SPRING: Rows = &[(65, &[35, 40, 45]), (70, &[35, 40]), (75, &[35])];
const FORK_SLOW: Rows = &[
    (60, &[60, 65, 70]),
    (63, &[70]),
    (65, &[60, 65, 70]),
    (70, &[60, 65, 70, 75, 80]),
    (75, &[65, 70]),
];
const SHOCK_EXTRA: Rows = &[(60, &[35])];
const FORK_EXTRA: Rows = &[(45, &[40]), (50, &[45]), (55, &[55])];
const COMMON: [Rows; 6] = [
    FORK_FAST,
    FORK_SPRING,
    SHOCK_FAST,
    SHOCK_SLOW,
    SHOCK_SPRING,
    FORK_SLOW,
];
const EXTRA: [Rows; 6] = [&[], &[], &[], &[], SHOCK_EXTRA, FORK_EXTRA];
const OIL: &[u8] = &[80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90];
fn mx_table(class: Class) -> Table {
    static LISTS: [std::sync::OnceLock<[Vec<u8>; 13]>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    let cached = LISTS[class as usize].get_or_init(|| {
        let mut values: [Vec<u8>; 13] = Default::default();
        for (n, (a, b)) in PAIRS.into_iter().enumerate() {
            for &(x, ys) in rows(class, n) {
                values[a].push(x);
                values[b].extend_from_slice(ys)
            }
        }
        values[6].extend_from_slice(OIL);
        values.map(|mut v| {
            v.sort_unstable();
            v.dedup();
            v
        })
    });
    std::array::from_fn(|i| cached[i].as_slice())
}
fn rows(class: Class, n: usize) -> impl Iterator<Item = &'static (u8, &'static [u8])> {
    COMMON[n]
        .iter()
        .chain(if class == Class::C250 { EXTRA[n] } else { &[] }.iter())
}
pub static MX250: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| mx_table(Class::C250));
pub static MX450: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| mx_table(Class::C450));
pub const OFF_LIST_LIMIT: f64 = 5.;
fn hybrid_table(class: Class) -> Table {
    static MERGED: [std::sync::OnceLock<[Vec<u8>; 13]>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    let data = MERGED[class as usize].get_or_init(|| {
        let sx = Profile(Guide::SX, class).table();
        let mx = Profile(Guide::MX, class).table();
        std::array::from_fn(|i| {
            let mut list = [sx[i], mx[i]].concat();
            list.sort_unstable();
            list.dedup();
            list
        })
    });
    std::array::from_fn(|i| data[i].as_slice())
}
static HYBRID250: std::sync::LazyLock<Table> =
    std::sync::LazyLock::new(|| hybrid_table(Class::C250));
static HYBRID450: std::sync::LazyLock<Table> =
    std::sync::LazyLock::new(|| hybrid_table(Class::C450));
pub const MX_WARNING_COUNT: usize = 2;
impl Profile {
    fn listed(self, i: usize, v: f64) -> bool {
        self.table()[i].iter().any(|&n| v == n as f64)
    }
    fn within_limit(self, i: usize, from: f64, to: f64) -> bool {
        (from - to).abs() <= OFF_LIST_LIMIT || self.listed(i, from)
    }
    pub fn matches(self, s: &[f64; 13]) -> usize {
        (0..13).filter(|&i| self.listed(i, s[i])).count()
    }
    pub fn mismatch(self, s: &[f64; 13]) -> Option<Guide> {
        (self.0 == Guide::MX && 13 - self.matches(s) >= MX_WARNING_COUNT).then_some(Guide::Hybrid)
    }
    fn hybrid_move(self, i: usize, from: f64, to: f64) -> bool {
        if from == to {
            return true;
        }
        let up = to > from;
        let Some(first) = self.next(i, from, up) else {
            return false;
        };
        if first == to {
            return true;
        }
        let mx = Self(Guide::MX, self.1);
        mx.listed(i, from) && mx.listed(i, to) && self.next(i, first, up) == Some(to)
    }
    fn hybrid_pair(self, n: usize, old: &[f64; 13], new: &[f64; 13]) -> bool {
        let (a, b) = PAIRS[n];
        let mx = Self(Guide::MX, self.1);
        let inside = |s: &[f64; 13]| mx.listed(a, s[a]) && mx.listed(b, s[b]);
        if inside(new) && !mx.pair_ok(n, new) {
            return false;
        }
        let single = |i: usize| self.next(i, old[i], new[i] > old[i]) == Some(new[i]);
        if !inside(old) || !inside(new) {
            return (old[a] == new[a] && single(b)) || (old[b] == new[b] && single(a));
        }
        old[a] == new[a] || old[b] == new[b] || single(a) || single(b)
    }
    pub fn pair_ok(self, n: usize, s: &[f64; 13]) -> bool {
        let (a, b) = PAIRS[n];
        self.0 == Guide::SX
            || rows(self.1, n)
                .any(|&(x, ys)| x as f64 == s[a] && ys.iter().any(|&y| y as f64 == s[b]))
    }
    pub fn partner(self, i: usize) -> Option<(usize, usize)> {
        if self.0 == Guide::SX {
            return None;
        }
        PAIRS.iter().enumerate().find_map(|(n, &(a, b))| {
            if i == a {
                Some((n, b))
            } else if i == b {
                Some((n, a))
            } else {
                None
            }
        })
    }
    pub fn legal(self, old: &[f64; 13], new: &[f64; 13]) -> bool {
        if (0..13).any(|i| old[i] != new[i] && !self.within_limit(i, old[i], new[i])) {
            return false;
        }
        if self.0 == Guide::SX {
            return true;
        }
        if self.0 == Guide::Hybrid && (0..13).any(|i| !self.hybrid_move(i, old[i], new[i])) {
            return false;
        }
        if new[11] == 75. && new[12] == 40. {
            return false;
        }
        PAIRS.iter().enumerate().all(|(n, &(a, b))| {
            (old[a] == new[a] && old[b] == new[b])
                || ((if self.0 == Guide::Hybrid {
                    self.hybrid_pair(n, old, new)
                } else {
                    self.pair_ok(n, new)
                }) && !(matches!(a, 4 | 11) && new[a] < old[a] && new[b] > old[b]))
        })
    }
    // The primary moves in its measured direction. The companion stays fixed if
    // possible, otherwise it can move only to an immediately adjacent value.
    pub fn step(self, s: [f64; 13], i: usize, up: bool, double: bool) -> Option<Vec<(usize, f64)>> {
        let first = self.next(i, s[i], up)?;
        let second = if double {
            self.next(i, first, up)
                .filter(|&v| self.within_limit(i, s[i], v))
        } else {
            None
        };
        let mut best = None;
        let mut distance = f64::INFINITY;
        for target in [second, Some(first)].into_iter().flatten() {
            let mut after = s;
            after[i] = target;
            let Some((pair, j)) = self.partner(i) else {
                if self.0 == Guide::Hybrid && !self.hybrid_move(i, s[i], target) {
                    continue;
                }
                return Some(vec![(i, target)]);
            };
            if self.0 == Guide::Hybrid {
                if !self.hybrid_move(i, s[i], target) {
                    continue;
                }
                if self.hybrid_pair(pair, &s, &after) {
                    return Some(vec![(i, target)]);
                }
            } else if self.pair_ok(pair, &after) {
                return Some(vec![(i, target)]);
            }
            for higher in [false, true] {
                let Some(y) = self.next(j, s[j], higher) else {
                    continue;
                };
                if matches!(j, 4 | 11) && y < s[j] {
                    continue;
                }
                after[j] = y;
                if self.0 == Guide::Hybrid && !self.hybrid_pair(pair, &s, &after) {
                    continue;
                }
                if !self.pair_ok(pair, &after) || (matches!(i, 4 | 11) && target < s[i] && y > s[j])
                {
                    continue;
                }
                let d = (y - s[j]).abs();
                if d < distance {
                    best = Some(vec![(i, target), (j, y)]);
                    distance = d
                }
            }
        }
        best
    }
}
// Estimated median peak compression in strokes/s, fork then shock.
// Six saved rides, 85 fork and 261 rear rises >=20% to >=35% within 16 ticks.
// Use a three-tick slope, allowing dropped frames, and separate peaks by 16 ticks.
pub const FAST_COMPRESSION: [f64; 2] = [6.204, 7.750];
pub const DEEP_REBOUND: f64 = 0.65;
pub const QUIET_END: f64 = 0.35;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Guide {
    SX,
    #[default]
    MX,
    Hybrid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    C250,
    C450,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile(pub Guide, pub Class);
impl Profile {
    pub fn table(self) -> &'static Table {
        match self {
            Self(Guide::SX, Class::C250) => &SX250,
            Self(Guide::SX, Class::C450) => &SX450,
            Self(Guide::MX, Class::C250) => &MX250,
            Self(Guide::MX, Class::C450) => &MX450,
            Self(Guide::Hybrid, Class::C250) => &HYBRID250,
            Self(Guide::Hybrid, Class::C450) => &HYBRID450,
        }
    }
    pub fn next(self, i: usize, value: f64, up: bool) -> Option<f64> {
        let mut values = self.table().get(i)?.iter().map(|&x| f64::from(x));
        let target = if up {
            values.find(|&v| v > value)
        } else {
            values.rfind(|&v| v < value)
        };
        target.filter(|&v| self.within_limit(i, value, v))
    }
}

// Priorities only. Columns: landing, bump, sustained load, packing,
// bounce, dive, underused travel, prolonged deep travel.
pub const TRACK_WEIGHTS: [[f64; 8]; 3] = [
    [2.1, 0.95, 0.9, 1.7, 1.65, 1., 1., 1.],    // SX
    [1., 1., 1., 1., 1., 1., 1., 1.],           // MX
    [0.8, 1.65, 1.3, 1.8, 0.85, 0.9, 0.7, 1.7], // Sand
];
pub const STYLE_WEIGHTS: [[f64; 8]; 4] = [
    [1.; 8],                                   // Practice
    [0.8, 1., 1., 1., 1., 1., 0.8, 1.],        // Qualifying
    [1., 1., 1., 1.2, 1.2, 1., 1., 1.1],       // Race consistent
    [1.45, 1.45, 1.6, 1., 1., 1., 0.75, 1.45], // Race charge
];
pub const FAST_BONUS: f64 = 1.6;
pub const SPREAD_BONUS: f64 = 1.3;
pub const IMPACT_BONUS: f64 = 1.4;
pub const TYPE_BONUS: f64 = 1.5;
pub const BASE_RIDES: usize = 3;
pub const BASE_SECONDS: f64 = 300.;
pub const BASE_LANDINGS: usize = 20;
pub const TYPE_RIDES: usize = 2;
pub const STRONG_RATE: f64 = 5.;
pub const DEEP_TICKS: i32 = 64;
pub const DEEP_LIMIT: [f64; 3] = [0.85, 0.85, 0.90];
pub const BALANCE_GAP: f64 = 0.18;

// Profile multipliers apply only to measured evidence. 0 means Auto in every row.
pub const PRIORITY_MIN: f64 = 0.5;
pub const PRIORITY_MAX: f64 = 2.5;
pub const EMPHASIS: f64 = 1.36;
pub const LIGHT: f64 = 1.14;
pub const STRONG: f64 = 1.55;
// Estimated starting limits for MX and SX. Columns are small/big impact (ft/s),
// short/long airtime (s), choppy/rough bumps per minute, big directional bumps/min.
pub const ESTIMATED_LIMITS: [[f64; 7]; 2] = [
    [14., 26., 0.42, 0.85, 5., 14., 6.],
    [13., 24., 0.36, 0.70, 6., 16., 7.],
];
pub const CALIBRATION_RIDES: usize = 5;
pub const AUTO_LANDINGS: usize = 5;
pub const AUTO_SECONDS: f64 = 60.;
pub const BUMP_RISE: f64 = 0.22;
pub const BUMP_PEAK: f64 = 0.60;
pub const BUMP_THROTTLE: f64 = 0.35;
pub const BUMP_SLOWDOWN: f64 = 1.5;
pub const PROFILE_BALANCE: f64 = 0.1;
