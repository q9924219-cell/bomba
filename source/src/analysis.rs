use crate::ride::{Point, Ride, HZ};
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Kind {
    Landing,
    Bump,
    Sustained,
}
#[derive(Debug)]
pub struct Hit {
    pub end: usize,
    pub first: usize,
    pub last: usize,
    pub peak: f64,
    pub kind: Kind,
    pub ticks: i32,
    pub above: usize,
}
#[derive(Debug)]
pub struct Landing {
    pub index: usize,
    pub air: f64,
    pub impact: f64,
    pub travel: [f64; 2],
    pub bounce: [f64; 2],
}
#[derive(Default, Debug)]
pub struct Report {
    pub seconds: f64,
    pub runs: usize,
    pub mean: [f64; 2],
    pub p95: [f64; 2],
    pub peak: [f64; 2],
    pub compression: [f64; 2],
    pub rebound: [f64; 2],
    pub packing: [usize; 2],
    pub packing_at: [Vec<usize>; 2],
    pub dive_at: Vec<usize>,
    pub landings: Vec<Landing>,
    pub hits: Vec<Hit>,
    pub dive: Vec<f64>,
    pub balance: f64,
}
fn quantile(mut v: Vec<f64>, q: f64) -> f64 {
    if v.is_empty() {
        return 0.;
    }
    let i = ((v.len() as f64 * q).ceil() as usize)
        .saturating_sub(1)
        .min(v.len() - 1);
    *v.select_nth_unstable_by(i, f64::total_cmp).1
}
fn air(p: &Point) -> bool {
    p.air()
}
fn classify(p: &[Point], h: &mut Hit, land: &[Landing]) {
    let first = p[h.first];
    let last = p[h.last];
    h.ticks = last.tick - first.tick + 1;
    let extended = p[..h.first]
        .iter()
        .rev()
        .take_while(|x| x.epoch == first.epoch && first.tick - x.tick <= 32 && x.raw[h.end] >= 0.85)
        .last()
        .unwrap_or(&first);
    let tail = p[h.last..]
        .iter()
        .take_while(|x| x.epoch == last.epoch && x.tick - last.tick <= 32 && x.raw[h.end] >= 0.85)
        .last()
        .unwrap_or(&last);
    let impact = land.iter().any(|l| {
        p[l.index].epoch == first.epoch
            && (0..=24).contains(&(first.tick - p[l.index].tick))
            && l.impact >= 3.
    });
    // Keep legacy classification when roll was not recorded. Require a sustained,
    // same-side lean under load before calling a short bottom-out a loaded turn.
    let loaded = if let Some(angle) = first.lean {
        let on_line = |x: &&Point| {
            x.epoch == first.epoch
                && x.lean.is_some_and(|a| a * angle.signum() >= 20.)
                && x.raw[h.end] >= 0.75
                && x.vy.abs() < 12.
        };
        let before = p[..=h.first].iter().rev().take_while(on_line).last();
        let after = p[h.first..].iter().take_while(on_line).last();
        before
            .zip(after)
            .is_some_and(|(a, b)| b.tick - a.tick >= 32)
    } else {
        tail.tick - extended.tick >= 32 && first.vy.abs() < 12.
    };
    h.kind = if h.ticks >= 40 || (!impact && loaded) {
        Kind::Sustained
    } else if impact {
        Kind::Landing
    } else {
        Kind::Bump
    };
}
pub fn analyze(ride: &Ride) -> Report {
    let p = &ride.points;
    let mut r = Report::default();
    if p.is_empty() {
        return r;
    }
    let mut start = 0;
    while start < p.len() {
        let mut end = start + 1;
        while end < p.len() && p[end].epoch == p[start].epoch {
            end += 1
        }
        r.seconds += (p[end - 1].tick - p[start].tick + 1) as f64 / HZ;
        let mut i = start;
        while i < end {
            if !air(&p[i]) {
                i += 1;
                continue;
            }
            let a = i;
            while i < end && air(&p[i]) {
                i += 1
            }
            if i == end || p[i].tick - p[a].tick < 12 {
                continue;
            }
            let impact = p[a..=i]
                .iter()
                .rev()
                .take_while(|x| p[i].tick - x.tick <= 10)
                .map(|x| -x.vy)
                .fold(0., f64::max);
            if impact < 3. {
                continue;
            }
            let window = &p[i..end];
            let mut landing = Landing {
                index: i,
                air: (p[i].tick - p[a].tick) as f64 / HZ,
                impact,
                travel: [0.; 2],
                bounce: [0.; 2],
            };
            for k in 0..2 {
                let (peak_idx, peak) = window
                    .iter()
                    .enumerate()
                    .take_while(|(_, x)| x.tick - p[i].tick <= 24)
                    .max_by(|(_, x), (_, y)| x.raw[k].total_cmp(&y.raw[k]))
                    .unwrap();
                landing.travel[k] = peak.raw[k];
                let mut low = peak.raw[k];
                for x in window[peak_idx..]
                    .iter()
                    .take_while(|x| x.tick - p[i].tick <= 64 && !air(x))
                {
                    low = low.min(x.raw[k]);
                    if peak.raw[k] - low >= 0.1 {
                        landing.bounce[k] = landing.bounce[k].max(x.raw[k] - low)
                    }
                }
            }
            r.landings.push(landing)
        }
        start = end
    }
    r.runs = 1 + p
        .windows(2)
        .filter(|w| w[0].epoch != w[1].epoch || w[1].tick - w[0].tick != 1)
        .count();
    for k in 0..2 {
        let raw: Vec<_> = p.iter().map(|x| x.raw[k]).collect();
        r.mean[k] = p.iter().map(|x| x.display()[k]).sum::<f64>() / p.len() as f64;
        r.peak[k] = raw.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        r.p95[k] = quantile(raw, 0.95);
        let mut up = vec![];
        let mut down = vec![];
        let mut current: Option<Hit> = None;
        for (i, x) in p.iter().enumerate() {
            if i > 0 && x.epoch == p[i - 1].epoch && x.tick - p[i - 1].tick == 1 {
                let rate = (x.raw[k] - p[i - 1].raw[k]) * HZ;
                if rate > 0. {
                    up.push(rate)
                } else if rate < 0. {
                    down.push(-rate)
                }
            }
            if x.raw[k] < 0.97 {
                continue;
            }
            if let Some(h) = &mut current {
                if p[h.last].epoch == x.epoch && x.tick - p[h.last].tick < 16 {
                    h.last = i;
                    h.peak = h.peak.max(x.raw[k]);
                    h.above += 1;
                    continue;
                }
            }
            if let Some(mut h) = current.take() {
                classify(p, &mut h, &r.landings);
                r.hits.push(h)
            }
            current = Some(Hit {
                end: k,
                first: i,
                last: i,
                peak: x.raw[k],
                kind: Kind::Bump,
                ticks: 1,
                above: 1,
            });
        }
        if let Some(mut h) = current {
            classify(p, &mut h, &r.landings);
            r.hits.push(h)
        }
        r.compression[k] = quantile(up, 0.95);
        r.rebound[k] = quantile(down, 0.95);
        // Look for three progressively higher troughs between distinct compression pulses.
        let mut peaks = Vec::<usize>::new();
        let mut floor = Vec::<f64>::new();
        for i in 1..p.len().saturating_sub(1) {
            let val = p[i].raw[k];
            if val < 0.35 || val <= p[i - 1].raw[k] || val < p[i + 1].raw[k] {
                continue;
            }
            if let Some(&j) = peaks.last() {
                let dt = p[i].tick - p[j].tick;
                if p[i].epoch != p[j].epoch || dt > 64 {
                    peaks.clear();
                    floor.clear()
                } else if dt < 8 {
                    continue;
                } else {
                    let trough = p[j..i].iter().map(|x| x.raw[k]).fold(2., f64::min);
                    if trough < 0.05 || val.min(p[j].raw[k]) - trough < 0.08 {
                        floor.clear()
                    } else {
                        floor.push(trough);
                        if floor.len() >= 3 {
                            let t = &floor[floor.len() - 3..];
                            if t[1] > t[0] + 0.025 && t[2] > t[1] + 0.025 && t[2] - t[0] >= 0.1 {
                                r.packing[k] += 1;
                                r.packing_at[k].push(i);
                                floor.clear()
                            }
                        }
                    }
                }
            }
            peaks.push(i)
        }
    }
    let mut i = 0;
    while i < p.len() {
        let x = p[i];
        if x.throttle > 0.05 || x.speed < 12. || air(&x) {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut peak = x.raw[0];
        while j + 1 < p.len()
            && p[j + 1].epoch == x.epoch
            && p[j + 1].tick - x.tick <= 32
            && p[j + 1].throttle <= 0.05
            && !air(&p[j + 1])
        {
            j += 1;
            peak = peak.max(p[j].raw[0])
        }
        if p[j].tick - x.tick >= 12
            && x.speed - p[j].speed >= 3.
            && x.vy.abs() < 7.
            && p[j].vy.abs() < 7.
        {
            r.dive.push(peak - x.raw[0]);
            r.dive_at.push(i);
            i = j + 1
        } else {
            i += 1
        }
    }
    r.balance = r.mean[0] - r.mean[1];
    r.hits.sort_by_key(|h| h.first);
    r
}
