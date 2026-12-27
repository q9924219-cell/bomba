#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub tick: i32,
    pub roll: f64,
    pub speed: f64,
    pub rate: f64,
    pub accel: Option<f64>,
    pub grounded: bool,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Risk {
    pub balance: Option<f64>,
    pub excess: f64,
    pub ttc: f64,
    pub value: f64,
    pub command: f64,
}
#[derive(Default)]
pub struct Filter {
    last: Option<i32>,
    avg: Option<f64>,
    outward: f64,
    down: Option<i32>,
    lost: bool,
    command: f64,
    side: f64,
}
fn ramp(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
use super::AssistConfig;
impl Filter {
    pub fn step(&mut self, s: Sample, config: AssistConfig) -> Risk {
        let delta = self.last.map_or(1, |t| s.tick.saturating_sub(t));
        if !(1..=4).contains(&delta) {
            *self = Self::default()
        }
        self.last = Some(s.tick);
        let dt = delta.clamp(1, 4) as f64 / 128.;
        let side = s.roll.signum();
        let lean = s.roll.abs();
        let out = s.rate * side;
        if self.side != side {
            self.command = 0.;
            self.outward = 0.;
            self.side = side;
        }
        if lean < 45. {
            self.lost = false
        }
        if !s.grounded || s.speed < 5. {
            self.avg = None;
            self.command = 0.;
            self.outward = 0.;
            self.down = None;
            return Risk::default();
        }

        if lean > 70. {
            let start = *self.down.get_or_insert(s.tick);
            if s.tick - start >= 26 || lean > 75. && out > 0. {
                self.lost = true
            }
        } else {
            self.down = None
        }
        let alpha = 1. - (-dt / 0.10).exp();
        self.avg = s.accel.map(|a| {
            let a = a.clamp(-200., 200.);
            self.avg.map_or(a, |x| x + alpha * (a - x))
        });
        let balance = self.avg.map(|x| (x / 32.17).atan().to_degrees());
        let excess = balance.map_or(0., |b| (lean - b * side).max(0.));
        self.outward += (1. - (-dt / 0.035).exp()) * (out - self.outward);
        let growth = self.outward.max(0.);
        let ttc = if growth > 0.5 {
            (70. - lean).max(0.) / growth
        } else {
            f64::INFINITY
        };
        let mut r = Risk {
            balance,
            excess,
            ttc,
            ..Default::default()
        };
        if self.lost || out < 0. || lean < 1. || balance.is_none() || excess <= 2. {
            self.command = 0.;
            return r;
        }
        let AssistConfig {
            strength,
            window,
            limit,
        } = config;
        // Only spend authority on the part of the lean unsupported by the turn.
        let deficit = ramp((excess - 3.) / 17.);
        let urgency = ramp(1. - ttc / window);
        let rising = ramp(growth / 30.);
        let deep = ramp((lean - 43.) / 24.);
        // A normal turn entry can briefly lead the measured lateral acceleration.
        // Require a clearer imbalance there than in a sustained deep corner.
        let margin = 3. + (1. - ramp((lean - 52.) / 12.)) * 10. / strength;
        let sustained = deep * ramp((excess - margin) / 13.) * (0.075 + 0.55 * rising);
        let imminent = deficit * urgency * ramp((lean - 39.) / 10.) * ramp(growth / 9.);
        r.value = 1. - (1. - sustained) * (1. - imminent);
        self.command += alpha * (limit * r.value - self.command);
        self.command = self.command.min(limit);
        r.command = self.command;
        r
    }
}
#[test]
fn steady() {
    for sign in [1., -1.] {
        let mut f = Filter::default();
        for tick in 1..100 {
            let r = f.step(
                Sample {
                    tick,
                    roll: 63. * sign,
                    speed: 45.,
                    rate: 0.,
                    accel: Some(32.17 * 63f64.to_radians().tan() * sign),
                    grounded: true,
                },
                AssistConfig::NORMAL,
            );
            assert_eq!(r.value, 0.);
            assert_eq!(r.command, 0.);
        }
    }
}
#[test]
fn response() {
    let mut f = Filter::default();
    let mut s = Sample {
        tick: 1,
        roll: 57.,
        speed: 30.,
        rate: 40.,
        accel: Some(30.),
        grounded: true,
    };
    let a = f.step(s, AssistConfig::NORMAL);
    s.tick += 1;
    s.roll = 69.;
    let b = f.step(s, AssistConfig::NORMAL);
    assert!(b.command > a.command);
    s.tick += 1;
    s.roll = 72.;
    assert!(f.step(s, AssistConfig::NORMAL).command > 0.);
    s.tick += 1;
    s.roll = 76.;
    assert_eq!(f.step(s, AssistConfig::NORMAL).command, 0.);
    for (v, speed, g) in [(-5., 30., true), (60., 1., true), (100., 30., false)] {
        assert_eq!(
            Filter::default()
                .step(
                    Sample {
                        rate: v,
                        speed,
                        grounded: g,
                        roll: 66.,
                        ..s
                    },
                    AssistConfig::NORMAL
                )
                .command,
            0.
        )
    }
}
pub fn correction(s: Sample, r: Risk) -> f64 {
    let Some(b) = r.balance else { return 0. };
    let side = s.roll.signum();
    let out = s.rate * side;
    if !s.grounded
        || s.speed < 5.
        || out < 0.
        || r.command <= 0.
        || !out.is_finite()
        || out.abs() > 220.
    {
        return 0.;
    }
    let deficit = s.roll.abs() - b * side;
    // No angle lock. Take out excess roll first, then cap the return to the equilibrium lean.
    if deficit <= 2. {
        return 0.;
    }
    let returning = ((deficit - 2.) * 9.).clamp(0., 110.);
    let damp = out.max(0.) * ramp(r.command / 42.);
    // Suppress sub-resolution chatter without a risk threshold or a step at onset.
    let delta = (damp + r.command.min(returning)).min(65.);
    -side * delta * ramp((delta - 0.05) / 0.15)
}
#[test]
fn bounded() {
    let s = Sample {
        tick: 1,
        roll: 67.,
        speed: 20.,
        rate: 110.,
        accel: Some(30.),
        grounded: true,
    };
    let r = Risk {
        balance: Some(43.),
        command: 90.,
        ..Default::default()
    };
    assert_eq!(correction(s, r), -65.);
    assert_eq!(correction(Sample { rate: -1., ..s }, r), 0.);
    assert_eq!(
        correction(
            Sample {
                grounded: false,
                ..s
            },
            r
        ),
        0.
    );
    assert_eq!(
        correction(
            Sample { rate: 0., ..s },
            Risk {
                balance: Some(67.),
                ..r
            }
        ),
        0.
    );
}

#[test]
fn levels_and_recovery() {
    let s = Sample {
        tick: 1,
        roll: 68.,
        rate: 40.,
        speed: 35.,
        accel: Some(0.),
        grounded: true,
    };
    for (k, window, cap) in [(0.8, 0.25, 40.), (1., 0.4, 70.), (1.25, 0.6, 110.)] {
        let k = AssistConfig::preset(k);
        assert_eq!((k.window, k.limit), (window, cap));
        let mut f = Filter::default();
        let mut prev = 0.;
        for tick in 1..150 {
            let r = f.step(Sample { tick, ..s }, k);
            assert!(r.command >= prev && r.command <= cap && correction(s, r).abs() <= 65.);
            prev = r.command;
        }
        assert!(prev > cap * 0.9);
        for rate in [-0.001, -20.] {
            assert_eq!(
                f.step(
                    Sample {
                        tick: 150,
                        rate,
                        ..s
                    },
                    k
                )
                .command,
                0.
            );
        }
        let mut f = Filter::default();
        let a = f.step(Sample { roll: 46., ..s }, k);
        assert!(a.value < 0.4 && a.command > 0.);
        let mut f = Filter::default();
        for tick in 1..150 {
            let a = f.step(
                Sample {
                    tick,
                    rate: 0.,
                    ..s
                },
                k,
            );
            assert!(a.command > 0. && a.command < 9.);
        }
    }
}
