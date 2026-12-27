use super::risk::*;
use std::io::Write;
pub fn replay(folder: &str) -> std::io::Result<()> {
    let mut out = std::fs::File::create("turns.csv")?;
    writeln!(out,"source,balance_source,first_tick,last_tick,peak_deg,70_tick,warning_tick,lead_ms,classification,slide,mean_speed_fps")?;
    for file in [
        "first", "spin1", "spin2", "assist1", "assist2", "roll1", "roll2", "roll3",
    ] {
        let input = std::fs::read_to_string(format!("{folder}/{file}.csv"))?;
        let mut rows = Vec::new();
        let mut filter = Filter::default();
        let mut prev: Option<(i32, f64)> = None;
        let mut pos = std::collections::VecDeque::<(i32, f64, f64)>::new();
        let kind = if file == "first" {
            "path"
        } else if file.starts_with("assist") {
            "unavailable"
        } else {
            "yaw proxy"
        };
        for line in input.lines().skip(1) {
            let v: Vec<f64> = line
                .split(',')
                .take_while(|x| !x.contains('"'))
                .map(|x| x.parse().unwrap_or(f64::NAN))
                .collect();
            if v.len() < 10 {
                continue;
            }
            let (t, r) = (v[0] as i32, v[1]);
            let rate = prev
                .filter(|(tick, _)| t > *tick && t - *tick <= 4)
                .map_or(0., |(tick, u)| (r - u) * 128. / (t - tick) as f64);
            prev = Some((t, r));
            let (speed, air, accel) = match kind {
                "path" => {
                    pos.push_back((t, v[12], v[14]));
                    while pos.front().unwrap().0 < t - 14 {
                        pos.pop_front();
                    }
                    let a = pos.iter().rev().find(|x| x.0 <= t - 5).and_then(|m| {
                        let b = pos.iter().rev().find(|x| x.0 <= m.0 - 5)?;
                        let h1 = (m.1 - b.1).atan2(m.2 - b.2);
                        let h2 = (v[12] - m.1).atan2(v[14] - m.2);
                        Some(v[4] * (h2 - h1).sin() * 256. / (t - b.0) as f64)
                    });
                    (v[4], v[7] < 0.045 && v[8] < 0.045, a)
                }
                "yaw proxy" => {
                    let cy = v[2].to_radians().sin();
                    let yaw = v[5] - cy * v[3].to_radians();
                    (v[7], v[9] < 0.045 && v[10] < 0.045, Some(v[7] * yaw))
                }
                _ => (v[3], false, None),
            };
            let s = Sample {
                tick: t,
                roll: r,
                rate,
                speed,
                accel,
                grounded: !air,
            };
            let risk = filter.step(s, super::AssistConfig::NORMAL);
            rows.push((s, risk));
        }
        let (mut n, mut hit, mut caught, mut extra) = (0, 0, 0, 0);
        let mut i = 0;
        while i < rows.len() {
            let s = rows[i].0;
            if s.roll.abs() < 45. || s.speed < 5. {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < rows.len()
                && rows[j].0.roll * s.roll.signum() > 44.
                && rows[j].0.tick - rows[j - 1].0.tick <= 6
            {
                j += 1
            }
            let turn = &rows[i..j];
            i = j;
            let peak = turn.iter().map(|x| x.0.roll.abs()).fold(0., f64::max);
            if peak < 45. || turn.len() < 3 {
                continue;
            }
            n += 1;
            let cross = turn.iter().find(|x| x.0.roll.abs() > 70.).map(|x| x.0.tick);
            let warn = turn.iter().find(|x| x.1.value > 0.40).map(|x| x.0.tick);
            let lead = cross.zip(warn).map(|(c, w)| (c - w) as f64 * 1000. / 128.);
            let early = lead.is_some_and(|v| v > 0.);
            if cross.is_some() {
                hit += 1;
                if early {
                    caught += 1
                }
            } else if warn.is_some() {
                extra += 1
            }
            let class = match (cross, warn) {
                (None, None) => "safe",
                (Some(_), Some(_)) if early => "fall risk",
                (None, Some(_)) => "warning - recovered",
                (Some(_), _) => "late or missed",
            };
            let mean = turn.iter().map(|x| x.0.speed).sum::<f64>() / turn.len() as f64;
            writeln!(
                out,
                "{file},{kind},{},{},{peak:.2},{},{},{},{class},unverified,{mean:.1}",
                s.tick,
                turn.last().unwrap().0.tick,
                cross.map(|x| x.to_string()).unwrap_or_default(),
                warn.map(|x| x.to_string()).unwrap_or_default(),
                lead.map(|x| format!("{x:.1}")).unwrap_or_default()
            )?;
        }
        println!(
            "{file} {kind} frames {} turns {n} >70 {hit} warned early {caught} extra {extra}",
            rows.len()
        );
    }
    Ok(())
}
