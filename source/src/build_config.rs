// Starting estimates only. These rules are never used to evaluate recorded rides.
// Memory order, fork followed by shock.
pub const MX: [f64; 13] = [
    90., 63., 75., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
];
pub const HYBRID: [f64; 13] = [
    92., 75., 85., 60., 100., 45., 85., 85., 70., 89., 88., 50., 80.,
];
pub const SX: [f64; 13] = [
    92., 75., 85., 60., 100., 45., 85., 85., 70., 90., 88., 50., 80.,
];
pub const SMALL_PRELOAD: f64 = 65.;

// Estimated points, applied only in Build for me. Indices follow memory order.
// Keep fractional contributions through summation, round only the final step.
use mx_tuner::tune::{
    conditions::Conditions,
    full::{Style, Track},
};
pub fn points(t: Track, style: Style, sand: bool, c: &Conditions) -> [f64; 13] {
    let mut scores = [0f64; 13];
    let mut add = |scale: f64, entries: &[(usize, i8)]| {
        for &(i, v) in entries {
            scores[i] += scale * v as f64
        }
    };
    let sx = t == Track::SX;
    let level = |i: usize| {
        if sx == c.sx && c.visible(t, i) {
            c.v[i]
        } else {
            0
        }
    };
    let share = |i: usize, neutral: usize, top: usize| {
        level(i).saturating_sub(neutral) as f64 / (top - neutral) as f64
    };
    let hsc_down = &[(0, -3), (7, -3)];
    if level(1) == 1 {
        add(1., hsc_down)
    }
    add(share(1, 1, 5), &[(0, 5), (7, 5), (2, -6), (9, -6)]);
    add(share(2, 1, 5), &[(1, 5), (8, 5), (3, 3), (10, 3), (12, 3)]);
    if sx {
        let size = share(3, 1, 5);
        add(
            size * (1. + 0.5 * share(10, 0, 3)),
            &[(0, 5), (1, 5), (8, 4), (9, -5)],
        );
        if level(4) == 3 {
            add(1., &[(0, 4), (9, -4)])
        }
        match level(5) {
            1 => add(1., &[(1, 4), (4, 4), (11, 4), (9, -3)]),
            3 => add(1., &[(6, 4), (3, 4), (10, 4)]),
            _ => (),
        }
    } else {
        if level(9) == 1 {
            add(1., hsc_down)
        }
        add(
            share(9, 2, 4),
            &[(0, 5), (7, 5), (1, 2), (8, 2), (2, 2), (9, 2)],
        );
        add(share(8, 1, 5), &[(1, 4), (8, 4), (4, 3), (11, 3)]);
        add(share(6, 1, 5), &[(0, 3), (1, 3), (2, -6)]);
        add(share(7, 1, 5), &[(7, 3), (9, -6)]);
        match level(12) {
            1 => add(1., &[(1, 2), (8, 2)]),
            3 => add(1., &[(0, -5), (7, -5)]),
            _ => (),
        }
        if level(13) == 3 {
            add(1., &[(2, -4), (9, -4), (3, -4), (10, -4)])
        }
        add(share(14, 1, 4), &[(1, 3), (8, 3), (3, -3), (10, -3)]);
    }
    let [size, amount, faces, land, short, turns, firm, handling] = if sx {
        [7, 6, 11, 8, 12, 9, 13, 14]
    } else {
        [3, 4, 10, 5, 11, 15, 16, 17]
    };
    add(
        share(size, 0, 4),
        &[(4, 5), (11, 5), (1, 5), (8, 5), (6, 6)],
    );
    add(
        share(amount, 0, 4),
        &[(1, 4), (8, 4), (3, 3), (10, 3), (6, 3)],
    );
    add(share(faces, 1, 3), &[(8, 5), (9, 4)]);
    add(
        share(land, 2, if sx { 3 } else { 4 }),
        &[(1, 5), (8, 5), (4, 3), (11, 3), (6, 5)],
    );
    add(
        share(short, 1, 3),
        &[(0, 4), (7, 4), (4, 3), (11, 3), (6, 5)],
    );
    if level(turns) == 1 {
        add(1., &[(1, -3)])
    }
    add(share(turns, 2, 4), &[(1, 4), (8, 4), (4, 2), (11, 2)]);
    if sand {
        add(1., &[(1, 5), (8, 5), (4, 4), (11, 4), (2, -5), (9, -5)])
    }
    match style {
        Style::Practice => (),
        Style::Qualifying => add(1., &[(0, 2), (7, 2), (1, 3), (8, 3)]),
        Style::Consistent => add(1., &[(0, -3), (7, -3), (1, -2), (8, -2)]),
        Style::Charge => add(1., &[(1, 5), (8, 5), (4, 4), (11, 4), (6, 4)]),
    }
    if level(firm) > 0 {
        add(
            (level(firm) as f64 - 3.) / 2.,
            &[(0, 6), (7, 6), (1, 5), (8, 5), (4, 5), (11, 5)],
        )
    }
    if matches!(level(handling), 1 | 2) {
        add(
            (3 - level(handling)) as f64 / 2.,
            &[(1, -3), (5, -4), (12, 4)],
        )
    }
    add(share(handling, 3, 5), &[(5, 4), (12, -4), (3, 3), (10, 3)]);
    scores.map(|p| p.clamp(-10., 10.))
}

