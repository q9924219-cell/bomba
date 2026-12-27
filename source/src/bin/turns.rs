#![allow(dead_code)]
use mx_tuner::assist::{air::*, risk::*, AssistConfig};
use std::{fs, io::Write, path::Path};
#[derive(Default, Clone, Copy)]
struct Total {
    falls: usize,
    warned: usize,
    lead: f64,
    recovered: usize,
    touched: usize,
}
impl Total {
    fn show(&self) {
        println!(
            "{}/{} {:.3}s {}/{} recovered touched",
            self.warned,
            self.falls,
            self.lead / self.warned.max(1) as f64,
            self.touched,
            self.recovered
        )
    }
}
struct Row {
    s: Sample,
    cmd: [f64; 3],
    actual: f64,
}
fn main() {
    let mut log = fs::File::create("risk-turns.csv").unwrap();
    writeln!(log,"source,balance,start,end,peak,cross,mph,actual_ticks,light_s,normal_s,strong_s,light_max,normal_max,strong_max,light_1_s,normal_1_s,strong_1_s,light_recent_s,normal_recent_s,strong_recent_s").unwrap();
    let mut totals = [[[Total::default(); 3]; 2]; 3];
    for path in std::env::args().skip(1) {
        let file = Path::new(&path).file_name().unwrap().to_str().unwrap();
        let data = fs::read_to_string(&path).unwrap();
        let header = data.lines().next().unwrap();
        if header.contains("stick") {
            println!("{file} lacks balance and travel, excluded");
            continue;
        }
        let modern = header.contains("grounded");
        let full = header.contains("phase");
        let first = header.contains("qroll");
        let kind = if modern {
            "velocity"
        } else if first {
            "path"
        } else {
            "yaw"
        };
        let mut rows = vec![];
        let mut gate = Gate::default();
        let mut filters: [Filter; 3] = Default::default();
        let mut pos = std::collections::VecDeque::<(i32, f64, f64)>::new();
        let mut prev: Option<(i32, f64)> = None;
        let mut frames = 0;
        let mut disabled = 0;
        for l in data.lines().skip(1) {
            let v: Vec<_> = l.split(',').collect();
            let n = |i: usize| v[i].parse::<f64>().unwrap_or(f64::NAN);
            let t = n(0) as i32;
            let roll = n(1);
            let (speed, vy, travel, rate, accel) = if modern {
                (
                    n(3),
                    n(4),
                    if full { [n(29), n(30)] } else { [0., 0.] },
                    n(5),
                    n(7).is_finite().then(|| n(7)),
                )
            } else if first {
                pos.push_back((t, n(12), n(14)));
                while pos.front().unwrap().0 < t - 14 {
                    pos.pop_front();
                }
                let a = pos.iter().rev().find(|x| x.0 <= t - 5).and_then(|m| {
                    let b = pos.iter().rev().find(|x| x.0 <= m.0 - 5)?;
                    let d = (n(12) - m.1).atan2(n(14) - m.2) - (m.1 - b.1).atan2(m.2 - b.2);
                    Some(n(4) * d.sin() * 256. / (t - b.0) as f64)
                });
                (
                    n(4),
                    n(5),
                    [n(7), n(8)],
                    prev.map_or(0., |(i, r)| (roll - r) * 128. / (t - i).max(1) as f64),
                    a,
                )
            } else {
                (
                    n(7),
                    n(8),
                    [n(9), n(10)],
                    n(3),
                    Some(n(7) * (n(5) - n(2).to_radians().sin() * n(3).to_radians())),
                )
            };
            prev = Some((t, roll));
            let p = if modern && !full {
                Permit {
                    tick: t,
                    phase: "legacy",
                    gain: if v[6] == "true" { 1. } else { 0. },
                    loaded: 0,
                    az: 0.,
                }
            } else {
                gate.update(Motion {
                    tick: t,
                    travel,
                    vy,
                    roll,
                    pitch: n(2),
                })
            };
            let grounded = if modern && !full {
                p.gain > 0.
            } else {
                travel[0].max(travel[1]) > 0.08
                    && n(2).abs() < 50.
                    && p.phase != "air"
                    && p.phase != "uncertain"
            };
            let s = Sample {
                tick: t,
                roll,
                speed,
                rate,
                accel,
                grounded,
            };
            let cmd = std::array::from_fn(|i| {
                decide(&mut filters[i], s, AssistConfig::PRESETS[i], p)
                    .1
                    .abs()
            });
            if p.gain == 0. {
                assert_eq!(cmd, [0.; 3]);
                disabled += 1
            }
            if full && travel[0].max(travel[1]) < 0.045 {
                assert_eq!(n(28), 0.)
            }
            rows.push(Row {
                s,
                cmd,
                actual: if modern { n(28) } else { 0. },
            });
            frames += 1;
        }
        let mut i = 0;
        let mut turns = 0;
        let mut falls = 0;
        while i < rows.len() {
            let a = rows[i].s;
            if !a.grounded || a.roll.abs() < 45. || a.speed < 5. {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < rows.len()
                && rows[j].s.roll * a.roll.signum() > 44.
                && rows[j].s.tick - rows[j - 1].s.tick <= 6
            {
                j += 1
            }
            let r = &rows[i..j];
            i = j;
            let g: Vec<_> = r.iter().filter(|x| x.s.grounded).collect();
            if g.len() < 3 {
                continue;
            }
            let peak = g.iter().map(|x| x.s.roll.abs()).fold(0., f64::max);
            let cross = g.iter().find(|x| x.s.roll.abs() > 70.).map(|x| x.s.tick);
            let mph = g.iter().map(|x| x.s.speed).sum::<f64>() / g.len() as f64 * 15. / 22.;
            let actual = g.iter().filter(|x| x.actual != 0.).count();
            let mut leads = [
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ];
            let mut recent = [String::new(), String::new(), String::new()];
            let mut peaks = [0f64; 3];
            for k in 0..3 {
                peaks[k] = r.iter().map(|x| x.cmd[k]).fold(0., f64::max);
                if let Some(c) = cross {
                    let mut last = c;
                    for x in r.iter().rev().filter(|x| x.s.tick < c && x.cmd[k] > 0.) {
                        if last - x.s.tick > 19 {
                            break;
                        }
                        last = x.s.tick;
                    }
                    recent[k] = format!("{:.4}", (c - last) as f64 / 128.);
                }
                for (m, threshold) in [0., 1.].iter().enumerate() {
                    let w = r.iter().find(|x| x.cmd[k] > *threshold).map(|x| x.s.tick);
                    let lead = cross.zip(w).map(|(c, t)| (c - t) as f64 / 128.);
                    leads[3 * m + k] = lead.map(|l| format!("{l:.4}")).unwrap_or_default();
                    for h in [if modern { 0 } else { 1 }, 2] {
                        let b = &mut totals[h][m][k];
                        if cross.is_some() {
                            b.falls += 1;
                            if let Some(l) = lead.filter(|l| *l > 0.) {
                                b.warned += 1;
                                b.lead += l
                            }
                        } else {
                            b.recovered += 1;
                            b.touched += w.is_some() as usize
                        }
                    }
                }
            }
            turns += 1;
            falls += cross.is_some() as usize;
            writeln!(
                log,
                "{file},{kind},{},{},{peak:.2},{},{mph:.2},{actual},{},{:.5},{:.5},{:.5},{}",
                a.tick,
                g.last().unwrap().s.tick,
                cross.map(|c| c.to_string()).unwrap_or_default(),
                leads[..3].join(","),
                peaks[0],
                peaks[1],
                peaks[2],
                format!("{},{}", leads[3..].join(","), recent.join(","))
            )
            .unwrap();
        }
        println!("{file} frames {frames} off {disabled} turns {turns} crossed {falls}");
    }
    for (group, z) in ["velocity", "proxy", "combined"].iter().zip(totals) {
        for (m, y) in z.iter().enumerate() {
            for (name, x) in ["Light", "Normal", "Strong"].iter().zip(y) {
                print!("{group} >{m} {name} ");
                x.show()
            }
        }
    }
}
