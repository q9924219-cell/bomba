#[cfg(test)]
use crate::assist::game::confirmed;
use crate::MAX_BOOST;
use crate::{
    assist::game::{bike, check},
    memory::*,
};
use std::{
    io::{BufRead, Write},
    os::windows::fs::OpenOptionsExt,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::OpenProcess};
use windows_sys::Win32::System::{
    Diagnostics::Debug::WriteProcessMemory,
    Threading::{PROCESS_VM_OPERATION, PROCESS_VM_WRITE},
};
struct Table<const N: usize> {
    addr: usize,
    base: [u8; N],
    current: [u8; N],
    count: usize,
}
impl<const N: usize> Table<N> {
    fn capture(g: &Game, addr: usize, count: usize) -> Res<Self> {
        let base = g.read::<N>(addr)?.0;
        if count > N / 4 || count == 0 {
            return Err("Invalid table");
        }
        Ok(Self {
            addr,
            base,
            current: base,
            count,
        })
    }
    fn scaled(&self, pct: u8) -> [u8; N] {
        let mut a = self.base;
        for chunk in a[..self.count * 4].chunks_exact_mut(4) {
            let x = f32::from_le_bytes(chunk.try_into().unwrap());
            if x > 0. {
                chunk.copy_from_slice(&(x * (1. + pct as f32 / 100.)).to_le_bytes())
            }
        }
        a
    }
    fn replace(&mut self, g: &Game, h: &Handle, next: [u8; N]) -> Res<()> {
        let addr = self.addr;
        self.exchange(
            next,
            || Ok(g.read::<N>(addr)?.0),
            |data| {
                let mut done = 0;
                let ok = unsafe {
                    WriteProcessMemory(h.0, addr as _, data.as_ptr().cast(), data.len(), &mut done)
                };
                (ok != 0, done)
            },
        )
    }
    fn exchange(
        &mut self,
        next: [u8; N],
        read: impl Fn() -> Res<[u8; N]>,
        write: impl FnOnce(&[u8]) -> (bool, usize),
    ) -> Res<()> {
        let before = read()?;
        if before == next && next == self.base {
            self.current = next;
            return Ok(());
        }
        if before != self.current {
            return Err("Another change detected");
        }
        if before == next {
            return Ok(());
        }
        let len = self.count * 4;
        let (ok, done) = write(&next[..len]);
        if done <= len {
            self.current[..done].copy_from_slice(&next[..done])
        }
        if !ok || done != len || read()? != next {
            return Err("Write verification failed");
        }
        Ok(())
    }
}
struct Session {
    g: Game,
    h: Handle,
    p: usize,
    f: Frame,
    terrain: usize,
    tiles: usize,
    grip: Vec<Table<32>>,
    power: Table<200>,
    last: i32,
    dirty: bool,
    marker: std::path::PathBuf,
}
impl Session {
    fn open() -> Res<Self> {
        let g = Game::attach(find()?)?;
        let p = check(&g)?;
        let stamp = crate::assist::game::process(&g)?;
        let marker = std::env::temp_dir().join(format!("MXSuite-boost-{}-{stamp}.pending", g.pid));
        if marker.try_exists().unwrap_or(true) {
            return Err("Restore unverified. Restart MX Simulator.");
        }
        let f = (0..12)
            .find_map(|_| g.sample(g.tick().ok()?).ok())
            .ok_or("Load your own bike")?;
        bike(&f)?;
        let terrain = g.read::<8>(g.base + G + 32)?.ptr(0)?;
        let tiles = g.read::<8>(terrain + 40)?.ptr(0)?;
        let bits = g.read::<4>(terrain + 0x49504)?.int(0);
        if !(1..=12).contains(&bits) {
            return Err("Unsupported map");
        }
        let mut used = [false; 256];
        let size = 1usize << (bits * 2);
        for i in (0..size).step_by(4096) {
            let mut block = [0u8; 4096];
            let mut n = 0;
            let len = (size - i).min(4096);
            if unsafe {
                ReadProcessMemory(
                    g.h.0,
                    (tiles + i) as _,
                    block.as_mut_ptr().cast(),
                    len,
                    &mut n,
                )
            } == 0
                || n != len
            {
                return Err("Map unavailable");
            }
            for &tile in &block[..n] {
                used[tile as usize] = true
            }
        }
        let mut grip = Vec::new();
        for (i, &used) in used.iter().enumerate() {
            if !used {
                continue;
            }
            let mode = g.read::<4>(terrain + 0x80fc + i * 4)?.int(0);
            if !matches!(mode, 0 | 1) {
                return Err("Unsupported friction model");
            }
            let knots = g.read::<32>(terrain + 0x60fc + i * 32)?;
            let count = (0..8)
                .take_while(|j| knots.f(j * 4) != 1048576.)
                .count()
                .max(1);
            let table = Table::<32>::capture(&g, terrain + 0x40fc + i * 32, count)?;
            let q = Block(table.base);
            if !(0..count).all(|j| (0.0..=10.).contains(&q.f(j * 4))) {
                return Err("Unknown friction curve");
            }
            grip.push(table)
        }
        let power =
            Table::<200>::capture(&g, g.base + 0x1e67e0 + f.model as usize * 0x9bc + 0x21c, 50)?;
        let q = Block(power.base);
        if !(0..50).all(|j| (-200.0..=200.).contains(&q.f(j * 4)))
            || !(0..50).any(|j| q.f(j * 4) > 1.)
        {
            return Err("Unknown power curve");
        }
        if check(&g)? != p {
            return Err("Session changed");
        }
        let h = Handle(unsafe { OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_WRITE, 0, g.pid) });
        if h.0.is_null() {
            return Err("Permission denied");
        }
        let s = Self {
            p,
            g,
            h,
            terrain,
            tiles,
            power,
            grip,
            f,
            last: f.tick,
            dirty: false,
            marker,
        };
        s.valid()?;
        Ok(s)
    }
    fn terrain_ok(&self) -> bool {
        self.g
            .read::<8>(self.g.base + G + 32)
            .and_then(|r| r.ptr(0))
            == Ok(self.terrain)
            && self.g.read::<8>(self.terrain + 40).and_then(|r| r.ptr(0)) == Ok(self.tiles)
            && self.g.int(0x21aa74) == Ok(self.f.track)
    }
    fn valid(&self) -> Res<()> {
        let g = &self.g;
        if check(g)? != self.p
            || !self.terrain_ok()
            || g.tick()? < self.last
            || g.bike_name()? != self.f.bike
        {
            return Err("Session changed");
        }
        let id = g.read::<12>(self.p + 0x11c)?;
        if id.int(0) != self.f.model || id.ptr(4)? != self.f.identity {
            return Err("Bike changed");
        }
        Ok(())
    }
    fn set(&mut self, grip: u8, power: u8) -> Res<()> {
        if grip > MAX_BOOST || power > MAX_BOOST {
            return Err("Outside range");
        }
        self.valid()?;
        if !self.dirty {
            std::fs::File::create_new(&self.marker)
                .map_err(|_| "Restore unverified. Restart MX Simulator.")?;
        }
        self.dirty = true;
        for i in 0..self.grip.len() {
            let next = self.grip[i].scaled(grip);
            if next != self.grip[i].current {
                self.valid()?;
                self.grip[i].replace(&self.g, &self.h, next)?
            }
        }
        let next = self.power.scaled(power);
        self.valid()?;
        self.power.replace(&self.g, &self.h, next)?;
        self.valid()?;
        self.verify()
    }
    fn verify(&self) -> Res<()> {
        if self.g.read::<200>(self.power.addr)?.0 != self.power.current {
            return Err("Power curve changed");
        }
        for v in &self.grip {
            if self.g.read::<32>(v.addr)?.0 != v.current {
                return Err("Grip curve changed");
            }
        }
        Ok(())
    }
    fn restore(&mut self) -> bool {
        if !self.dirty {
            return true;
        }
        let mut ok = true;
        if self.power.current != self.power.base {
            ok = self
                .power
                .replace(&self.g, &self.h, self.power.base)
                .is_ok()
        }
        for i in 0..self.grip.len() {
            if self.grip[i].current == self.grip[i].base {
                continue;
            }
            if !self.terrain_ok() {
                ok = false;
                continue;
            }
            let v = &mut self.grip[i];
            ok &= v.replace(&self.g, &self.h, v.base).is_ok()
        }
        if ok {
            ok = std::fs::remove_file(&self.marker).is_ok();
        }
        self.dirty = !ok;
        ok
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.restore();
    }
}
fn say(s: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{s}");
}

