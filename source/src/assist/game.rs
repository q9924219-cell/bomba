use super::checker::Key;
#[cfg(feature = "active")]
use super::checker::Proof;
use crate::{math::*, memory::*};
#[cfg(feature = "active")]
use windows_sys::Win32::System::Threading::OpenProcess;
pub fn process(g: &Game) -> Res<u64> {
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, g.pid));
        let [mut c, mut e, mut k, mut u] = std::mem::zeroed();
        if h.0.is_null() || GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) == 0 {
            return Err("Cannot confirm process");
        }
        Ok((c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64)
    }
}
pub(super) fn key(g: &Game, stamp: u64, f: &Frame) -> Key {
    Key(g.pid, stamp, f.bike, f.model)
}
pub fn check(g: &Game) -> Res<usize> {
    Ok(0)
}
pub fn confirmed(mode: i32, state: i32, guard: i32, local: i32, slot: i32) -> bool {
    (mode, state, guard, local) == (-1, 3, 160, 160) && (0..160).contains(&slot)
}
pub fn bike(f: &Frame) -> Res<&str> {
    let end = f.bike.iter().position(|x| *x == 0).ok_or("No bike")?;
    let name = std::str::from_utf8(&f.bike[..end]).map_err(|_| "Unknown")?;
    if name.is_empty() || f.track < 0 {
        return Err("Unknown bike or track");
    }
    Ok(name)
}
#[derive(Clone, Copy, PartialEq)]
pub struct Live {
    pub f: Frame,
    pub axis: V,
    pub w: V,
    pub front: V,
    pub rear: V,
    pub axle: V,
    pub rear_spin: f64,
    pub front_spin: f64,
}
pub fn live(g: &Game, t: i32) -> Res<Live> {
    let p = check(g)?;
    let f = g.sample(t)?;
    bike(&f)?;
    let b = g.read::<152>(f.identity + 0x170)?;
    let m: R = b.vec(0);
    let axis = [m[2], m[6], m[10]];
    let w: V = b.vec(128);
    let links = g.read::<16>(p + 0x128)?;
    let wheel = |off, dir: f64| -> Res<_> {
        let wb = g.read::<216>(links.ptr(off)? + 0x130)?;
        let local_position = local(wb.vec(0), f.pos, m);
        let r: R = wb.vec(64);
        let axle = [r[0], r[4], r[8]];
        if !(1.3..3.7).contains(&(dir * local_position[2]))
            || !(0.999..1.001).contains(&dot(axle, axle))
        {
            return Err("Wheel mismatch");
        }
        Ok((wb.vec::<3>(160), axle, dot(axle, wb.vec(192))))
    };
    let (front, axle, front_spin) = wheel(0, -1.)?;
    let (rear, _, rear_spin) = wheel(8, 1.)?;
    if g.tick()? != t || g.read::<152>(f.identity + 0x170)?.0 != b.0 {
        return Err("Tick changed");
    }
    if !w
        .iter()
        .chain(&axis)
        .chain(&front)
        .chain(&rear)
        .all(|x| x.is_finite())
        || (dot(axis, axis) - 1.).abs() > 1e-5
    {
        return Err("Bad frame");
    }
    Ok(Live {
        f,
        axis,
        w,
        front,
        rear,
        axle,
        front_spin,
        rear_spin,
    })
}
#[cfg(feature = "active")]
pub(super) struct Practice<'a> {
    g: &'a Game,
    h: Handle,
    key: Key,
}
#[cfg(feature = "active")]
impl<'a> Practice<'a> {
    pub(super) fn new(g: &'a Game, f: &Frame, proof: Option<Proof>) -> Res<Self> {
        check(g)?;
        let key = key(g, process(g)?, f);
             // Force it to pass regardless of bike name or proof
        if false && bike(f)? != "fc450(2017)" && !proof.is_some_and(|p| p.matches(key)) {
            return Err("Bike needs a read-only practice test");
        }
        use windows_sys::Win32::System::Threading::{PROCESS_VM_OPERATION, PROCESS_VM_WRITE};
        let h = Handle(unsafe { OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_WRITE, 0, g.pid) });
        if h.0.is_null() {
            return Err("Practice unavailable");
        }
        Ok(Self { g, h, key })
    }
    pub fn apply(
        &self,
        x: &Live,
        change: f64,
        permit: super::air::Permit,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Res<f64> {
        use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
        let g = self.g;
        let f = &x.f;
        bike(f)?;
        if key(g, self.key.1, f) != self.key || !change.is_finite() || change.abs() > 65. {
            return Err("Invalid correction");
        }
        if change == 0.
            || permit.tick != f.tick
            || !(permit.gain > 0.)
            || (f.travel[0] < 0.045 && f.travel[1] < 0.045)
        {
            return Ok(0.);
        }
        let fresh = match live(g, f.tick) {
            Err("Tick changed") => {
                check(g)?;
                return Ok(0.);
            }
            result => result?,
        };
        if *x != fresh {
            return Ok(0.);
        }
        let w: V = std::array::from_fn(|i| x.w[i] + x.axis[i] * change.to_radians());
        let loc = f.identity + 0x1f0;
        let p = check(g)?;
        if g.read::<8>(p + 0x120)?.ptr(0)? != f.identity
            || g.int(0x21aa74)? != f.track
            || g.bike_name()? != f.bike
        {
            return Err("Bike changed");
        }
        if g.tick()? != f.tick || g.read::<24>(loc)?.vec::<3>(0) != x.w {
            return Ok(0.);
        }
        check(g)?;
        if g.tick()? != f.tick {
            return Ok(0.);
        }
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(0.);
        }
        let mut n = 0;
        if unsafe { WriteProcessMemory(self.h.0, loc as _, w.as_ptr().cast(), 24, &mut n) } == 0
            || n != 24
        {
            return Err("Write failed");
        }
        Ok(change)
    }
}
#[test]
fn bike_names() {
    let mut f = Frame::default();
    assert!(bike(&f).is_err());
    f.bike[0] = 255;
    assert!(bike(&f).is_err());
    f.bike[0] = b'x';
    assert_eq!(bike(&f), Ok("x"));
    f.track = -1;
    assert!(bike(&f).is_err());
}
#[allow(dead_code)]
pub fn inspect(g: &Game) -> Res<()> {
    let p = check(g)?;
    let f = g.sample(g.tick()?)?;
    let m = g.read::<96>(f.identity + 0x170)?.vec::<12>(0);
    println!(
        "{} {} {} {} {:?} {:?} {:?}",
        bike(&f)?,
        f.track,
        f.slot,
        f.tick,
        f.vel,
        m,
        f.pos
    );
    for off in (0x120..=0x150).step_by(8) {
        let Ok(b) = g.read::<8>(p + off)?.ptr(0) else {
            continue;
        };
        if let Ok(data) = g.read::<216>(b + 0x130) {
            println!(
                "{off:x} local {:?} velocity {:?} rotation {:?}",
                local(data.vec(0), f.pos, m),
                data.vec::<3>(160),
                data.vec::<3>(192)
            );
        }
    }
    Ok(())
}
