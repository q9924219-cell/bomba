use super::conditions::{Conditions, Update};
use super::*;
use std::io::{Read, Seek, SeekFrom};
#[derive(Debug, Clone, Copy, Eq, PartialEq, Default)]
pub enum Track {
    SX,
    #[default]
    MX,
    Sand,
    Hybrid, // persisted ID 3, preserving existing Sand (2)
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Default)]
pub enum Style {
    #[default]
    Practice,
    Qualifying,
    Consistent,
    Charge,
}
pub const TRACKS: [Track; 4] = [Track::SX, Track::MX, Track::Hybrid, Track::Sand];
pub const STYLES: [Style; 4] = [
    Style::Practice,
    Style::Qualifying,
    Style::Consistent,
    Style::Charge,
];
impl Track {
    pub fn name(self) -> &'static str {
        ["SX", "MX", "Sand", "Hybrid"][self as usize]
    }
    pub fn guide(self) -> Guide {
        match self {
            Self::SX => Guide::SX,
            Self::Hybrid => Guide::Hybrid,
            _ => Guide::MX,
        }
    }
    pub fn profile(self, class: Class, settings: &[f64; 13]) -> Profile {
        let p = Profile(self.guide(), class);
        if self == Self::Sand && p.matches(settings) < 13 {
            Profile(Guide::Hybrid, class)
        } else {
            p
        }
    }
    fn surface(self) -> Track {
        if self == Self::Hybrid {
            Self::MX
        } else {
            self
        }
    }
}
impl Style {
    pub fn name(self) -> &'static str {
        ["Practice", "Qualifying", "Race consistent", "Race charge"][self as usize]
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Default)]
pub struct Choice(pub Track, pub Style);
impl Choice {
    pub fn title(self) -> String {
        format!("{} / {}", self.0.name(), self.1.name())
    }
    pub fn stem(self) -> String {
        format!(
            "{}_{}",
            self.0.name().to_lowercase(),
            ["practice", "qualifying", "consistent", "charge"][self.1 as usize]
        )
    }
    pub fn load(dir: &Path, id: i32) -> Self {
        let d = dir.join("rides");
        let t = fs::read_to_string(d.join(format!("surface-{id}.txt"))).unwrap_or_default();
        let r = fs::read_to_string(d.join("last-style.txt")).unwrap_or_default();
        Self(
            TRACKS
                .into_iter()
                .find(|a| a.name() == t.trim())
                .unwrap_or_default(),
            STYLES
                .into_iter()
                .find(|a| a.name() == r.trim())
                .unwrap_or_default(),
        )
    }
    pub fn remember(self, dir: &Path, id: i32) -> std::io::Result<()> {
        let d = dir.join("rides");
        fs::create_dir_all(&d)?;
        fs::write(d.join(format!("surface-{id}.txt")), self.0.name())?;
        fs::write(d.join("last-style.txt"), self.1.name())
    }
    // Optional trailer after the counted MXR2 samples. Last correction wins.
    pub fn tag(self, path: &Path) -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().append(true).open(path)?;
        f.write_all(&[b'M', b'X', b'C', 1, self.0 as u8, self.1 as u8])
    }
    pub fn read(path: &Path) -> Option<Self> {
        let mut f = fs::File::open(path).ok()?;
        let mut b = [0; 6];
        f.seek(SeekFrom::End(-6)).ok()?;
        f.read_exact(&mut b).ok()?;
        if &b[..4] != b"MXC\x01" {
            return None;
        }
        Some(Self(
            *TRACKS.iter().find(|&&t| t as u8 == b[4])?,
            *STYLES.get(b[5] as usize)?,
        ))
    }
}
#[derive(Clone, Copy, Default)]
struct Evidence {
    count: usize,
    severity: f64,
    fast: usize,
    thirds: u8,
    hard: usize,
}
impl Evidence {
    fn add(&mut self, points: &[crate::ride::Point], i: usize, e: usize, sev: f64, hard: bool) {
        self.count += 1;
        self.severity += sev;
        self.hard += hard as usize;
        self.fast += (compression(points, i, e) >= FAST_COMPRESSION[e]) as usize;
        self.thirds |= 1 << ((i * 3 / points.len().max(1)).min(2));
    }
    #[cfg(test)]
    fn priority(self, c: Choice, k: usize, secs: f64) -> f64 {
        self.weighted(c, k, secs, 1.)
    }
    fn weighted(self, c: Choice, k: usize, secs: f64, modifier: f64) -> f64 {
        self.severity * 60. / secs.max(1.)
            * (self.multiplier(c, k) * modifier).clamp(PRIORITY_MIN, PRIORITY_MAX)
    }
    fn multiplier(self, c: Choice, k: usize) -> f64 {
        let denom = self.count.max(1) as f64;
        let extra = match c.1 {
            Style::Practice => 0.,
            Style::Qualifying => FAST_BONUS * self.fast as f64 / denom,
            Style::Consistent => SPREAD_BONUS * self.thirds.count_ones() as f64 / 3.,
            Style::Charge => IMPACT_BONUS * self.hard as f64 / denom,
        };
        TRACK_WEIGHTS[c.0.surface() as usize][k] * STYLE_WEIGHTS[c.1 as usize][k] * (1. + extra)
    }
}
#[derive(Default, Clone, Copy)]
struct Motion {
    shallow: [usize; 2], // packing and bounce
    quiet: usize,
    quiet_fast: usize,
    kicks: usize,
}
fn compression(p: &[crate::ride::Point], i: usize, e: usize) -> f64 {
    let Some(end) = p.get(i) else { return 0. };
    let mut rate = 0f64;
    for j in (1..=i).rev() {
        let b = p[j];
        if b.epoch != end.epoch || end.tick - b.tick > 16 {
            break;
        }
        let mut k = j - 1;
        while k > 0 && p[k].epoch == end.epoch && b.tick - p[k].tick < 3 {
            k -= 1
        }
        let a = p[k];
        if a.epoch != end.epoch {
            break;
        }
        let dt = b.tick - a.tick;
        if (3..=5).contains(&dt) {
            rate = rate.max((b.raw[e] - a.raw[e]) * crate::ride::HZ / dt as f64);
        }
        if p[j].tick - p[j - 1].tick > 5 {
            break;
        }
    }
    rate
}
fn peak_at(p: &[crate::ride::Point], i: usize, e: usize) -> usize {
    let Some(first) = p.get(i) else { return i };
    (i..p.len())
        .take_while(|&j| p[j].epoch == first.epoch && p[j].tick - first.tick <= 24)
        .max_by(|&a, &b| p[a].raw[e].total_cmp(&p[b].raw[e]))
        .unwrap_or(i)
}
// A kick needs a distinct bump, rapid extension and a second compression
// while still grounded. Do not count the landing window twice.
fn kicks(p: &[crate::ride::Point], r: &Report, e: usize) -> Vec<usize> {
    let mut out = vec![];
    for i in 1..p.len().saturating_sub(1) {
        let z = p[i];
        if z.raw[e] < 0.4
            || z.raw[e] <= p[i - 1].raw[e]
            || z.raw[e] < p[i + 1].raw[e]
            || out
                .last()
                .is_some_and(|&j: &usize| p[j].epoch == z.epoch && z.tick - p[j].tick <= 64)
        {
            continue;
        }
        if !p[..i]
            .iter()
            .rev()
            .take_while(|x| x.epoch == z.epoch && z.tick - x.tick <= 16)
            .any(|x| z.raw[e] - x.raw[e] >= BUMP_RISE)
        {
            continue;
        }
        if r.landings.iter().any(|l| {
            p.get(l.index)
                .is_some_and(|x| x.epoch == z.epoch && (0..=64).contains(&(z.tick - x.tick)))
        }) {
            continue;
        }
        let mut low = z.raw[e];
        for x in p[i + 1..].iter().take_while(|x| {
            x.epoch == z.epoch && x.tick - z.tick <= 32 && x.raw[0].max(x.raw[1]) >= 0.045
        }) {
            low = low.min(x.raw[e]);
            if z.raw[e] - low > BOUNCE && x.raw[e] - low > BOUNCE && low < 0.15 {
                out.push(i);
                break;
            }
        }
    }
    out
}
#[derive(Clone)]
struct Run {
    conditions: Conditions,
    choice: Choice,
    s: Settings,
    secs: f64,
    land: usize,
    p95: [f64; 2],
    bottom: [bool; 2],
    motion: [Motion; 2],
    issues: [[Evidence; 8]; 2],
    cost: f64,
}
impl Run {
    fn measure(ride: &Ride, r: &Report, choice: Choice, conditions: Conditions) -> Option<Self> {
        let s = ride.settings?;
        if r.seconds <= 0. || ride.track < 0 || ride.model < 0 {
            return None;
        }
        let p = &ride.points;
        let mut motion = [Motion::default(); 2];
        let mut issues = [[Evidence::default(); 8]; 2];
        let mut bottom = [false; 2];
        for e in 0..2 {
            let a = &mut issues[e];

            let m = &mut motion[e];
            for h in r.hits.iter().filter(|h| h.end == e) {
                bottom[e] = true;
                if !significant(h) {
                    continue;
                }
                let k = match h.kind {
                    Kind::Landing => 0,
                    Kind::Bump => 1,
                    Kind::Sustained => 2,
                };
                if let Some(x) = p.get(h.first) {
                    let other = 1 - e;
                    let j = peak_at(p, h.first, other);
                    let prior = p[..h.first]
                        .iter()
                        .rev()
                        .take_while(|y| y.epoch == x.epoch && x.tick - y.tick <= 16);
                    if p[j].raw[other] < QUIET_END
                        && prior.into_iter().all(|y| y.raw[other] < QUIET_END)
                    {
                        m.quiet += 1;
                        m.quiet_fast +=
                            (compression(p, j, other) >= FAST_COMPRESSION[other]) as usize;
                    }
                }
                let impact = k == 0
                    && r.landings
                        .iter()
                        .any(|l| l.index.abs_diff(h.first) < 40 && l.impact >= HARD_SPEED);
                a[k].add(
                    p,
                    h.first,
                    e,
                    weight(h) + if impact { 1. } else { 0. },
                    impact || h.peak >= 1.03 || h.ticks >= 40,
                );
            }
            for n in 0..r.packing[e].max(r.packing_at[e].len()) {
                let i = r.packing_at[e].get(n).copied().unwrap_or(0);
                m.shallow[0] += p.get(i).is_some_and(|x| x.raw[e] < DEEP_REBOUND) as usize;
                a[3].add(p, i, e, 1., false)
            }
            for l in &r.landings {
                if l.bounce[e] > BOUNCE {
                    m.shallow[1] += (l.travel[e] < DEEP_REBOUND) as usize;
                    a[4].add(
                        p,
                        peak_at(p, l.index, e),
                        e,
                        1. + l.bounce[e],
                        l.impact >= HARD_SPEED,
                    )
                }
            }
            for i in kicks(p, r, e) {
                m.kicks += 1;
                m.shallow[1] += (p[i].raw[e] < DEEP_REBOUND) as usize;
                a[4].add(p, i, e, 1., false)
            }
            if e == 0 {
                for (n, &v) in r.dive.iter().enumerate() {
                    let i = r.dive_at.get(n).copied().unwrap_or(0);
                    if v >= DIVE {
                        a[5].add(p, peak_at(p, i, e), e, 1. + v, false)
                    }
                }
            }
            if !bottom[e]
                && r.peak[e] < SOFT_PEAK
                && r.landings.len() >= SOFT_LANDINGS
                && r.landings.iter().filter(|l| l.impact >= HARD_SPEED).count() >= HARD_COUNT
            {
                for l in r.landings.iter().filter(|l| l.impact >= HARD_SPEED) {
                    a[6].add(p, peak_at(p, l.index, e), e, 1., true)
                }
            }
            let mut start = None;
            for (i, x) in p.iter().enumerate() {
                if x.raw[e] < DEEP_LIMIT[choice.0.surface() as usize] {
                    start = None;
                    continue;
                }
                let j = *start.get_or_insert(i);
                if x.epoch != p[j].epoch {
                    start = Some(i);
                    continue;
                }
                if x.tick - p[j].tick >= DEEP_TICKS
                    && (i + 1 == p.len()
                        || p[i + 1].epoch != x.epoch
                        || p[i + 1].raw[e] < DEEP_LIMIT[choice.0.surface() as usize])
                {
                    a[7].add(p, j, e, (x.tick - p[j].tick) as f64 / 64., true)
                }
            }
        }
        let mut cost = 0.;
        for (end, a) in issues.into_iter().enumerate() {
            for (k, x) in a.iter().enumerate() {
                if k == 6
                    || (k == 0 && x.count < 2)
                    || (choice.1 == Style::Qualifying && x.count == 1)
                {
                    continue;
                }
                if k == 7 && a[2].count > 0 {
                    continue;
                }
                cost += x.weighted(
                    choice,
                    k,
                    r.seconds,
                    conditions.factor(choice.0, end, k, r.p95),
                )
            }
        }
        Some(Self {
            conditions,
            choice,
            s,
            secs: r.seconds,
            land: r.landings.len(),
            p95: r.p95,
            bottom,
            issues,
            motion,
            cost,
        })
    }
    fn eligible(&self, end: usize, k: usize) -> bool {
        let a = self.issues[end];
        let n = a[k].count;
        match k {
            0..=2 if n > 0 && many(self, end) => true,
            0 => {
                self.land >= MIN_LANDINGS
                    && n >= MIN_LANDING_HITS
                    && n as f64 >= self.land as f64 * LANDING_FRACTION
            }
            4 => {
                self.land >= MIN_LANDINGS
                    && n >= MIN_BOUNCES
                    && n as f64 >= self.land as f64 * BOUNCE_FRACTION
                    || (self.motion[end].kicks >= MIN_EVENTS
                        && self.motion[end].kicks as f64 * 60. / self.secs >= MIN_RATE)
            }
            6 => n > 0,
            _ => n >= MIN_EVENTS && n as f64 * 60. / self.secs >= MIN_RATE,
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Details {
    pub falls: u32,
    pub update: Option<Update>,
    pub mismatch: Option<Guide>,
    pub bike: String,
    pub full: bool,
    pub progress: String,
    pub reason: String,
    pub same: String,
    pub verdict: String,
    pub revert: bool,
    pub wait: bool,
}
#[derive(Default)]
struct Trial {
    bad: Vec<(Settings, Settings)>,
    anchor: Option<Settings>,
    back: Option<Settings>,
    wait: bool,
    better: bool,
    single: bool,
    proven: Option<usize>,
    failed: Vec<(Settings, usize, f64)>,
}
impl Trial {
    fn history(runs: &[Run], c: Choice) -> Self {
        let mut t = Trial::default();
        let mut baseline = Vec::new();
        let mut test = Vec::new();
        let mut candidate = None;
        for x in runs.iter().filter(|x| {
            x.choice.0.surface() == c.0.surface() && x.choice.1 == c.1 && x.secs >= MIN_SECONDS
        }) {
            let origin = *t.anchor.get_or_insert(x.s);
            if origin == x.s {
                baseline.push(x.cost);
                test.clear();
                candidate = None;
                t.back = None;
                t.wait = false;
                t.single = t.bad.iter().any(|(a, _)| *a == origin);
                continue;
            }
            if candidate != Some(x.s) {
                test.clear();
                candidate = Some(x.s);
                t.better = false;
                t.proven = None;
                t.back = None;
                t.wait = true
            }
            test.push(x.cost);
            if baseline.len() < TYPE_RIDES {
                if test.len() >= TYPE_RIDES {
                    t.anchor = candidate;
                    baseline = std::mem::take(&mut test);
                    candidate = None;
                    t.wait = false;
                }
                continue;
            }
            if test.len() < TYPE_RIDES {
                continue;
            }
            let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            let before = avg(&baseline);
            let delta = avg(&test) - before;
            let threshold = MIN_DELTA.max(before * REL_DELTA);
            t.wait = delta.abs() < threshold;
            if delta >= threshold || t.bad.contains(&(origin, x.s)) {
                if !t.bad.contains(&(origin, x.s)) {
                    t.bad.push((origin, x.s))
                }
                t.back = Some(origin);
                t.wait = false
            } else if delta <= -threshold {
                t.anchor = candidate;
                baseline = std::mem::take(&mut test);
                candidate = None;
                t.better = true;
                t.proven = (0..2).find(|&e| {
                    let i = e * 7 + 4;
                    x.s[i] > origin[i] && (0..13).all(|j| j == i || origin[j] == x.s[j])
                });
                t.single = false;
                t.back = None
            }
        }
        t
    }
    fn blocked(&self, s: Settings, i: usize, v: f64) -> bool {
        self.failed.contains(&(s, i, v))
            || self
                .bad
                .iter()
                .any(|(a, b)| *a == s && b[i] != a[i] && b[i] == v)
    }
}
fn reason(end: usize, k: usize) -> String {
    format!(
        "{} {}",
        ["Fork", "Rear"][end],
        [
            "bottoms on landings.",
            "bottoms over bumps.",
            "runs out of travel under load.",
            "needs more recovery between bumps.",
            "bounces back after hits.",
            "dives too far when slowing.",
            "has travel to spare on hard landings.",
            "stays too deep in its travel."
        ][k]
    )
}
fn targets(plan: &Plan, mut s: Settings) -> Settings {
    for c in &plan.changes {
        s[c.index] = c.new
    }
    s
}
#[derive(Clone)]
struct Fix {
    end: usize,
    k: usize,
    rank: f64,
    up: bool,
    double: bool,
    choices: Vec<usize>,
    why: String,
}
fn choices(e: usize, k: usize, fast: bool, deep: bool, mixed: bool, high: bool) -> Vec<usize> {
    let b = e * 7;
    let spring = b + 4;
    if k <= 2 && mixed {
        let mut v = vec![spring, b + 1, b, b + 5];
        if e == 0 {
            v.push(6)
        }
        return v;
    }
    let mut v = match k {
        2 | 7 => vec![spring, b + 1, b + 5],
        3 | 4 => vec![b + if deep { 2 } else { 3 }],
        5 => vec![1, 4],
        6 => vec![b + usize::from(!fast), spring],
        _ if fast => vec![b, spring],
        _ if e == 0 => vec![1, 6, 4],
        _ => vec![8, 11],
    };
    if k <= 2 && high {
        v.retain(|&i| i != spring);
        v.insert(0, spring)
    }
    v
}
fn many(x: &Run, e: usize) -> bool {
    x.issues[e][..3].iter().filter(|a| a.count > 0).count() >= 2
}
fn frequent(x: &Run, e: usize) -> bool {
    let n: usize = x.issues[e][..3].iter().map(|a| a.count).sum();
    (0..3).any(|k| x.eligible(e, k)) || (n >= 2 && n as f64 * 60. / x.secs >= MIN_RATE)
}
pub(super) fn single_run(ride: &Ride, r: &Report, profile: Profile, history: &History) -> Plan {
    let track = match profile.0 {
        Guide::SX => Track::SX,
        Guide::Hybrid => Track::Hybrid,
        Guide::MX => Track::MX,
    };
    let c = Choice(track, Style::Practice);
    let Some(x) = Run::measure(ride, r, c, Conditions::auto(track)) else {
        return Plan::default();
    };
    let t = Trial {
        failed: history.failed.iter().copied().collect(),
        ..Default::default()
    };
    build(&[&x], profile, c, false, false, &t)
}
fn build(group: &[&Run], profile: Profile, c: Choice, full: bool, typed: bool, t: &Trial) -> Plan {
    let latest = *group.last().unwrap();
    let s = latest.s;
    let mut plan = Plan::default();
    let mut priorities = Vec::new();
    let data = if full {
        group
    } else {
        &group[group.len() - 1..]
    };
    // Scale competing priorities together before clipping to avoid ties at the cap.
    let weight = if full && !typed {
        Choice(c.0, Style::Practice)
    } else {
        c
    };
    let modifier = |x: &Run, e: usize, k: usize| {
        let focus = if typed && x.choice.1 == c.1 && x.secs >= MIN_SECONDS {
            TYPE_BONUS
        } else {
            1.
        };
        let repeated =
            if c.1 == Style::Consistent && full && typed && data.iter().all(|r| r.eligible(e, k)) {
                1. + SPREAD_BONUS
            } else {
                1.
            };
        focus * repeated * x.conditions.factor(c.0, e, k, x.p95)
    };
    let mut peak = PRIORITY_MAX;
    for x in data {
        for e in 0..2 {
            for k in 0..8 {
                if x.eligible(e, k) {
                    peak = peak.max(x.issues[e][k].multiplier(weight, k) * modifier(x, e, k));
                }
            }
        }
    }
    let scale = PRIORITY_MAX / peak;
    let mut depth = [0.; 2];
    for e in 0..2 {
        depth[e] = data.iter().map(|x| x.p95[e]).sum::<f64>() / data.len() as f64;
        for k in 0..8 {
            let mut rank = 0.;
            let mut count = 0;
            let mut strong = true;
            for x in data {
                if !x.eligible(e, k) {
                    continue;
                }
                let evidence = x.issues[e][k];
                count += 1;
                strong &= evidence.count as f64 * 60. / x.secs >= STRONG_RATE && k != 6;
                rank += evidence.weighted(weight, k, x.secs, modifier(x, e, k) * scale);
            }
            if count < if full { 2 } else { 1 } {
                continue;
            }
            if k == 6 && data.iter().any(|x| x.bottom[e]) {
                continue;
            }

            priorities.push((
                rank,
                e,
                k,
                full && strong && count == data.len() && !t.single && c.1 != Style::Consistent,
            ));
        }
    }
    let required = if full { 2 } else { 1 };
    let mut fixes = Vec::new();
    for (rank, e, k, double) in priorities {
        let relevant: Vec<_> = data.iter().copied().filter(|x| x.eligible(e, k)).collect();
        let count: usize = relevant.iter().map(|x| x.issues[e][k].count).sum();
        let fast = relevant.iter().map(|x| x.issues[e][k].fast).sum::<usize>() * 2 > count;
        let deep = !matches!(k, 3 | 4)
            || relevant
                .iter()
                .map(|x| x.motion[e].shallow[k - 3])
                .sum::<usize>()
                * 2
                <= count;
        let mixed = relevant.iter().filter(|x| many(x, e)).count() >= required;
        let preload = 7 * e + 5;
        let high = profile.table()[preload]
            .iter()
            .filter(|&&v| v as f64 > s[preload])
            .count()
            <= 1;
        let mut why = reason(e, k);
        if k <= 2 && mixed {
            why = format!(
                "{} bottoms on different kinds of hits.",
                ["Fork", "Rear"][e]
            )
        }
        let other = 1 - e;
        if k <= 2 && !data.iter().any(|x| x.bottom[other]) {
            let quiet: Vec<_> = relevant
                .iter()
                .filter(|x| {
                    let n: usize = x.issues[e][..3].iter().map(|a| a.count).sum();
                    x.motion[e].quiet >= MIN_EVENTS && x.motion[e].quiet * 3 >= n * 2
                })
                .collect();
            if quiet.len() >= required {
                let fast = quiet.iter().map(|x| x.motion[e].quiet_fast).sum::<usize>() * 2
                    > quiet.iter().map(|x| x.motion[e].quiet).sum::<usize>();
                fixes.push(Fix {
                    end: other,
                    k: 6,
                    rank: rank + 1.,
                    up: false,
                    double: false,
                    choices: choices(other, 6, fast, false, false, false),
                    why: format!(
                        "{} barely moves when the {} bottoms.",
                        ["Fork", "Rear"][other],
                        ["fork", "rear"][e]
                    ),
                });
                continue;
            }
        }
        fixes.push(Fix {
            end: e,
            k,
            rank,
            up: !matches!(k, 3 | 6),
            double,
            choices: choices(e, k, fast, deep, mixed, high),
            why,
        });
    }
    if let Some(e) = t.proven.filter(|_| t.anchor == Some(s) && t.better) {
        let recent: Vec<_> = group
            .iter()
            .rev()
            .filter(|x| x.secs >= MIN_SECONDS && x.choice.1 == c.1)
            .take(TYPE_RIDES)
            .collect();
        if recent.len() == TYPE_RIDES
            && recent.iter().all(|x| !frequent(x, e))
            && !frequent(latest, e)
        {
            fixes.push(Fix {
                end: e,
                k: 8,
                rank: 0.,
                up: false,
                double: false,
                choices: vec![7 * e + 5],
                why: "The stiffer spring helped. Try less preload.".into(),
            })
        }
    }
    // Resolve the first legal option before ranking. A paired change cannot
    // quietly reverse a different measured request.
    let mut requested = [0u8; 13];
    let mut proposals = vec![];
    // Contradictory requests cancel even at a guide limit.
    for f in &fixes {
        requested[f.choices[0]] |= if f.up { 1 } else { 2 }
    }
    for f in fixes {
        if requested[f.choices[0]] == 3 {
            continue;
        }
        for &i in &f.choices {
            let sign = if f.up { 1. } else { -1. };
            let double = f.double
                && (matches!(f.k, 3 | 4) || (depth[f.end] - depth[1 - f.end]) * sign >= 0.);
            let Some(moves) = [double, false].into_iter().find_map(|two| {
                let moves = profile.step(s, i, f.up, two)?;
                let mut after = s;
                for &(j, v) in &moves {
                    if t.blocked(s, j, v) || (f.k == 8 && j != i) {
                        return None;
                    }
                    after[j] = v;
                }
                (profile.legal(&s, &after) && !t.bad.iter().any(|(_, bad)| *bad == after))
                    .then_some(moves)
            }) else {
                continue;
            };
            requested[i] |= if f.up { 1 } else { 2 };
            let order = match i % 7 {
                4 => 0,
                5 | 6 => 2,
                _ => 1,
            };
            proposals.push((order, f.clone(), moves));
            break;
        }
    }
    proposals.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.rank.total_cmp(&a.1.rank)));
    let mut used = [[false; 2]; 2];
    let mut direction = [0i8; 2];
    for (_, f, moves) in proposals {
        let e = f.end;
        let slot = matches!(f.k, 3 | 4) as usize;
        if used[e][slot] {
            continue;
        }
        let sign = if f.up { 1 } else { -1 };
        if slot == 0
            && (depth[e] - depth[1 - e]) * (sign as f64) < -BALANCE_GAP
            && direction[1 - e] == -sign
        {
            continue;
        }
        let mut after = targets(&plan, s);
        if moves.iter().any(|&(i, v)| {
            requested[i] & (if v > s[i] { 2 } else { 1 }) != 0
                || plan.changes.iter().any(|ch| {
                    ch.index == i || profile.partner(i).is_some_and(|(_, j)| ch.index == j)
                })
        }) {
            continue;
        }
        for &(i, v) in &moves {
            after[i] = v
        }
        if !profile.legal(&s, &after) || t.bad.iter().any(|(_, bad)| *bad == after) {
            continue;
        }
        for (index, new) in moves {
            plan.changes.push(Change {
                index,
                old: s[index],
                new,
                reason: f.why.clone(),
                confidence: if f.k == 6 { "Low" } else { "Measured" },
            })
        }
        used[e][slot] = true;
        if slot == 0 {
            direction[e] = sign
        }
        if !full || t.single {
            break;
        }
    }
    plan
}
fn decide(runs: &[Run], class: Class) -> (Plan, Details) {
    let mut d = Details::default();
    let Some(last) = runs.last() else {
        return (Plan::default(), d);
    };
    let c = last.choice;
    let p = c.0.profile(class, &last.s);
    let group: Vec<_> = runs
        .iter()
        .filter(|r| r.choice.0.surface() == c.0.surface() && r.s == last.s)
        .collect();
    let seconds = group.iter().map(|x| x.secs).sum::<f64>();
    let land = group.iter().map(|x| x.land).sum::<usize>();
    let n = group.len();
    let qualified = |style| {
        group
            .iter()
            .filter(|x| x.choice.1 == style && x.secs >= MIN_SECONDS)
            .count()
    };
    let base = n >= BASE_RIDES && seconds >= BASE_SECONDS && land >= BASE_LANDINGS;
    let typed = base && qualified(c.1) >= TYPE_RIDES;
    let t = Trial::history(runs, c);
    d.full = base && !t.single;
    d.progress = if n < BASE_RIDES {
        format!("Full setup: {n} of {BASE_RIDES} rides")
    } else if seconds < BASE_SECONDS {
        format!(
            "Full setup: {} more seconds",
            (BASE_SECONDS - seconds).ceil()
        )
    } else if land < BASE_LANDINGS {
        format!("Full setup: {land} of {BASE_LANDINGS} landings")
    } else if t.single {
        "Testing one change".into()
    } else if !typed {
        format!(
            "Base setup · {} of 2 long {} rides",
            qualified(c.1),
            c.1.name()
        )
    } else {
        String::new()
    };
    if t.anchor != Some(last.s)
        && t.back.is_some()
        && t.bad
            .iter()
            .any(|(a, b)| Some(*a) == t.back && *b == last.s)
    {
        let old = t.back.unwrap();
        if !p.legal(&last.s, &old) {
            d.wait = true;
            return (Plan::default(), d);
        }
        let mut plan = Plan::default();
        for i in 0..13 {
            if old[i] != last.s[i] {
                plan.changes.push(Change {
                    index: i,
                    old: last.s[i],
                    new: old[i],
                    reason: "The previous setup worked better.".into(),
                    confidence: "Measured",
                })
            }
        }
        d.full = true;
        d.revert = true;
        d.reason = "The previous setup worked better.".into();
        d.verdict = "Worse".into();
        d.progress.clear();
        return (plan, d);
    }
    if (t.wait || t.back.is_some()) && t.anchor != Some(last.s) {
        d.wait = true;
        return (Plan::default(), d);
    }
    if t.better && t.anchor == Some(last.s) {
        d.verdict = "Better".into()
    }
    if !base && last.secs < MIN_SECONDS {
        d.wait = true;
        return (Plan::default(), d);
    }
    let plan = build(&group, p, c, base, typed, &t);
    d.reason = plan
        .changes
        .first()
        .map(|x| x.reason.clone())
        .unwrap_or_default();
    if typed && !t.single {
        for style in STYLES {
            if style == c.1 || qualified(style) < TYPE_RIDES {
                continue;
            }
            let other = Choice(c.0, style);
            let trial = Trial::history(runs, other);
            if trial.wait || trial.back.is_some() || trial.single {
                continue;
            }
            let alt = build(&group, p, other, true, true, &trial);
            if targets(&alt, last.s) == targets(&plan, last.s) {
                d.same = format!("Same as {}", style.name());
                break;
            }
        }
    }
    (plan, d)
}
pub fn evaluate(
    ride: &Ride,
    report: &Report,
    files: &[PathBuf],
    path: &Path,
    c: Choice,
    class: Class,
) -> (Plan, Details) {
    let bike = String::from_utf8_lossy(&ride.bike)
        .trim_matches('\0')
        .trim()
        .to_owned();
    let profile = c.0.profile(class, &ride.settings.unwrap_or_default());
    if let Some(other) = ride.settings.and_then(|s| profile.mismatch(&s)) {
        return (
            Plan::default(),
            Details {
                mismatch: Some(other),
                bike,
                ..Details::default()
            },
        );
    }
    let mut previous: Vec<_> = files.iter().filter(|x| x.as_path() < path).collect();
    previous.sort();
    previous.dedup();
    let mut runs = Vec::new();
    let current = Conditions::recorded(path, c.0);
    let mut changed = false;
    for file in previous {
        let Some(choice) = Choice::read(file) else {
            continue;
        };

        let Ok(old) = Ride::load(file) else { continue };
        if old.settings.is_none() || !old.compatible(ride) {
            continue;
        }
        let cond = Conditions::recorded(file, choice.0);
        let matches = choice.0.surface() == c.0.surface() && current.same(&cond, c.0);
        changed = !matches;
        if !matches {
            continue;
        }
        if let Some(x) = Run::measure(&old, &analyze(&old), choice, cond) {
            runs.push(x)
        }
    }
    if let Some(x) = Run::measure(ride, report, c, current.clone()) {
        runs.push(x)
    } else {
        return (Default::default(), Default::default());
    }
    let (plan, mut d) = decide(&runs, class);
    if changed && runs.len() == 1 {
        d.verdict = "Track conditions changed".into()
    }
    d.update = conditions::disagreement(&current, c.0, ride, report, files, path);
    d.bike = bike;
    (plan, d)
}
pub fn sample() -> (Choice, Settings, Plan, Details) {
    let s = [
        90., 63., 80., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
    ];
    let c = Choice(Track::Sand, Style::Charge);
    let mut x = Run {
        conditions: Conditions::default(),
        choice: c,
        s,
        secs: 105.,
        land: 9,
        p95: [0.86, 0.93],
        bottom: [false, true],
        motion: Default::default(),
        issues: Default::default(),
        cost: 8.,
    };
    x.issues[1][1] = Evidence {
        count: 6,
        severity: 9.,
        hard: 4,
        ..Default::default()
    };
    x.issues[0][3] = Evidence {
        count: 4,
        severity: 4.,
        ..Default::default()
    };
    let (p, d) = decide(&[x.clone(), x.clone(), x], Class::C250);
    (c, s, p, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run() -> Run {
        let (choice, s, _, _) = sample();
        Run {
            conditions: Conditions::default(),
            choice,
            s,
            secs: 100.,
            land: 7,
            p95: [0.9; 2],
            bottom: [false; 2],
            motion: Default::default(),
            issues: Default::default(),
            cost: 4.,
        }
    }
    fn issue(x: &mut Run, e: usize, k: usize, count: usize) {
        x.issues[e][k] = Evidence {
            count,
            severity: count as f64,
            fast: 0, // Default fixture represents slow compression.
            hard: count,
            thirds: 7,
        };
    }
    fn sx() -> Run {
        let mut x = run();
        x.choice = Choice(Track::SX, Style::Practice);
        x.s = [
            92., 75., 83., 60., 85., 50., 85., 85., 75., 88., 85., 50., 45.,
        ];
        x
    }
    fn moves(xs: &[Run]) -> Vec<(usize, f64)> {
        let p = check(xs).0;
        let x = xs.last().unwrap();
        let profile = x.choice.0.profile(Class::C250, &x.s);
        assert!(profile.legal(&x.s, &targets(&p, x.s)));
        assert!(p
            .changes
            .iter()
            .all(|c| c.reason.split_whitespace().count() <= 12));
        p.changes.iter().map(|c| (c.index, c.new)).collect()
    }
    #[test]
    fn bottom_modes_load_limits_high_preload_and_dive() {
        let mut x = sx();
        issue(&mut x, 1, 2, 5);
        assert_eq!(moves(&[x.clone()]), [(11, 55.)]);
        x.s[11] = 65.;
        assert_eq!(moves(&[x.clone()]), [(8, 80.)]);
        x.s[8] = 85.;
        assert_eq!(moves(&[x]), [(12, 50.)]);
        let mut x = sx();
        issue(&mut x, 0, 5, 6);
        assert_eq!(moves(&[x.clone()]), [(1, 80.)]);
        x.s[1] = 85.;
        assert_eq!(moves(&[x]), [(4, 90.)]);
        let mut x = sx();
        issue(&mut x, 1, 0, 1);
        assert!(moves(&[x.clone()]).is_empty());
        issue(&mut x, 1, 1, 1);
        assert_eq!(moves(&[x]), [(11, 55.)]);
        let mut x = sx();
        x.s[12] = 60.;
        issue(&mut x, 1, 1, 4);
        assert_eq!(moves(&[x]), [(11, 55.)]);
    }
    #[test]
    fn compression_not_ground_speed_and_balance() {
        use crate::ride::Point;
        for (e, n, expected) in [(0, 20, 1), (0, 5, 0), (1, 20, 8), (1, 5, 7)] {
            let x = sx();
            let mut r = Ride {
                settings: Some(x.s),
                ..Default::default()
            };
            let mut report = Report {
                seconds: 60.,
                ..Default::default()
            };
            for i in 0..4 {
                for tick in 0..64 {
                    let mut raw = [0.55; 2];
                    raw[e] = 0.21 + 0.8 * (tick as f64 / n as f64).min(1.);
                    r.points.push(Point {
                        tick,
                        epoch: i,
                        raw,
                        speed: if n == 20 { 100. } else { 1. },
                        ..Default::default()
                    });
                }
                let j = i as usize * 64 + n;
                report.hits.push(Hit {
                    first: j,
                    last: j + 2,
                    peak: 1.01,
                    kind: Kind::Bump,
                    ticks: 3,
                    above: 3,
                    end: e,
                });
            }
            let measure = |r: &Ride, a: &Report| {
                Run::measure(r, a, x.choice, Conditions::auto(Track::SX)).unwrap()
            };
            assert_eq!(moves(&[measure(&r, &report)])[0].0, expected);
            for p in &mut r.points {
                p.raw[1 - e] = 0.22
            }
            let ch = moves(&[measure(&r, &report)]);
            assert_eq!(ch[0].0, 7 * (1 - e) + 1);
            assert!(ch[0].1 < x.s[ch[0].0]);
            report.hits.push(Hit {
                first: 0,
                last: 0,
                end: 1 - e,
                peak: 0.99,
                ticks: 1,
                above: 1,
                kind: Kind::Bump,
            });
            assert_eq!(moves(&[measure(&r, &report)])[0].0, expected);
        }
    }
    #[test]
    fn slow_landing_oil_before_spring_and_fast_fallback() {
        let mut x = sx();
        issue(&mut x, 0, 0, 4);
        x.issues[0][0].fast = 0;
        assert_eq!(moves(&[x.clone()]), [(1, 80.)]);
        x.s[1] = 85.;
        assert_eq!(moves(&[x.clone()]), [(6, 86.)]);
        x.s[6] = 100.;
        assert_eq!(moves(&[x]), [(4, 90.)]);
        let mut x = sx();
        issue(&mut x, 1, 1, 5);
        x.issues[1][1].fast = 5;
        x.s[7] = 90.;
        assert_eq!(moves(&[x]), [(11, 55.)]);
    }
    #[test]
    fn rebound_depth_directions_and_cancellation() {
        for shallow in [false, true] {
            let mut x = sx();
            issue(&mut x, 0, 3, 5);
            x.motion[0].shallow = [if shallow { 5 } else { 0 }; 2];
            assert_eq!(
                moves(&[x.clone()]),
                if shallow { [(3, 55.)] } else { [(2, 82.)] }
            );
            issue(&mut x, 0, 4, 5);
            assert!(moves(&[x.clone()]).is_empty());
            x.issues[0][3] = Default::default();
            assert_eq!(moves(&[x]), if shallow { [(3, 65.)] } else { [(2, 84.)] });
        }
        let mut x = sx();
        issue(&mut x, 0, 5, 5);
        issue(&mut x, 0, 6, 4);
        x.issues[0][6].fast = 0;
        assert!(moves(&[x]).is_empty())
    }
    #[test]
    fn kick_after_a_bump_uses_depth_and_stays_in_epoch() {
        use crate::ride::Point;
        for peak in [0.5, 0.9] {
            let x = sx();
            let r = Ride {
                settings: Some(x.s),
                points: (0..4)
                    .flat_map(|epoch| {
                        [0.2, peak, 0.1, 0.45, 0.3]
                            .into_iter()
                            .enumerate()
                            .map(move |(i, v)| Point {
                                tick: i as i32,
                                raw: [v, 0.3],
                                epoch,
                                ..Default::default()
                            })
                    })
                    .collect(),
                ..Default::default()
            };
            let a = Report {
                seconds: 60.,
                ..Default::default()
            };
            let m = Run::measure(&r, &a, x.choice, Conditions::auto(Track::SX)).unwrap();
            assert_eq!(
                moves(&[m]),
                if peak > DEEP_REBOUND {
                    [(2, 84.)]
                } else {
                    [(3, 65.)]
                }
            );
        }
    }
    #[test]
    fn softening_speed_and_limits() {
        for fast in [true, false] {
            let mut x = sx();
            issue(&mut x, 0, 6, 4);
            x.issues[0][6].fast = if fast { 4 } else { 0 };
            let i = if fast { 0 } else { 1 };
            assert_eq!(moves(&[x.clone()])[0].0, i);
            x.s[i] = if fast { 90. } else { 72. };
            assert_eq!(moves(&[x.clone()]), [(4, 80.)]);
            x.bottom[0] = true;
            assert!(moves(&[x]).is_empty());
        }
    }
    #[test]
    fn contradictory_rebound_at_a_limit() {
        let mut a = sx();
        a.s[2] = 80.;
        issue(&mut a, 0, 3, 6);
        issue(&mut a, 0, 4, 6);
        assert!(moves(&[a]).is_empty())
    }
    #[test]
    fn preload_only_after_isolated_proven_spring_and_rare_hits() {
        let a = sx();
        let mut b = a.clone();
        b.s[11] = 55.;
        b.cost = 1.;
        assert!(moves(&[a.clone(), a.clone(), b.clone()]).is_empty());
        let test = |x: &Run| moves(&[a.clone(), a.clone(), x.clone(), x.clone()]);
        assert_eq!(test(&b), [(12, 40.)]);
        let mut changed = b.clone();
        changed.s[1] = 80.;
        assert!(test(&changed).is_empty());
        issue(&mut b, 1, 1, 6);
        assert!(!test(&b).iter().any(|c| c.0 == 12));
    }
    #[test]
    fn saved_fc450_pair_and_older_mx() {
        let Some(first) = std::env::var_os("MX_TEST_RIDE") else {
            return;
        };
        let p = PathBuf::from(first);
        for (path, old) in [
            (p.clone(), 45.),
            (p.with_file_name("Ride-1798341812354397.mxr"), 50.),
        ] {
            let r = Ride::load(&path).unwrap();
            let a = analyze(&r);
            assert_eq!(r.settings.unwrap()[11], old);
            let check = |r: &Ride, t| {
                evaluate(
                    r,
                    &a,
                    &[p.clone()],
                    &path,
                    Choice(t, Style::Qualifying),
                    Class::C450,
                )
                .0
                .changes
                .into_iter()
                .map(|x| (x.index, x.old, x.new))
                .collect::<Vec<_>>()
            };
            assert_eq!(check(&r, Track::Hybrid), [(11, old, old + 5.)]);
            let mut older = r.clone();
            let mut s = BASE;
            s[2] = 75.;
            older.settings = Some(s);
            assert_eq!(check(&older, Track::MX), [(8, 60., 65.)]);
        }
    }
    fn check(v: &[Run]) -> (Plan, Details) {
        decide(v, Class::C250)
    }
    #[test]
    fn hybrid_shared_history_sand_isolation_and_priority() {
        let mut a = run();
        a.choice = Choice(Track::MX, Style::Charge);
        let mut b = a.clone();
        b.choice.0 = Track::Hybrid;
        let mut c = b.clone();
        c.choice.0 = Track::Sand;
        assert!(check(&[a.clone(), b.clone(), a.clone()]).1.full);
        assert!(check(&[b.clone(), a.clone(), b.clone()]).1.full);
        assert!(!check(&[a.clone(), c.clone(), b.clone()]).1.full);
        assert_eq!(c.choice.0 as u8, 2);
        assert_eq!(b.choice.stem(), "hybrid_charge");
        let ev = Evidence {
            count: 4,
            severity: 5.,
            fast: 2,
            hard: 1,
            thirds: 3,
        };
        for k in 0..8 {
            assert_eq!(
                ev.priority(a.choice, k, 100.),
                ev.priority(b.choice, k, 100.)
            )
        }
        assert_ne!(
            ev.priority(c.choice, 1, 100.),
            ev.priority(b.choice, 1, 100.)
        );
        let mut changed = b.clone();
        changed.s[8] = 65.;
        changed.cost = 12.;
        assert!(check(&[a.clone(), b, changed.clone(), changed]).1.revert);
    }
    #[test]
    fn mx_prompt_threshold_sand_auto_and_sx_explicit() {
        for class in [Class::C250, Class::C450] {
            let mut s = run().s;
            let mx = Profile(Guide::MX, class);
            assert_eq!(mx.mismatch(&s), None);
            assert_eq!(Track::Sand.profile(class, &s), mx);
            s[11] = 45.;
            assert_eq!(mx.mismatch(&s), None);
            assert_eq!(Track::Sand.profile(class, &s).0, Guide::Hybrid);
            s[12] = 80.;
            assert_eq!(mx.mismatch(&s), Some(Guide::Hybrid));
            for t in [Track::Hybrid, Track::SX, Track::Sand] {
                assert_eq!(t.profile(class, &s).mismatch(&s), None)
            }
        }
    }
    #[test]
    fn three_gates_and_riding_version() {
        let mut a = run();
        issue(&mut a, 1, 1, 5);
        let mut b = a.clone();
        let mut c = a.clone();
        assert!(!check(&[a.clone(), b.clone()]).1.full);
        c.secs = 99.99;
        assert!(!check(&[a.clone(), b.clone(), c.clone()]).1.full);
        c.secs = 100.;
        c.land = 5;
        assert!(!check(&[a.clone(), b.clone(), c.clone()]).1.full);
        c.land = 6;
        b.choice.1 = Style::Practice;
        a.choice.1 = Style::Practice;
        let d = check(&[a.clone(), b.clone(), c.clone()]).1;
        assert!(d.full && d.progress.contains("Base setup"));
        b.choice.1 = Style::Charge;
        b.secs = 59.;
        a.secs = 141.;
        assert!(check(&[a.clone(), b.clone(), c.clone()])
            .1
            .progress
            .contains("Base setup"));
        b.secs = 60.;
        assert!(check(&[a, b, c]).1.progress.is_empty());
    }
    #[test]
    fn only_two_backed_changes() {
        let mut a = run();
        issue(&mut a, 0, 3, 4);
        issue(&mut a, 1, 1, 6);
        let mut last = a.clone();
        issue(&mut last, 1, 4, 6);
        let (plan, d) = check(&[a.clone(), a.clone(), last]);
        let after = targets(&plan, a.s);
        assert!(d.full);
        assert_eq!(plan.changes.len(), 2);
        assert_eq!(after[2], 75.);
        assert_eq!(after[8], 65.);
        assert_eq!((0..13).filter(|&i| a.s[i] == after[i]).count(), 11);
        assert!(d.reason.split_whitespace().count() <= 12)
    }
    #[test]
    fn sand_mx_sx_settings_and_import_isolation() {
        let a = run();
        for t in [Track::MX, Track::SX] {
            let mut b = a.clone();
            b.choice.0 = t;
            assert!(!check(&[a.clone(), b, a.clone()]).1.full)
        }
        let mut b = a.clone();
        b.s[2] += 1.;
        assert!(!check(&[a.clone(), b, a]).1.full);
        let no = Ride {
            track: 13,
            model: 28,
            ..Default::default()
        };
        assert!(Run::measure(
            &no,
            &Report {
                seconds: 120.,
                ..Default::default()
            },
            Choice::default(),
            Conditions::default()
        )
        .is_none())
    }
    #[test]
    fn no_problem_no_change_in_any_mode() {
        for t in TRACKS {
            for m in STYLES {
                let mut a = run();
                a.choice = Choice(t, m);
                let (p, d) = check(&[a.clone(), a.clone(), a]);
                assert!(d.full && p.changes.is_empty())
            }
        }
    }
    #[test]
    fn one_change_before_full_and_no_single_ride_filler() {
        let mut a = run();
        issue(&mut a, 0, 1, 8);
        issue(&mut a, 1, 3, 9);
        assert_eq!(check(&[a.clone()]).0.changes.len(), 1);
        assert!(check(&[run(), run(), a]).0.changes.is_empty())
    }
    #[test]
    fn strong_every_time_and_consistent_minimum() {
        let mut a = run();
        issue(&mut a, 1, 1, 10);
        let p = check(&[a.clone(), a.clone(), a.clone()]).0;
        assert_eq!(p.changes[0].new, 70.);
        let mut once = a.clone();
        issue(&mut once, 1, 1, 4);
        assert_eq!(check(&[a.clone(), a.clone(), once]).0.changes[0].new, 65.);
        a.choice.1 = Style::Consistent;
        assert_eq!(check(&[a.clone(), a.clone(), a]).0.changes[0].new, 65.)
    }
    #[test]
    fn compare_weight_priorities() {
        let x = Evidence {
            count: 5,
            fast: 4,
            thirds: 7,
            severity: 6.,
            hard: 4,
        };
        let score = |t, m, k| x.priority(Choice(t, m), k, 80.);
        let mx = |k| score(Track::MX, Style::Practice, k);
        assert_eq!(mx(0), mx(1));
        assert_eq!(mx(1), mx(2));
        assert!(score(Track::SX, Style::Practice, 0) > score(Track::SX, Style::Practice, 3));
        for k in [1, 3, 7] {
            assert!(score(Track::Sand, Style::Practice, k) > mx(k))
        }
        for m in [Style::Qualifying, Style::Consistent, Style::Charge] {
            let plain = Evidence {
                fast: 0,
                thirds: 0,
                hard: 0,
                ..x
            };
            assert!(score(Track::MX, m, 1) > plain.priority(Choice(Track::MX, m), 1, 80.))
        }
    }
    #[test]
    fn identical_styles_and_end_balance() {
        let mut a = run();
        issue(&mut a, 1, 1, 5);
        let mut b = a.clone();
        b.choice.1 = Style::Practice;
        assert_eq!(
            check(&[a.clone(), a, b.clone(), b]).1.same,
            "Same as Race charge"
        );
        let mut a = run();
        a.p95 = [0.6, 0.95];
        issue(&mut a, 0, 1, 12);
        issue(&mut a, 0, 2, 14);
        issue(&mut a, 0, 7, 12);
        let p = check(&[a.clone(), a.clone(), a]).0;
        assert_eq!(p.changes.len(), 1);
        assert_eq!(p.changes[0].new, 75.);
    }
    #[test]
    fn outcomes_rollback_and_failed_changes() {
        let mut a = run();
        issue(&mut a, 1, 1, 6);
        issue(&mut a, 0, 3, 5);
        let mut b = a.clone();
        b.s[8] = 65.;
        b.s[2] = 75.;
        b.cost = 9.;
        let mut v = vec![a.clone(), a.clone(), b.clone()];
        assert!(check(&v).1.wait);
        let mut short = b.clone();
        short.secs = 59.;
        v.push(short);
        assert!(check(&v).1.wait);
        v.push(b.clone());
        let (p, d) = check(&v);
        assert!(d.revert);
        assert_eq!(targets(&p, b.s), a.s);
        // High-speed rebound and slow compression both failed. No invented fallback.
        v.push(a.clone());
        assert!(check(&v).0.changes.is_empty());
        // New packing near ride height now calls for the low-speed pair.
        let mut shallow = a.clone();
        issue(&mut shallow, 0, 3, 10);
        shallow.motion[0].shallow[0] = 10;
        v.push(shallow.clone());
        v.push(shallow);
        let p = check(&v).0;
        assert_eq!(p.changes.len(), 2);
        assert_eq!(
            Profile(Guide::MX, Class::C250)
                .partner(p.changes[0].index)
                .unwrap()
                .1,
            p.changes[1].index
        );
        assert!(Profile(Guide::MX, Class::C250).legal(&a.s, &targets(&p, a.s)));
        assert!(p.changes.iter().all(|c| c.index != 8 && c.index != 2));
        b.cost = 4.;
        assert!(check(&[a.clone(), a.clone(), b.clone(), b.clone()]).1.wait);
        b.cost = 1.;
        let better = [a.clone(), a.clone(), b.clone(), b.clone()];
        assert_eq!(check(&better).1.verdict, "Better");
        assert_eq!(Trial::history(&better, a.choice).anchor, Some(b.s));
        b.choice.1 = Style::Practice;
        assert!(!check(&[a.clone(), a, b.clone(), b]).1.revert);
    }
    #[test]
    fn choice_names_and_limits() {
        assert_eq!(run().choice.stem(), "sand_charge");
        assert_eq!(Track::Sand.guide(), Guide::MX);
        assert_eq!(Track::SX.guide(), Guide::SX);
        let mut x = run();
        x.s = MX250.map(|r| *r.last().unwrap() as f64);
        issue(&mut x, 1, 1, 12);
        assert!(check(&[x.clone(), x.clone(), x]).0.changes.is_empty())
    }

    #[test]
    fn auto_unchanged_and_profile_outputs_legal() {
        for t in TRACKS {
            for m in STYLES {
                let mut a = run();
                a.choice = Choice(t, m);
                issue(&mut a, 0, 1, 8);
                issue(&mut a, 1, 3, 9);
                let targets_for = |x: &Run| targets(&check(&[x.clone()]).0, x.s);
                let old = targets_for(&a);
                a.conditions = Conditions::auto(t);
                assert_eq!(targets_for(&a), old);
                for (i, row) in conditions::rows(t).iter().enumerate() {
                    for v in 1..=row.1.len() {
                        a.conditions.v[i] = v;
                        for class in [Class::C250, Class::C450] {
                            let profile = t.profile(class, &a.s);
                            let p = decide(&[a.clone()], class).0;
                            let out = targets(&p, a.s);
                            assert!(profile.legal(&a.s, &out));
                            for ch in p.changes {
                                assert_eq!(
                                    profile.next(ch.index, ch.old, ch.new > ch.old),
                                    Some(ch.new)
                                )
                            }
                        }
                        let mut no = a.clone();
                        no.issues = Default::default();
                        assert!(check(&[no]).0.changes.is_empty());
                    }
                    a.conditions.v[i] = 0
                }
            }
        }
    }
    #[test]
    fn bounded_weights() {
        let a = Evidence {
            severity: 1.,
            count: 1,
            hard: 1,
            fast: 1,
            thirds: 7,
        };
        for t in TRACKS {
            for m in STYLES {
                for k in 0..8 {
                    for v in [0.01, 1., 100.] {
                        assert!((0.5..=2.5).contains(&a.weighted(Choice(t, m), k, 60., v)));
                    }
                }
            }
        }
    }
}

#[test]
fn real_history_requires_matching_type_surface_condition_and_bike() {
    let Some(real) = std::env::var_os("MX_TEST_RIDE") else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("mx-profile-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Ride-1.mxr");
    let now = dir.join("Ride-2.mxr");
    let r = Ride::load(Path::new(&real)).unwrap();
    let report = analyze(&r);
    let c = Choice(Track::Hybrid, Style::Practice);
    let get = || evaluate(&r, &report, &[p.clone()], &now, c, Class::C450).1;
    r.save(&p).unwrap();
    Choice(Track::MX, Style::Practice).tag(&p).unwrap();
    assert_ne!(get().verdict, "Track conditions changed");
    for row in 0..2 {
        let mut prev = Conditions::auto(Track::MX);
        prev.v[row] = 1;
        prev.record(&p, Track::MX).unwrap();
        let d = get();
        assert!(!d.full);
        assert_eq!(d.verdict, "Track conditions changed");
    }
    Choice(Track::SX, Style::Practice).tag(&p).unwrap();
    assert_eq!(get().verdict, "Track conditions changed");
    let mut other = r.clone();
    other.bike = [0; 32];
    other.bike[..5].copy_from_slice(b"rm125");
    std::fs::remove_file(&p).unwrap();
    other.save(&p).unwrap();
    c.tag(&p).unwrap();
    assert_ne!(get().verdict, "Track conditions changed");
    std::fs::remove_dir_all(dir).unwrap()
}