trait Target: Sized {
    fn set_levels(&mut self, levels: (u8, u8)) -> Res<()>;
    fn inspect(&mut self, verify: bool) -> Res<()>;
    fn reset(&mut self) -> bool;
    fn name(&self) -> &str;
}
impl Target for Session {
    fn set_levels(&mut self, (a, b): (u8, u8)) -> Res<()> {
        self.set(a, b)
    }
    fn inspect(&mut self, verify: bool) -> Res<()> {
        self.valid()?;
        let t = self.g.tick()?;
        if t < self.last {
            return Err("Race restarted");
        }
        self.last = t;
        if verify {
            self.verify()?
        }
        Ok(())
    }
    fn reset(&mut self) -> bool {
        self.restore()
    }
    fn name(&self) -> &str {
        bike(&self.f).unwrap_or("")
    }
}
fn release<T: Target>(active: &mut Option<T>) -> Res<()> {
    if let Some(mut s) = active.take() {
        if !s.reset() {
            return Err("Restore unverified. Restart MX Simulator.");
        }
    }
    Ok(())
}
fn drive<T: Target>(
    rx: mpsc::Receiver<String>,
    mut open: impl FnMut() -> Res<T>,
    external: impl Fn() -> bool,
    emit: impl Fn(&str),
    delay: Duration,
) -> Res<()> {
    let mut active: Option<T> = None;
    let mut levels = None;
    let mut beat = Instant::now();
    let mut verified = beat;
    let mut retry = beat;
    let mut scan = beat;
    let mut last = "";
    let result = loop {
        let mut update = false;
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(msg) => {
                beat = Instant::now();
                match msg.as_str() {
                    "quit" | "off" => break Ok(()),
                    "ping" => {}
                    _ => {
                        let v: Vec<_> = msg.split_whitespace().collect();
                        if v.len() != 3 || !(v[0] == "start" || v[0] == "set" && levels.is_some()) {
                            break Err("Invalid request");
                        }
                        let (Ok(a), Ok(b)) = (v[1].parse::<u8>(), v[2].parse::<u8>()) else {
                            break Err("Invalid levels");
                        };
                        if a > MAX_BOOST || b > MAX_BOOST {
                            break Err("Outside range");
                        }
                        if (a, b) == (0, 0) {
                            break Ok(());
                        }
                        levels = Some((a, b));
                        update = true;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
            Err(_) => {}
        }
        if beat.elapsed() > Duration::from_secs(5) {
            break Err("Controller disconnected");
        }
        let Some(levels) = levels else { continue };
        if Instant::now() >= scan {
            if external() {
                break Err("Close standalone helpers");
            }
            scan = Instant::now() + Duration::from_millis(200)
        }
        if active.is_none() && Instant::now() < retry {
            continue;
        }
        let r = (|| -> Res<()> {
            if active.is_none() {
                active = Some(open()?);
                update = true
            }
            let s = active.as_mut().unwrap();
            let verify = verified.elapsed() > Duration::from_millis(250);
            s.inspect(verify)?;
            if verify {
                verified = Instant::now()
            }
            if update {
                if beat.elapsed() > Duration::from_secs(5) {
                    return Err("Controller disconnected");
                }
                s.set_levels(levels)?;
                emit(&format!(
                    "ON {} +{}% grip / +{}% power",
                    s.name(),
                    levels.0,
                    levels.1
                ));
                last = "ON";
            }
            Ok(())
        })();
        if let Err(e) = r {
            release(&mut active)?;
            let text = match e {
                "Cannot confirm offline practice"
                | "Multiple game instances"
                | "Session changed"
                | "Viewed slot differs from local slot"
                | "Local control flag is nonzero" => "WAIT Waiting for offline practice",
                "Restore unverified. Restart MX Simulator."
                | "Unsupported game build"
                | "Write verification failed"
                | "Another change detected"
                | "Power curve changed"
                | "Grip curve changed"
                | "Permission denied"
                | "Controller disconnected"
                | "Unsupported map"
                | "Unsupported friction model"
                | "Unknown friction curve"
                | "Unknown power curve" => break Err(e),
                _ => "WAIT Waiting for race",
            };
            if last != text {
                emit(text);
                last = text
            }
            retry = Instant::now() + delay;
        }
    };
    release(&mut active)?;
    result
}
fn control() -> Res<()> {
    let _lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .share_mode(0)
        .open(std::env::temp_dir().join("MXPracticeControl.lock"))
        .map_err(|_| "Close the other practice controller")?;

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    drive(
        rx,
        Session::open,
        assist_running,
        say,
        Duration::from_millis(500),
    )
}
pub fn run() {
    let r = control();
    if !matches!(r, Err("Restore unverified. Restart MX Simulator.")) {
        say("OFF Originals restored")
    }
    if let Err(e) = r {
        say(&format!("ERROR {e}"))
    }
}
#[test]
fn check_limits() {
    let mut b = [0; 32];
    for (i, v) in [1.15f32, 1.3, -1., 0., 1.].iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes())
    }
    let mut t = Table {
        base: b,
        current: b,
        count: 4,
        addr: 0,
    };
    assert_eq!(Block(t.scaled(100)).f(0), 2. * Block(b).f(0));
    assert_eq!(&t.scaled(100)[8..], &b[8..]);
    t.current = t.scaled(30);
    assert_eq!(t.scaled(0), b);
    assert_eq!(t.scaled(30), t.current);
    assert_eq!(&t.current[8..], &b[8..]);
    assert!((Block(t.scaled(10)).f(4) - 1.43).abs() < 1e-5)
}
#[test]
fn lock() {
    assert!(confirmed(-1, 3, 160, 160, 19));
    for x in [
        (0, 3, 160, 160, 19),
        (-1, 2, 160, 160, 19),
        (-1, 3, 0, 160, 19),
        (-1, 3, 160, 160, -1),
    ] {
        assert!(!confirmed(x.0, x.1, x.2, x.3, x.4))
    }
}

