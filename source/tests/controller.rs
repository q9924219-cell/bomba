use mx_tuner::assist::{air, risk::*, AssistConfig};
#[test]
fn original_presets() {
    let mut lines = include_str!("controller-golden.txt").lines();
    for k in AssistConfig::PRESETS {
        let mut f = Filter::default();
        let mut gate = air::Gate::default();
        for tick in 1..=512 {
            let sign = if tick < 257 { 1. } else { -1. };
            let roll = sign * (43. + (tick % 128) as f64 * 0.27);
            let rate = sign
                * (if tick % 37 < 5 {
                    -5.
                } else {
                    (tick % 19) as f64 * 4.
                });
            let air = (152..180).contains(&tick);
            let p = gate.update(air::Motion {
                tick,
                travel: if air { [0.01; 2] } else { [0.35, 0.41] },
                vy: if air { -(tick as f64) * 0.25 } else { 0. },
                roll,
                pitch: 0.,
            });
            let s = Sample {
                tick,
                roll,
                speed: 45.,
                rate,
                accel: Some(sign * (tick % 31) as f64),
                grounded: p.gain > 0.,
            };
            let (r, a) = air::decide(&mut f, s, k, p);
            assert_eq!(
                lines.next().unwrap(),
                format!(
                    "{:016x} {:016x} {:016x}",
                    r.value.to_bits(),
                    r.command.to_bits(),
                    a.to_bits()
                )
            );
        }
    }
}