// Game-only bike estimates. These are list positions, not track points.
// Main controls precede any correction to the linked controls.
pub const BIKE_CAP: i8 = 2;
pub const QUALIFIED_SECONDS: f64 = 60.;
pub fn supported(b: &str) -> bool {
    matches!(b, "fc450(2017)" | "250sxf(2018)" | "rm125")
}
pub fn bike_steps(b: &str, t: Track, style: Style, c: &Conditions, normal: bool) -> [i8; 13] {
    let sx = t == Track::SX;
    let v = |i: usize| {
        if c.sx == sx && c.visible(t, i) {
            c.v[i]
        } else {
            0
        }
    };
    let landing = if sx {
        v(7) >= 3 || v(8) == 3
    } else {
        v(3) >= 3 || v(5) == 4
    };
    let charge = style == Style::Charge;
    let rough = v(1) >= 3;
    let mut a = [0i8; 13];
    match b {
        "fc450(2017)" => {
            a[8] = landing as i8 + (!sx && v(7) >= 4) as i8 + charge as i8;
            a[1] = (!sx && v(6) >= 4) as i8;
        }
        "250sxf(2018)" => {
            if normal && !landing {
                a[1] = -1;
                if !charge {
                    a[8] = -1
                }
            }
            if rough {
                a[2] = -1;
                a[9] = -1
            }
        }
        "rm125" => {
            if normal {
                a[1] = -2;
                if v(2) < 4 && v(if sx { 9 } else { 15 }) != 4 {
                    a[8] = -1
                }
                if !landing {
                    a[4] = -1;
                    a[11] = -1
                }
                if !(if sx { v(3) >= 4 } else { v(9) >= 3 }) {
                    a[3] = -1;
                    a[10] = -1
                }
            }
            if !sx && v(6) >= 2 {
                a[2] = -1
            }
            if rough {
                a[0] = -1;
                a[7] = -1
            }
        }
        _ => (),
    }
    a.map(|n| n.clamp(-BIKE_CAP, BIKE_CAP))
}
pub fn bike_points(b: &str, t: Track, style: Style, sand: bool, c: &Conditions) -> [f64; 13] {
    let mut p = points(t, style, sand, c);
    if b == "rm125" && t != Track::SX && !c.sx && c.v[6] >= 2 {
        // Remove only the braking contribution, before saturation.
        let mut other = c.clone();
        other.v[6] = 0;
        p[1] = points(t, style, sand, &other)[1];
    }
    p
}