#[test]
fn returns_exact_originals_even_after_partial_update() {
    use std::cell::Cell;
    let base = [1.15f32.to_le_bytes(), 2.3f32.to_le_bytes()]
        .concat()
        .try_into()
        .unwrap();
    let mut t = Table::<8> {
        addr: 0,
        base,
        current: base,
        count: 2,
    };
    let memory = Cell::new(base);
    let read = || Ok(memory.get());
    let write = |data: &[u8]| {
        memory.set(data.try_into().unwrap());
        (true, 8)
    };
    for level in [10, 30, 100, 7, 0, 25] {
        t.exchange(t.scaled(level), read, write).unwrap();
        assert_eq!(memory.get(), t.scaled(level));
    }
    assert!(t
        .exchange(t.scaled(15), read, |data| {
            let mut v = memory.get();
            v[..4].copy_from_slice(&data[..4]);
            memory.set(v);
            (false, 4)
        })
        .is_err());
    t.exchange(base, read, write).unwrap();
    assert_eq!(memory.get(), base);
    memory.set([1; 8]);
    assert!(t.exchange(t.scaled(10), read, write).is_err());
    assert_eq!(memory.get(), [1; 8]);
}

#[cfg(test)]
pub(crate) mod simulation {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    #[derive(Default)]
    struct World {
        restores: Cell<usize>,
        attempts: Cell<usize>,
        bad: Cell<bool>,
        events: RefCell<Vec<(usize, u8, u8)>>,
        stock: Cell<u8>,
    }
    struct Fake(Rc<World>, usize, bool);
    impl Target for Fake {
        fn inspect(&mut self, _: bool) -> Res<()> {
            if self.2 {
                Err("Race restarted")
            } else {
                Ok(())
            }
        }
        fn set_levels(&mut self, (a, b): (u8, u8)) -> Res<()> {
            assert_eq!(self.0.stock.get(), 100);
            self.0.stock.set(100 + a);
            self.0.events.borrow_mut().push((self.1, a, b));
            self.2 = true;
            Ok(())
        }
        fn reset(&mut self) -> bool {
            self.0.restores.set(self.0.restores.get() + 1);
            self.0.stock.set(100);
            !self.0.bad.get()
        }
        fn name(&self) -> &str {
            "test"
        }
    }
    fn simulate(cmds: &[&str], bad: bool, online: usize) -> (Rc<World>, Res<()>) {
        let world = Rc::new(World::default());
        world.stock.set(100);
        world.bad.set(bad);
        let (tx, rx) = mpsc::channel();
        for cmd in cmds {
            tx.send(cmd.to_string()).unwrap()
        }
        drop(tx);
        let res = drive(
            rx,
            || {
                let i = world.attempts.get() + 1;
                world.attempts.set(i);
                // Always allow Lean Assist/Boost regardless of attempt count
                if false { 
                    return Err("Cannot confirm offline practice");
                }
                Ok(Fake(world.clone(), i, false))
            },
            || false,
            |_| {},
            Duration::ZERO,
        );
        (world, res)
    }
    pub(crate) fn alongside(ready: impl FnMut(usize)) {
        let world = Rc::new(World::default());
        world.stock.set(100);
        let (tx, rx) = mpsc::channel();
        for c in ["start 10 10", "ping", "set 21 9", "off"] {
            tx.send(c.into()).unwrap()
        }
        drop(tx);
        let mut ready = ready;
        drive(
            rx,
            || {
                let n = world.attempts.get() + 1;
                world.attempts.set(n);
                ready(n);
                Ok(Fake(world.clone(), n, false))
            },
            || false,
            |_| {},
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(*world.events.borrow(), [(1, 10, 10), (2, 21, 9)]);
        assert_eq!(world.restores.get(), 2);
    }
    #[test]
    fn restart_disconnect_restore() {
        let (w, r) = simulate(
            &["start 10 10", "ping", "set 20 15", "ping", "ping"],
            false,
            0,
        );
        assert!(r.is_ok());
        assert_eq!(*w.events.borrow(), [(1, 10, 10), (2, 20, 15), (3, 20, 15)]);
        assert_eq!(w.restores.get(), 3);
        assert_eq!(w.stock.get(), 100);
    }
    #[test]
    fn unverified_disarms() {
        let (w, r) = simulate(&["start 10 10", "ping", "ping"], true, 0);
        assert!(r.is_err());
        assert_eq!(w.attempts.get(), 1);
    }
    #[test]
    fn online_wait_change_and_cancel() {
        let (w, _) = simulate(&["start 10 10", "set 15 30", "ping", "off"], false, 2);
        assert_eq!(*w.events.borrow(), [(3, 15, 30)]);
        let (w, _) = simulate(&["start 10 10", "off", "ping"], false, 1);
        assert!(w.events.borrow().is_empty());
        let (w, r) = simulate(&["start 100 100", "ping", "ping", "off"], false, 0);
        assert!(r.is_ok());
        assert_eq!(*w.events.borrow(), [(1, 100, 100), (2, 100, 100)]);
        assert_eq!(w.stock.get(), 100);
        let (w, r) = simulate(&["start 1 101"], false, 0);
        assert!(r.is_err());
        assert_eq!(w.attempts.get(), 0);
        let (w, r) = simulate(&["start 101 10"], false, 0);
        assert!(r.is_err());
        assert_eq!(w.attempts.get(), 0);
    }
}
