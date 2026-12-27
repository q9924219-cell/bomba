//! All modes share the same last veto. No contact cache is used.
use super::risk::{correction, Filter, Risk, Sample};
use super::AssistConfig;
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub tick: i32,
    pub travel: [f64; 2],
    pub vy: f64,
    pub roll: f64,
    pub pitch: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Permit {
    pub tick: i32,
    pub phase: &'static str,
    pub gain: f64,
    pub az: f64,
    pub loaded: u8,
}
#[derive(Default)]
pub struct Gate {
    last: Option<Motion>,
    loaded: u8,
    ramp: u8,
    ready: bool,
    fade: f64,
    fallen: bool,
    side_since: Option<i32>,
    ballistic_ticks: u8,
}
impl Gate {
    pub fn update(&mut self, x: Motion) -> Permit {
        let prev = self.last.replace(x);
        let dt = prev.map_or(0, |p| x.tick.saturating_sub(p.tick));
        let valid = (1..=2).contains(&dt);
        let az = if valid {
            (x.vy - prev.unwrap().vy) * 128. / dt as f64
        } else {
            f64::NAN
        };
        let mut p = Permit {
            tick: x.tick,
            phase: "uncertain",
            gain: 0.,
            az,
            loaded: 0,
        };
        let [f, b] = x.travel;
        let low = f < 0.045 && b < 0.045;
        let free = (az + 32.17).abs() <= 12.;
        let side = x.roll.abs() > 70.;
        if x.roll.abs() < 30. {
            self.fallen = false
        }
        if side && !free && (f.max(b) > 0.08 || x.vy.abs() < 2.) {
            let since = *self.side_since.get_or_insert(x.tick);
            if x.tick.saturating_sub(since) >= 26 || (low && x.vy.abs() < 1.5 && x.roll.abs() > 75.)
            {
                self.fallen = true;
            }
        } else {
            self.side_since = None
        }
        let invalid = ![x.vy, x.pitch, x.roll, f, b].iter().all(|v| v.is_finite());
        self.ballistic_ticks = if valid && free {
            self.ballistic_ticks.saturating_add(1)
        } else {
            0
        };
        // At takeoff the chassis can be ballistic before the springs finish extending.
        // A single light wheel alone is not evidence of flight.
        let unloading = prev.is_some_and(|q| q.travel[0] - f > 0.005 && q.travel[1] - b > 0.005);
        let suspect = free
            && (f.max(b) <= 0.08
                || self.ballistic_ticks >= 4 && (x.vy.abs() > 4. || f.max(b) < 0.16)
                || (x.vy > 7.
                    && (self.fade < 1. || unloading || f.min(b) < 0.045 && x.pitch < -6.))
                || (!self.ready && self.loaded == 0 && f.max(b) < 0.16));

        if !valid || invalid || low || self.fallen || suspect || x.pitch.abs() >= 50. {
            self.ready = false;
            self.loaded = 0;
            self.ramp = 0;
            self.fade = 1.;
            p.phase = if self.fallen {
                "fallen"
            } else if low && free {
                "air"
            } else {
                "uncertain"
            };
            return p;
        }
        if !self.ready {
            if dt != 1 || f.max(b) <= 0.08 {
                self.loaded = 0
            }
            if f.max(b) > 0.08 {
                self.loaded += 1
            }
            p.loaded = self.loaded;
            p.phase = "landing";
            if self.loaded >= 6 {
                self.ready = true;
            }
            return p;
        }
        if self.ramp < 20 && f.max(b) <= 0.08 {
            self.ready = false;
            self.loaded = 0;
            self.ramp = 0;
            self.fade = 1.;
            return p;
        }
        self.ramp = (self.ramp + 1).min(20);
        let v = self.ramp as f64 / 20.;
        let mut gain = v * v * (3. - 2. * v);
        let last = prev.unwrap();
        let df = (last.travel[0] - f) * 128. / dt as f64;
        let db = (last.travel[1] - b) * 128. / dt as f64;
        // Estimate time until both ends unload on the upward face.
        let releasing = df > 0.8 && db > 0.8;
        let staggered = (f < 0.045 && db > 0.8) || (b < 0.045 && df > 0.8);
        let face = x.vy > 5. && (releasing || (staggered && (self.fade < 1. || x.vy > 10.)));
        if face {
            let remaining =
                ((f - 0.045).max(0.) / df.max(0.8)).max((b - 0.045).max(0.) / db.max(0.8));
            let margin = if x.vy > 10. { 0.115 } else { 0.035 };
            self.fade = self.fade.min(((remaining - margin) / 0.105).clamp(0., 1.));
            if staggered && (free || x.vy > 10.) {
                self.fade = 0.;
            }
        } else if self.fade < 1.
            && x.vy > 4.
            && (f.max(b) < 0.16 || (df >= 0. || db >= 0.) && f.min(b) < 0.045)
        {
            self.fade = 0.;
        } else {
            self.fade = (self.fade + 0.05).min(1.)
        }
        gain *= self.fade;
        p.loaded = 6;
        p.gain = gain;
        p.phase = if self.fade < 1. {
            "takeoff"
        } else if self.ramp < 20 {
            "ramp"
        } else {
            "ground"
        };
        p
    }
}
pub fn decide(f: &mut Filter, mut s: Sample, config: AssistConfig, p: Permit) -> (Risk, f64) {
    if p.tick != s.tick || p.gain <= 0. || !p.gain.is_finite() {
        *f = Filter::default();
        return (Risk::default(), 0.);
    }
    s.grounded = true;
    let r = f.step(s, config);
    let out = s.roll.signum() * s.rate;
    if p.phase == "ramp" && (out < 4. || r.excess <= 3. || r.value <= 0.4) {
        *f = Filter::default();
        return (r, 0.);
    }
    (r, correction(s, r) * p.gain)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame(i: i32, a: f64, b: f64, vy: f64) -> Motion {
        Motion {
            tick: i,
            travel: [a, b],
            vy,
            roll: 63.,
            pitch: 0.,
        }
    }
    fn ground() -> Gate {
        let mut g = Gate::default();
        for i in 0..42 {
            g.update(frame(i, 0.4, 0.5, 0.));
        }
        g
    }
    #[test]
    fn instant_veto_and_bounce() {
        for level in [0.8, 1., 1.25] {
            let mut g = ground();
            let mut f = Filter::default();
            let mut s = Sample {
                tick: 0,
                roll: 65.,
                rate: 80.,
                speed: 35.,
                accel: Some(0.),
                grounded: true,
            };
            let mut last = 0.;
            for i in 42..55 {
                s.tick = i;
                last = decide(
                    &mut f,
                    s,
                    AssistConfig::preset(level),
                    g.update(frame(i, 0.4, 0.4, 0.)),
                )
                .1
            }
            assert_ne!(last, 0.);
            let p = g.update(frame(55, 0.02, 0.04, -0.25));
            s.tick = 55;
            assert_eq!(p.phase, "air");
            assert_eq!(decide(&mut f, s, AssistConfig::preset(level), p).1, 0.);
            for i in 56..62 {
                assert_eq!(g.update(frame(i, 0.09, 0., 0.)).gain, 0.)
            }
            let p = g.update(frame(62, 0.15, 0., 0.));
            assert!(p.gain > 0. && p.gain < 0.02);
            s.tick = 62;
            s.rate = 0.;
            assert_eq!(decide(&mut f, s, AssistConfig::preset(level), p).1, 0.);
            assert_eq!(g.update(frame(63, 0., 0., 0.)).gain, 0.);
            for i in 64..70 {
                assert_eq!(g.update(frame(i, 0., 0.3, 0.)).gain, 0.)
            }
            for i in 70..89 {
                assert!(g.update(frame(i, 0., 0.3, 0.)).gain < 1.)
            }
            assert_eq!(g.update(frame(89, 0., 0.3, 0.)).gain, 1.);
        }
    }
    #[test]
    fn loaded_whoops_and_turns() {
        let mut g = ground();
        for i in 42..500 {
            let (a, b) = if i % 2 == 0 { (0., 0.35) } else { (0.6, 0.01) };
            assert_eq!(g.update(frame(i, a, b, 0.)).gain, 1.)
        }
    }
    #[test]
    fn grounded_bumps() {
        let mut g = ground();
        for i in 42..1200 {
            let a = (i as f64 * 0.22).sin();
            let b = (i as f64 * 0.22 - 1.8).sin();
            let p = g.update(frame(i, 0.26 + 0.25 * a, 0.41 + 0.18 * b, 3.5 * a));
            assert_eq!(p.gain, 1.);
        }
    }
    #[test]
    fn takeoff() {
        let mut g = ground();
        let mut last = 1.;
        for i in 42..56 {
            let v = 0.4 - 0.025 * (i - 41) as f64;
            let p = g.update(frame(i, v, v, 15.));
            assert!(p.gain <= last);
            last = p.gain
        }
        assert_eq!(last, 0.)
    }
    #[test]
    fn spring_delay_does_not_rearm_a_scrub() {
        let mut g = ground();
        for i in 42..68 {
            let mut x = frame(
                i,
                0.01,
                0.30 - 0.006 * (i - 42) as f64,
                15. - 0.25 * (i - 42) as f64,
            );
            x.pitch = -12.;
            if i > 42 {
                assert_eq!(g.update(x).gain, 0.)
            } else {
                g.update(x);
            }
        }
    }
    #[test]
    fn fork_extends_first() {
        let mut g = ground();
        for (i, (f, b)) in [
            (0.29, 0.4),
            (0.16, 0.32),
            (0.04, 0.26),
            (0.01, 0.22),
            (0.012, 0.17),
            (0.011, 0.13),
            (0.01, 0.05),
            (0.01, 0.02),
        ]
        .into_iter()
        .enumerate()
        {
            let p = g.update(frame(42 + i as i32, f, b, 39. - 0.25 * i as f64));
            if i >= 2 {
                assert_eq!(p.gain, 0.)
            }
        }
    }
    #[test]
    fn side_and_gaps() {
        let mut g = ground();
        assert_eq!(g.update(frame(44, 0., 0., 0.)).phase, "uncertain");
        let mut x = frame(45, 0., 0., 0.);
        x.roll = 80.;
        assert_eq!(g.update(x).phase, "fallen");
        for i in [46, 47, 48, 50, 51, 52, 53, 54] {
            assert_eq!(g.update(frame(i, 0.2, 0.1, 0.)).gain, 0.)
        }
    }
}
