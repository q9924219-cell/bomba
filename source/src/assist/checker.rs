#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key(pub u32, pub u64, pub [u8; 32], pub i32);
#[derive(Clone, Copy)]
pub(super) struct Proof(Key);
impl Proof {
    pub(super) fn process(self, pid: u32, stamp: u64) -> bool {
        self.0 .0 == pid && self.0 .1 == stamp
    }
    pub(super) fn matches(self, key: Key) -> bool {
        self.0 == key
    }
}
pub(super) enum Result {
    Checking(usize),
    Turns,
    Pass(Proof),
    Fail,
}
#[derive(Default)]
pub(super) struct Checker {
    prev: Option<(i32, f64, f64)>,
    n: usize,
    xx: f64,
    yy: f64,
    xy: f64,
}
impl Checker {
    pub(super) fn push(
        &mut self,
        key: Key,
        t: i32,
        phase: &str,
        speed: f64,
        pitch: f64,
        roll: f64,
        rate: f64,
    ) -> Result {
        if phase == "ground"
            && speed.is_finite()
            && speed >= 5.
            && pitch.abs() < 40.
            && roll.abs() < 60.
            && rate.is_finite()
        {
            if let Some((u, r, v)) = self.prev.replace((t, roll, rate)) {
                if u.checked_add(1) == Some(t) {
                    let x = (roll - r) * 128.;
                    let y = (rate + v) * 0.5;
                    self.xx += x * x;
                    self.yy += y * y;
                    self.xy += x * y;
                    self.n += 1;
                }
            }
        } else {
            self.prev = None
        }
        if self.n < 384 {
            return Result::Checking(self.n * 100 / 384);
        }
        if self.yy < 100. * self.n as f64 {
            return Result::Turns;
        }
        if (0.95..=1.05).contains(&(self.xy / self.yy))
            && self.xy / (self.xx * self.yy).sqrt() >= 0.98
        {
            Result::Pass(Proof(key))
        } else {
            Result::Fail
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const KEY: Key = Key(7, 123, [1; 32], 4);
    fn run(scale: f64, gap: i32, phase: &str, other: bool) -> Result {
        let mut c = Checker::default();
        let mut last = Result::Turns;
        for i in 0..=384 {
            let v = i as f64 * 0.05;
            last = c.push(
                KEY,
                i * gap,
                phase,
                10.,
                0.,
                scale * 4. * v.sin(),
                if other {
                    25.6 * v.sin()
                } else {
                    25.6 * v.cos()
                },
            );
        }
        last
    }
    #[test]
    fn scoped_pass() {
        let Result::Pass(p) = run(1., 1, "ground", false) else {
            panic!()
        };
        assert!(p.matches(KEY));
        for k in [
            Key(8, 123, [1; 32], 4),
            Key(7, 124, [1; 32], 4),
            Key(7, 123, [2; 32], 4),
            Key(7, 123, [1; 32], 5),
        ] {
            assert!(!p.matches(k))
        }
    }
    #[test]
    fn reject_bad_motion() {
        for x in [-1., 0.8, 1.2] {
            assert!(matches!(run(x, 1, "ground", false), Result::Fail))
        }
        assert!(matches!(run(1., 1, "ground", true), Result::Fail));
        for x in [
            run(f64::NAN, 1, "ground", false),
            run(1., 2, "ground", false),
            run(1., 1, "landing", false),
        ] {
            assert!(matches!(x, Result::Checking(0)))
        }
        let mut c = Checker::default();
        for t in 0..500 {
            assert!(matches!(
                c.push(KEY, t, "ground", 6., 0., 0., 0.),
                Result::Checking(_) | Result::Turns
            ));
        }
    }
}
