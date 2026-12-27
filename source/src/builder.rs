use super::*;
use crate::build_config as cfg;
const GUIDES: [Track; 3] = [Track::SX, Track::MX, Track::Hybrid];
fn start(g: Profile) -> Numbers {
    let mut s = match g.0 {
        Guide::SX => cfg::SX,
        Guide::MX => cfg::MX,
        Guide::Hybrid => cfg::HYBRID,
    };
    if g.1 == Class::C250 && g.0 != Guide::MX {
        s[12] = cfg::SMALL_PRELOAD
    }
    s
}
const LINKS: [(usize, usize); 6] = [(0, 2), (1, 3), (4, 5), (7, 9), (8, 10), (11, 12)];
fn listed(g: Profile, i: usize, v: f64) -> bool {
    g.table()[i].iter().any(|&x| x as f64 == v)
}
pub(super) fn pair(g: Profile, s: &Numbers, i: usize, j: usize) -> bool {
    let (i, j) = if i > j { (j, i) } else { (i, j) };
    let mx = Profile(Guide::MX, g.1);
    let sx = Profile(Guide::SX, g.1);
    (g.0 != Guide::SX && mx.pair_ok(mx.partner(i).unwrap().0, s))
        || (g.0 != Guide::MX && listed(sx, i, s[i]) && listed(sx, j, s[j]))
}
pub(super) fn check(g: Profile, base: &Numbers, s: &Numbers) -> bool {
    valid(s)
        && listed(g, 6, s[6])
        && LINKS.iter().all(|&(i, j)| {
            pair(g, s, i, j) || (g.0 == Guide::Hybrid && base[i] == s[i] && base[j] == s[j])
        })
}
fn fits(g: Profile, s: &Numbers) -> bool {
    // Hybrid can retain an original pair. Only take sources in the guide
    // or the rider's supplied legacy pair, not arbitrary out-of-range numbers.
    check(g, s, s)
        && (0..13).all(|i| listed(g, i, s[i]) || g.0 == Guide::Hybrid && s[i] == start(g)[i])
}
fn slide(row: &[u8], value: f64, points: f64) -> f64 {
    let i = (0..row.len())
        .min_by(|&a, &b| {
            (row[a] as f64 - value)
                .abs()
                .total_cmp(&(row[b] as f64 - value).abs())
        })
        .unwrap();
    let steps = if points < 0. { i } else { row.len() - 1 - i };
    let delta = (steps as f64 * points.clamp(-10., 10.) / 10.).round() as isize;
    row[(i as isize + delta) as usize] as f64
}
fn estimate(g: Profile, base: Numbers, a: [f64; 13]) -> Numbers {
    let mut s = base;
    for (i, j) in LINKS {
        if a[i] == 0. && a[j] == 0. {
            continue;
        }
        s[i] = slide(g.table()[i], base[i], a[i]);
        if s[i] == base[i] && a[j] == 0. {
            continue;
        }
        let allowed: Vec<_> = g.table()[j]
            .iter()
            .copied()
            .filter(|&y| {
                let mut trial = s;
                trial[j] = y as f64;
                pair(g, &trial, i, j)
            })
            .collect();
        s[j] = slide(&allowed, base[j], a[j]);
    }
    s[6] = slide(g.table()[6], base[6], a[6]);
    s
}
// Bound all changes from the track result, including forced partner moves.
fn within(g: Profile, i: usize, x: f64, y: f64) -> bool {
    g.table()[i]
        .iter()
        .filter(|&&v| {
            let n = v as f64;
            if y > x {
                n > x && n <= y
            } else {
                n < x && n >= y
            }
        })
        .count()
        <= cfg::BIKE_CAP as usize
}
fn neighbor(g: Profile, i: usize, x: f64, dir: i8) -> Option<f64> {
    let mut row = g.table()[i].iter().map(|&v| v as f64);
    if dir > 0 {
        row.find(|&v| v > x)
    } else {
        row.rfind(|&v| v < x)
    }
}
fn main_step(g: Profile, base: &Numbers, s: &mut Numbers, i: usize, j: usize, dir: i8) -> bool {
    let Some(next) = neighbor(g, i, s[i], dir) else {
        return false;
    };
    if !within(g, i, base[i], next) {
        return false;
    }
    let mut after = *s;
    after[i] = next;
    let Some(y) = g.table()[j]
        .iter()
        .map(|&v| v as f64)
        .filter(|&v| {
            after[j] = v;
            pair(g, &after, i, j)
        })
        .min_by(|a, b| (a - base[j]).abs().total_cmp(&(b - base[j]).abs()))
    else {
        return false;
    };
    if !within(g, j, base[j], y) {
        return false;
    }
    after[j] = y;
    *s = after;
    true
}
fn bike_adjust(g: Profile, base: Numbers, steps: [i8; 13], balance: bool) -> Numbers {
    let mut s = base;
    for (i, j) in LINKS {
        for _ in 0..steps[i].abs().min(cfg::BIKE_CAP) {
            if !main_step(g, &base, &mut s, i, j, steps[i]) {
                break;
            }
        }
    }
    if balance {
        // Mirror a one-sided Normal change. Never counter a deliberate track bias.
        let changed = [0, 7].map(|b| [b, b + 1, b + 4].into_iter().any(|i| s[i] != base[i]));
        if changed[0] != changed[1] {
            let src = if changed[0] { 0 } else { 7 };
            let dst = 7 - src;
            // Preserve the source priority. If its counterpart is blocked,
            // leave the other end alone, including the linked setting.
            if let Some(k) = [1, 4, 0].into_iter().find(|&k| s[src + k] != base[src + k]) {
                let dir = (s[src + k] - base[src + k]).signum() as i8;
                let i = dst + k;
                let j = i + if k == 4 { 1 } else { 2 };
                let mut trial = s;
                if main_step(g, &base, &mut trial, i, j, dir) && trial[j] == s[j] {
                    s = trial;
                }
            }
        }
    }
    for (i, j) in LINKS {
        // A forced move in the requested direction already counts toward that request.
        let mut target = base[j];
        for _ in 0..steps[j].abs().min(cfg::BIKE_CAP) {
            let Some(v) = neighbor(g, j, target, steps[j]) else {
                break;
            };
            target = v;
            let mut trial = s;
            trial[j] = target;
            if pair(g, &trial, i, j) {
                s = trial
            }
        }
    }
    s
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stamp {
    pub bike: String,
    pub origin: Numbers,
    pub output: Numbers,
    pub steps: [i8; 13],
    pub points: Numbers,
}
impl Stamp {
    pub fn encode(&self) -> String {
        format!(
            "BikeRules1\n{}\n{}\n{}\n{}\n{}\n",
            self.bike,
            self.origin.map(|v| v.to_string()).join(" "),
            self.output.map(|v| v.to_string()).join(" "),
            self.steps.map(|v| v.to_string()).join(" "),
            self.points.map(|v| v.to_string()).join(" ")
        )
    }
    pub fn parse(lines: &mut std::str::Lines<'_>) -> Option<Self> {
        fn vals<T: std::str::FromStr>(l: &str) -> Option<[T; 13]> {
            l.split_whitespace()
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .ok()?
                .try_into()
                .ok()
        }
        let bike = lines.next()?.to_string();
        let stamp = Self {
            bike,
            origin: vals(lines.next()?)?,
            output: vals(lines.next()?)?,
            steps: vals(lines.next()?)?,
            points: vals(lines.next()?)?,
        };
        (valid(&stamp.origin)
            && valid(&stamp.output)
            && cfg::supported(&stamp.bike)
            && stamp.points.iter().all(|x| x.abs() <= 10.)
            && stamp.steps.iter().all(|&x| (-2..=2).contains(&x)))
        .then_some(stamp)
    }
}
struct Source {
    date: Option<std::time::SystemTime>,
    bike: String,
    s: Numbers,
    qualified: bool,
    stamp: Option<Stamp>,
}
fn compute(
    g: Profile,
    name: &str,
    t: Track,
    style: Style,
    sand: bool,
    c: &Conditions,
    source: Option<&Source>,
) -> (Numbers, Numbers, Option<Stamp>) {
    let base = source.map_or_else(|| start(g), |x| x.s);
    let points = cfg::bike_points(name, t, style, sand, c);
    if !cfg::supported(name) {
        return (base, estimate(g, base, points), None);
    }
    let ridden = source.is_some_and(|x| x.qualified);
    let old = source
        .and_then(|x| x.stamp.as_ref())
        .filter(|x| x.bike == name);
    let mut steps = cfg::bike_steps(name, t, style, c, !ridden);
    let mut origin = base;
    let mut scores = points;
    let mut balance = !ridden && steps[1] < 0 && steps[8] < 0;
    if let Some(prev) = old {
        if (points == prev.points && (steps == prev.steps || ridden))
            || (points == [0.; 13] && c.summary(t) == "All auto")
        {
            return (base, base, Some(prev.clone()));
        }
        if !ridden && prev.output == base && fits(g, &prev.origin) {
            origin = prev.origin;
        } else {
            balance = false;
            for i in 0..13 {
                if steps[i].signum() == prev.steps[i].signum() {
                    steps[i] = steps[i].signum() * (steps[i].abs() - prev.steps[i].abs()).max(0)
                }
                if scores[i] == prev.points[i] {
                    scores[i] = 0.
                }
            }
        }
    }
    let track = estimate(g, origin, scores);
    let result = bike_adjust(g, track, steps, balance);
    let stamp = Stamp {
        bike: name.into(),
        origin,
        output: result,
        steps: cfg::bike_steps(name, t, style, c, !ridden),
        points,
    };
    (base, result, Some(stamp))
}

pub(super) fn label_bike(b: &str) -> String {
    b.split('(').next().unwrap_or(b).to_uppercase()
}
pub(super) fn unique(items: &[Item], stem: &str) -> String {
    let mut name = stem.to_owned();
    for n in 2.. {
        if !items.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            break;
        }
        name = format!("{stem} {n}")
    }
    name
}
#[derive(Default)]
pub(super) struct Builder {
    sources: Vec<Source>,
    pub(super) bikes: Vec<String>,
    pub(super) index: usize,
    pub(super) t: Track,
    pub(super) style: Style,
    pub(super) sand: bool,
    pub(super) conditions: [Conditions; 2],
    pub(super) name: String,
    pub(super) auto_name: String,
    pub(super) ridden: bool,
    pub(super) editing: bool,
    pub(super) manual: bool,
}
impl Builder {
    fn class(&self, items: &[Item]) -> Class {
        class(&self.bike())
            .or_else(|| {
                items
                    .iter()
                    .find(|x| x.bike == self.bike())
                    .map(|x| x.class)
            })
            .unwrap_or(Class::C250)
    }
    fn bike(&self) -> String {
        self.bikes[self.index].clone()
    }
    pub(super) fn rename(&mut self, items: &[Item]) {
        let prev = self.auto_name.clone();
        self.auto_name = unique(
            items,
            &format!("{} {}", label_bike(&self.bike()), self.t.name()),
        );
        if self.name == prev {
            self.name = self.auto_name.clone()
        }
    }
    fn c(&self) -> &Conditions {
        &self.conditions[usize::from(self.t == Track::SX)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Independent reference rows transcribed from the supplied track-details specification.
    const SPEC: [&[(u8, &[u8], bool)]; 6] = [
        &[
            (85, &[75, 80, 85], false),
            (90, &[75, 80, 81, 82, 83, 84, 85], false),
            (92, &[75, 80, 81, 82, 83, 84, 85], false),
        ],
        &[
            (60, &[60, 65, 70], false),
            (63, &[70], false),
            (65, &[60, 65, 70], false),
            (70, &[60, 65, 70, 75, 80], false),
            (75, &[65, 70], false),
            (45, &[40], true),
            (50, &[45], true),
            (55, &[55], true),
        ],
        &[
            (70, &[32, 35, 40], false),
            (75, &[30, 32, 35, 40, 45], false),
            (80, &[32, 35, 40, 45], false),
            (85, &[35, 40, 45], false),
        ],
        &[
            (85, &[80, 82, 83, 85, 86, 90], false),
            (90, &[80, 81, 82, 83, 84, 85, 90], false),
            (92, &[81], false),
        ],
        &[
            (55, &[50, 55], false),
            (60, &[50, 55, 60, 65, 70], false),
            (65, &[50, 55, 60, 65, 70, 75], false),
            (70, &[49, 55, 60, 65, 70, 75, 80], false),
        ],
        &[
            (65, &[35, 40, 45], false),
            (70, &[35, 40], false),
            (75, &[35], false),
            (60, &[35], true),
        ],
    ];
    const OIL: &[u8] = &[80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90];
    fn sx(c: Class) -> [&'static [u8]; 13] {
        let mut r: [&[u8]; 13] = [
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
        if c == Class::C450 {
            r[4] = &[90, 100];
            r[12] = &[35, 40, 45, 50, 55, 60, 65, 70, 75, 80]
        }
        r
    }
    fn mx(n: usize, c: Class, a: u8, b: u8) -> bool {
        SPEC[n]
            .iter()
            .any(|&(x, y, small)| (!small || c == Class::C250) && x == a && y.contains(&b))
    }
    #[test]
    fn lists_exactly_match_spec() {
        for c in [Class::C250, Class::C450] {
            let m = Profile(Guide::MX, c);
            assert_eq!(Profile(Guide::SX, c).table(), &sx(c));
            assert_eq!(m.table()[6], OIL);
            for (n, (i, j)) in LINKS.into_iter().enumerate() {
                let mut mains = vec![];
                let mut partners = vec![];
                for &(x, ys, small) in SPEC[n] {
                    if small && c == Class::C450 {
                        continue;
                    }
                    mains.push(x);
                    partners.extend_from_slice(ys)
                }
                mains.sort();
                partners.sort();
                partners.dedup();
                assert_eq!(m.table()[i], mains);
                assert_eq!(m.table()[j], partners);
                for &x in &mains {
                    for &y in &partners {
                        let mut s = start(m);
                        s[i] = x as f64;
                        s[j] = y as f64;
                        assert_eq!(pair(m, &s, i, j), mx(n, c, x, y))
                    }
                }
            }
            for i in 0..13 {
                let mut union = [m.table()[i], sx(c)[i]].concat();
                union.sort();
                union.dedup();
                assert_eq!(Profile(Guide::Hybrid, c).table()[i], union)
            }
        }
    }
    #[test]
    fn random_100k_per_bike_guide() {
        let mut seed = 0x492df8881u64;
        let mut pick = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        for (_, bike, _) in tune::STARTERS {
            let c = class(bike).unwrap();
            let sx = sx(c);
            for t in GUIDES {
                let g = Profile(t.guide(), c);
                let mut co = Conditions::auto(t);
                let start = start(g);
                let mut base = start;
                assert_eq!(
                    estimate(g, base, cfg::points(t, Style::Practice, false, &co)),
                    base
                );
                for trial in 0..100000 {
                    if trial % 4 == 0 {
                        base = start
                    }
                    for (i, (_, opts)) in conditions::rows(t).iter().enumerate().skip(1) {
                        co.v[i] = pick(opts.len() + 1)
                    }
                    let style = STYLES[pick(4)];
                    let sand = pick(2) > 0;
                    let scores = cfg::bike_points(bike, t, style, sand, &co);
                    assert!(scores.iter().all(|v| v.abs() <= 10.));
                    let track = estimate(g, base, scores);
                    let steps = cfg::bike_steps(bike, t, style, &co, trial % 3 != 1);
                    let after = bike_adjust(g, track, steps, steps[1] < 0 && steps[8] < 0);
                    for i in 0..13 {
                        assert!(within(g, i, track[i], after[i]))
                    }
                    assert!(check(g, &base, &after));
                    for (n, (i, j)) in LINKS.into_iter().enumerate() {
                        let a = after[i] as u8;
                        let b = after[j] as u8;
                        let linked = mx(n, c, a, b);
                        let inside = sx[i].contains(&a) && sx[j].contains(&b);
                        match t {
                            Track::MX => {
                                assert!(linked);
                                if i == 11 && a == 75 {
                                    assert_eq!(b, 35)
                                }
                                if i == 7 && a == 92 {
                                    assert_eq!(b, 81)
                                }
                                if i == 1 && a == 63 {
                                    assert_eq!(b, 70)
                                }
                            }
                            Track::SX => assert!(inside),
                            _ => assert!(
                                linked || inside || (after[i] == base[i] && after[j] == base[j])
                            ),
                        }
                    }
                    base = after;
                }
                println!("{bike} {t:?} 100000 passed");
            }
        }
    }
    #[test]
    fn firmness_neutral_saturation_and_fractions() {
        for c in [Class::C250, Class::C450] {
            for t in GUIDES {
                let g = Profile(t.guide(), c);
                let base = start(g);
                let mut co = Conditions::auto(t);
                let firm = if t == Track::SX { 13 } else { 16 };
                let mut build = |x| {
                    co.v[firm] = x;
                    estimate(g, base, cfg::points(t, Style::Practice, false, &co))
                };
                assert_eq!(build(3), base);
                let plush = build(1);
                let firm = build(5);
                for i in [0, 1, 4, 7, 8, 11] {
                    assert!(plush[i] < firm[i], "{g:?} {i}")
                }
                for (i, row) in g.table().iter().enumerate() {
                    assert_eq!(slide(row, base[i], 10.), *row.last().unwrap() as f64);
                    assert_eq!(slide(row, base[i], -10.), row[0] as f64);
                }
            }
        }
        assert_eq!(slide(&[35, 40, 45], 40., -5.), 35.);
        assert_eq!(slide(&[35, 40, 45], 40., 5.), 45.);
        let mut c = Conditions::auto(Track::SX);
        c.v[3] = 5;
        c.v[10] = 3;
        assert_eq!(cfg::points(Track::SX, Style::Practice, false, &c)[9], -7.5);
        c.v[3] = 1;
        assert_eq!(cfg::points(Track::SX, Style::Practice, false, &c), [0.; 13]);
    }
    #[test]
    fn broken_pairs_cannot_save() {
        for g in [Guide::Hybrid, Guide::MX, Guide::SX] {
            let p = Profile(g, Class::C450);
            let s = start(p);
            let mut d = Draft::new(Item::new(
                "bad",
                "fc450(2017)".into(),
                p.1,
                match g {
                    Guide::Hybrid => Track::Hybrid,
                    Guide::SX => Track::SX,
                    _ => Track::MX,
                },
                s,
            ));
            d.built_from = Some(s);
            d.item.s[11] = 75.;
            d.item.s[12] = 40.;
            assert!(d.warning().is_some());
            assert_eq!(
                d.save(&std::env::temp_dir()).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput
            );
        }
    }
    const FC: &str = "fc450(2017)";
    const KTM: &str = "250sxf(2018)";
    const RM: &str = "rm125";
    fn rules(b: &str, t: Track, style: Style, opts: &[(usize, usize)], normal: bool) -> [i8; 13] {
        let mut c = Conditions::auto(t);
        for &(i, v) in opts {
            c.v[i] = v
        }
        cfg::bike_steps(b, t, style, &c, normal)
    }
    #[test]
    fn fc450_landing_braking_acceleration_charge_and_cap() {
        let r = |a: &[(usize, usize)]| rules(FC, Track::MX, Style::Practice, a, true);
        assert_eq!(r(&[]), [0; 13]);
        for v in [3, 4] {
            assert_eq!(r(&[(3, v)])[8], 1)
        }
        for v in [4, 5] {
            assert_eq!(r(&[(6, v)])[1], 1);
            assert_eq!(r(&[(7, v)])[8], 1)
        }
        assert_eq!(r(&[(5, 4), (3, 4)])[8], 1);
        assert_eq!(r(&[(15, 4)]), [0; 13]);
        assert_eq!(rules(FC, Track::MX, Style::Charge, &[], false)[8], 1);
        assert_eq!(
            rules(FC, Track::MX, Style::Charge, &[(3, 4), (7, 5)], true)[8],
            2
        );
        assert_eq!(rules(FC, Track::SX, Style::Practice, &[(8, 3)], true)[8], 1);
    }
    #[test]
    fn medium_bike_overrides() {
        let r = |a: &[(usize, usize)]| rules(KTM, Track::MX, Style::Practice, a, true);
        let normal = r(&[]);
        assert_eq!((normal[1], normal[8]), (-1, -1));
        for pair in [(3, 3), (3, 4), (5, 4)] {
            assert_eq!(r(&[pair]), [0; 13])
        }
        let charge = rules(KTM, Track::MX, Style::Charge, &[], true);
        assert_eq!((charge[1], charge[8]), (-1, 0));
        for n in 3..=5 {
            let a = r(&[(1, n)]);
            assert_eq!((a[2], a[9]), (-1, -1))
        }
        assert_eq!(
            rules(KTM, Track::SX, Style::Practice, &[(7, 4)], true),
            [0; 13]
        )
    }
    #[test]
    fn light_bike_overrides() {
        let r = |a: &[(usize, usize)]| rules(RM, Track::MX, Style::Practice, a, true);
        assert_eq!(r(&[]), [0, -2, 0, -1, -1, 0, 0, 0, -1, 0, -1, -1, 0]);
        for pair in [(3, 3), (3, 4), (5, 4)] {
            let a = r(&[pair]);
            assert_eq!((a[4], a[11], a[1], a[8]), (0, 0, -2, -1));
        }
        for v in 2..=5 {
            let mut c = Conditions::auto(Track::MX);
            c.v[6] = v;
            assert_eq!(
                cfg::bike_points(RM, Track::MX, Style::Practice, false, &c)[1],
                0.
            );
            assert_eq!(r(&[(6, v)])[2], -1);
        }
        for v in 3..=5 {
            let a = r(&[(1, v)]);
            assert_eq!((a[0], a[7]), (-1, -1))
        }
        for v in [3, 4] {
            let a = r(&[(9, v)]);
            assert_eq!((a[3], a[10]), (0, 0))
        }
        for v in [4, 5] {
            let a = rules(RM, Track::SX, Style::Practice, &[(3, v)], true);
            assert_eq!((a[3], a[10]), (0, 0))
        }
        for pair in [(2, 4), (2, 5), (15, 4)] {
            assert_eq!(r(&[pair])[8], 0)
        }
        assert_eq!(rules(RM, Track::SX, Style::Practice, &[(9, 4)], true)[8], 0);
        assert_eq!(
            rules(RM, Track::MX, Style::Practice, &[(6, 4)], false)[2],
            -1
        )
    }
    #[test]
    fn balance_limits_repeat_and_other_bikes() {
        let p = Profile(Guide::MX, Class::C250);
        let mut base = cfg::MX;
        base[8] = 55.;
        base[10] = 55.;
        let a = rules(KTM, Track::MX, Style::Practice, &[], true);
        let out = bike_adjust(p, base, a, true);
        assert_eq!(out[1], 60.);
        assert_eq!(out, bike_adjust(p, base, a, false));
        assert_eq!(bike_adjust(p, base, a, false)[7], 90.);
        let mut c = Conditions::auto(Track::MX);
        c.v[6] = 4;
        c.v[3] = 4;
        assert_eq!(
            compute(p, "other", Track::MX, Style::Charge, true, &c, None).1,
            estimate(p, cfg::MX, cfg::points(Track::MX, Style::Charge, true, &c))
        );
        for name in [FC, KTM, RM] {
            for t in GUIDES {
                let p = Profile(t.guide(), class(name).unwrap());
                let (_, s, stamp) = compute(p, name, t, Style::Charge, true, &c, None);
                let src = Source {
                    date: None,
                    bike: name.into(),
                    s,
                    qualified: false,
                    stamp,
                };
                assert_eq!(
                    compute(p, name, t, Style::Charge, true, &c, Some(&src)).1,
                    s
                );
                let src = Source {
                    qualified: true,
                    stamp: None,
                    ..src
                };
                assert_eq!(
                    compute(
                        p,
                        name,
                        t,
                        Style::Practice,
                        false,
                        &Conditions::auto(t),
                        Some(&src)
                    )
                    .1,
                    s
                )
            }
        }
    }
    #[test]
    fn balance_mirrors_only_the_same_control_and_never_moves_its_partner() {
        let p = Profile(Guide::MX, Class::C250);
        for (src, dst) in [(0, 7), (7, 0)] {
            for k in [0, 1, 4] {
                let mut base = cfg::MX;
                base[1] = 65.;
                base[8] = 65.;
                base[4] = 75.;
                base[11] = 70.;
                let mut steps = [0; 13];
                steps[src + k] = -1;
                let mut expected = bike_adjust(p, base, steps, false);
                expected[dst + k] = neighbor(p, dst + k, base[dst + k], -1).unwrap();
                assert_eq!(bike_adjust(p, base, steps, true), expected);
            }
        }
        let mut base = cfg::MX;
        base[10] = 60.; // Shock LSC 55 would require LSR 55 as well.
        let mut steps = [0; 13];
        steps[1] = -1;
        assert_eq!(
            bike_adjust(p, base, steps, true),
            bike_adjust(p, base, steps, false)
        );
        base[10] = 70.; // A three-step partner move is also blocked.
        assert_eq!(
            bike_adjust(p, base, steps, true),
            bike_adjust(p, base, steps, false)
        );
        base[4] = 75.;
        base[11] = 60.;
        steps = [0; 13];
        steps[4] = -1;
        assert_eq!(
            bike_adjust(p, base, steps, true),
            bike_adjust(p, base, steps, false)
        );
    }
    #[test]
    fn practice_hardpack_balance_regression_all_bikes() {
        let expected: [[u8; 13]; 12] = [
            [90, 63, 75, 70, 70, 35, 80, 90, 60, 90, 70, 75, 35],
            [90, 60, 75, 70, 70, 35, 80, 90, 60, 90, 70, 75, 35],
            [90, 60, 75, 65, 70, 35, 80, 90, 60, 90, 65, 70, 35],
            [92, 75, 85, 60, 100, 45, 85, 85, 70, 89, 88, 50, 80],
            [92, 72, 85, 60, 100, 45, 85, 85, 70, 89, 88, 50, 65],
            [92, 70, 85, 60, 90, 45, 85, 85, 70, 89, 85, 45, 65],
            [90, 70, 75, 70, 80, 35, 86, 90, 70, 90, 70, 75, 35],
            [90, 70, 75, 70, 80, 35, 86, 90, 65, 90, 70, 75, 35],
            [90, 63, 75, 70, 80, 35, 86, 90, 60, 90, 65, 75, 35],
            [92, 70, 75, 70, 70, 35, 80, 90, 60, 83, 70, 75, 35],
            [92, 63, 75, 70, 70, 35, 80, 90, 60, 82, 70, 75, 35],
            [90, 60, 75, 65, 70, 35, 80, 85, 60, 83, 65, 70, 35],
        ];
        for scenario in 0..4 {
            let t = if scenario == 1 {
                Track::Hybrid
            } else {
                Track::MX
            };
            let mut c = Conditions::auto(t);
            match scenario {
                2 => c.v[3] = 4,
                3 => {
                    c.v[1] = 4;
                    c.v[6] = 4
                }
                _ => {}
            }
            for (n, name) in [FC, KTM, RM].into_iter().enumerate() {
                let g = Profile(t.guide(), class(name).unwrap());
                let (_, actual, _) = compute(g, name, t, Style::Practice, false, &c, None);
                assert_eq!(
                    actual,
                    expected[3 * scenario + n].map(f64::from),
                    "{scenario} {name}"
                );
            }
        }
    }
    #[test]
    fn real_fc450_examples() {
        let Some(first) = std::env::var_os("MX_TEST_RIDE") else {
            return;
        };
        let root = Path::new(&first).parent().unwrap().parent().unwrap();
        let mut lib = Library {
            root: root.into(),
            dir: root.join("setups"),
            game: PathBuf::new(),
            builder: Default::default(),
            track_id: 13,
            track_type: Track::MX,
            page: Page::Home,
            items: vec![],
            offset: 0,
            draft: None,
            bikes: vec![],
            message: String::new(),
            from_result: false,
        };
        lib.build_new();
        lib.builder.index = lib
            .builder
            .bikes
            .iter()
            .position(|b| b == "fc450(2017)")
            .unwrap();
        for t in [Track::MX, Track::Hybrid] {
            for (v, sand) in [(0, false), (1, false), (5, false), (0, true)] {
                lib.builder.t = t;
                lib.builder.sand = sand;
                let c = &mut lib.builder.conditions[0];
                *c = Conditions::auto(t);
                c.v[16] = v;
                if sand {
                    c.v[3] = 4;
                }
                let (base, s) = lib.preview_numbers();
                assert!(check(Profile(t.guide(), Class::C450), &base, &s));
                println!("FC450 {t:?} {v} {sand} {:?}", s.map(|x| x as u8));
            }
        }
        for scenario in 0..4 {
            let t = if scenario == 1 {
                Track::Hybrid
            } else {
                Track::MX
            };
            let mut c = Conditions::auto(t);
            if scenario == 2 {
                c.v[3] = 4
            }
            if scenario == 3 {
                c.v[1] = 4;
                c.v[6] = 4
            }
            lib.builder.conditions[0] = c;
            lib.builder.t = t;
            lib.builder.sand = false;
            let mut prev = [101.; 13];
            for name in [FC, KTM, RM] {
                lib.builder.index = lib.builder.bikes.iter().position(|x| x == name).unwrap();
                let (base, s) = lib.preview_numbers();
                assert!(check(Profile(t.guide(), class(name).unwrap()), &base, &s));
                println!("SIDE {scenario} {name} {:?}", s.map(|x| x as u8));
                for i in [1, 4, 8, 11] {
                    assert!(s[i] <= prev[i], "{scenario} {name} {i}")
                }
                prev = s;
            }
        }
    }
}
impl Library {
    pub fn build_new(&mut self) {
        let mut bikes: Vec<String> = tune::STARTERS.iter().map(|x| x.1.into()).collect();
        self.items = self.presets();
        bikes.extend(self.items.iter().map(|p| p.bike.clone()));
        bikes.extend(self.games().into_iter().map(|p| p.bike));
        bikes.extend(
            rides(&self.root)
                .iter()
                .map(|(_, r)| bike(&r.bike))
                .filter(|x| clean(x)),
        );
        bikes.sort();
        bikes.dedup();
        let mut sources: Vec<_> = self
            .items
            .iter()
            .filter_map(|p| {
                Some(Source {
                    date: p.path.as_ref()?.metadata().ok()?.modified().ok(),
                    bike: p.bike.clone(),
                    s: p.s,
                    qualified: false,
                    stamp: p.stamp.clone(),
                })
            })
            .collect();
        for (p, r) in rides(&self.root) {
            let Some(s) = r.settings else { continue };
            let name = bike(&r.bike);
            let qualified = cfg::supported(&name) && analyze(&r).seconds >= cfg::QUALIFIED_SECONDS;
            let stamp = self
                .items
                .iter()
                .find(|x| x.bike == name && x.s == s && x.stamp.is_some())
                .and_then(|x| x.stamp.clone());
            sources.push(Source {
                date: p.metadata().ok().and_then(|x| x.modified().ok()),
                bike: name,
                s,
                qualified,
                stamp,
            })
        }
        sources.sort_by_key(|x| std::cmp::Reverse((x.qualified, x.date)));
        self.builder = Builder {
            sources,
            bikes,
            conditions: [
                Conditions::selected(&self.root, Track::MX, self.track_id),
                Conditions::selected(&self.root, Track::SX, self.track_id),
            ],
            t: if self.track_type == Track::Sand {
                Track::MX
            } else {
                self.track_type
            },
            sand: self.track_type == Track::Sand
                || self.track_type == Track::SX
                    && Conditions::selected(&self.root, Track::SX, self.track_id).v[0] == 3,
            ..Default::default()
        };
        self.builder.rename(&self.items);
        self.page = Page::Build;
        self.from_result = false;
    }
    pub(super) fn generate(&mut self, manual: bool) {
        let (base, out, stamp) = self.calculation();
        let b = &mut self.builder;
        let bike_name = b.bike();
        let cl = b.class(&self.items);
        let s = if manual { base } else { out };
        let history = rides(&self.root);
        b.ridden = history.iter().any(|(_, r)| {
            bike(&r.bike) == bike_name && r.settings == Some(s) && !r.points.is_empty()
        });
        b.editing = manual;
        b.manual = manual;
        self.draft = Some(Draft::new(Item::new(&b.name, bike_name, cl, b.t, s)));
        if !manual {
            self.draft.as_mut().unwrap().item.stamp = stamp;
            self.draft.as_mut().unwrap().built_from = Some(base)
        }
        self.page = if manual { Page::Edit } else { Page::Built };
    }
    pub(super) fn build_ui(&mut self, ui: &mut Ui) {
        let b = &mut self.builder;
        title(ui, "Build a setup");
        let dir = row(ui, 118., "Bike", &label_bike(&b.bike()), true);
        b.index = cycle(b.index, dir, b.bikes.len());
        let d = row(ui, 154., "Guide", b.t.name(), true);
        if d != 0 {
            b.t = GUIDES[cycle(GUIDES.iter().position(|x| *x == b.t).unwrap_or(1), d, 3)]
        }
        if dir != 0 || d != 0 {
            b.rename(&self.items)
        }
              let d = row(ui, 190., "Riding", b.style.name(), true);
        let style_idx = match b.style {
            Style::A => 0,
            Style::B => 1,
            Style::C => 2,
            Style::D => 3,
        };
        let new_idx = cycle(style_idx, d, 4);
        b.style = STYLES[new_idx];
        if row(
            ui,
            226.,
            "Surface",
            if b.sand { "Sand" } else { "Hardpack" },
            true,
        ) != 0
        {
            b.sand = !b.sand
        }
        if row(ui, 262., "Track details", &b.c().summary(b.t), false) != 0 {
            self.page = Page::BuildTrack
        }
        field(ui, 298., "Name", &mut b.name);
        let ok = clean(&b.name);
        let (base, out) = self.preview_numbers();
        let n = (0..13).filter(|&i| out[i] != base[i]).count();
        let y = if ok { 462. } else { 424. };
        center(
            ui,
            y,
            15.,
            LABEL,
            &format!(
                "Changes {n} {}  ›",
                if n == 1 { "number" } else { "numbers" }
            ),
        );
        if hit(ui, rect(24., y - 17., 372., 34.)) {
            self.page = Page::Changes
        }
        if !ok {
            missing(ui, "Type a name first")
        }
        let action = footer(ui, "Set numbers myself", "Build it", ok);
        if action != 0 {
            if ok {
                self.generate(action < 0)
            } else {
                focus_name(ui)
            }
        }
    }
    fn calculation(&self) -> (Numbers, Numbers, Option<Stamp>) {
        let b = &self.builder;
        let g = Profile(b.t.guide(), b.class(&self.items));
        let name = b.bike();
        let source = b.sources.iter().find(|x| x.bike == name && fits(g, &x.s));
        compute(g, &name, b.t, b.style, b.sand, b.c(), source)
    }
    pub(super) fn preview_numbers(&self) -> (Numbers, Numbers) {
        let (base, s, _) = self.calculation();
        (base, s)
    }
    pub(super) fn build_track(&mut self, ui: &mut Ui) {
        let b = &mut self.builder;
        title(ui, &format!("{} track details", conditions::family(b.t)));
        let c = &mut b.conditions[usize::from(b.t == Track::SX)];
        track_rows(ui, b.t, c, "build-track");
        match footer(ui, "Reset", "Done", true) {
            -1 => *c = Conditions::auto(b.t),
            1 => self.page = Page::Build,
            _ => {}
        }
    }
}
