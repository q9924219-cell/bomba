use std::f64::consts::PI;
pub type V = [f64; 3];
pub type Q = [f64; 4];
pub type R = [f64; 12];
pub fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn rot(r: R, v: V) -> V {
    std::array::from_fn(|i| (0..3).map(|j| r[4 * i + j] * v[j]).sum())
}
pub fn local(pos: V, chassis: V, r: R) -> V {
    let d = sub(pos, chassis);
    std::array::from_fn(|i| (0..3).map(|j| r[4 * j + i] * d[j]).sum())
}
fn conj([w, x, y, z]: Q) -> Q {
    [w, -x, -y, -z]
}
fn mul([w, x, y, z]: Q, [a, b, c, d]: Q) -> Q {
    [
        w * a - x * b - y * c - z * d,
        w * b + x * a + y * d - z * c,
        w * c + y * a + z * b - x * d,
        w * d + z * a + x * c - y * b,
    ]
}
pub fn fork(a: V, ra: R, b: V, rb: R, axis: V, offset: V, range: f64) -> f64 {
    -dot(rot(ra, axis), sub(sub(a, rot(rb, offset)), b)) / range
}
pub fn rear_raw(a: Q, b: Q, reference: Q, axis: V, reverse: bool, range: f64) -> f64 {
    let [w, x, y, z] = mul(mul(conj(a), b), conj(reference));
    let v = [x, y, z];
    let mut angle = 2.
        * dot(v, v)
            .sqrt()
            .atan2(if dot(v, axis) < 0. { -w } else { w });
    if angle > PI {
        angle -= 2. * PI
    }
    if reverse {
        angle = -angle
    }
    angle / range
}
#[cfg(test)]
mod tests {
    use super::*;
    const ID: R = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    const ONE: Q = [1., 0., 0., 0.];
    const X: V = [1., 0., 0.];
    fn q(a: f64) -> Q {
        [(a / 2.).cos(), (a / 2.).sin(), 0., 0.]
    }
    #[test]
    fn slider() {
        for d in [0., 0.25, 1., 1.01] {
            assert!((fork([2. - d, 0., 0.], ID, X, ID, X, X, 1.) - d).abs() < 1e-12)
        }
    }
    #[test]
    fn rotated() {
        let r = [0., -1., 0., 0., 1., 0., 0., 0., 0., 0., 1., 0.];
        assert_eq!(local([1., 1., 0.], X, r), X);
        assert_eq!(fork([0., -1., 0.], r, [0.; 3], ID, X, [0.; 3], 2.), 0.5)
    }
    #[test]
    fn raw_range() {
        for (angle, raw, display) in [(-0.1, -0.2, 0.), (0.2, 0.4, 0.4), (0.6, 1.2, 1.)] {
            let v = rear_raw(ONE, q(angle), ONE, X, false, 0.5);
            assert!((v - raw).abs() < 1e-12);
            assert!((rear_display(v) - display).abs() < 1e-12);
        }
    }
    #[test]
    fn hinge() {
        for (angle, expected) in [(-0.3, 0.), (0., 0.), (0.25, 0.5), (0.5, 1.), (0.7, 1.)] {
            for sign in [-1., 1.] {
                let b = q(angle + 0.3).map(|v| v * sign);
                assert!(
                    (rear_display(rear_raw(q(0.1), b, q(0.2), X, false, 0.5)) - expected).abs()
                        < 1e-10
                )
            }
        }
    }
    #[test]
    fn reversed() {
        assert!((rear_raw(ONE, q(-0.2), ONE, X, true, 0.4) - 0.5).abs() < 1e-12)
    }
}
pub fn rear_display(raw: f64) -> f64 {
    raw.clamp(0., 1.)
}
