use crate::memory::{find, Frame, Game};
use std::{
    sync::mpsc::{sync_channel, Receiver, TrySendError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
pub(crate) struct Period;
impl Period {
    pub(crate) fn begin() -> Option<Self> {
        (unsafe { timeBeginPeriod(1) } == 0).then(|| Self)
    }
}
impl Drop for Period {
    fn drop(&mut self) {
        unsafe {
            timeEndPeriod(1);
        }
    }
}
#[derive(Debug)]
pub enum Event {
    Status(&'static str),
    Sample(Frame, Option<[f64; 2]>),
    Rate(usize),
}
#[derive(Default)]
struct Cursor {
    last: Option<(u32, i32, usize, usize)>,
    context: Option<(i32, i32, [u8; 32], [f64; 13])>,
}
impl Cursor {
    fn observe(&mut self, pid: u32, f: &Frame) -> bool {
        let key = (f.track, f.model, f.bike, f.settings);
        let context_changed = self.context.replace(key) != Some(key);
        self.changed(pid, f.tick, f.slot, f.identity) || context_changed
    }
    fn changed(&mut self, pid: u32, t: i32, s: usize, body: usize) -> bool {
        let id = (pid, t, s, body);
        self.last.replace(id) != Some(id)
    }
}
pub fn start(compare: bool) -> Receiver<Event> {
    let (tx, rx) = sync_channel(4096);
    thread::Builder::new()
        .name("mx-reader".into())
        .spawn(move || {
            let _resolution = if let Some(period) = Period::begin() {
                Some(period)
            } else {
                let _ = tx.try_send(Event::Status("1 ms timer unavailable"));
                None
            };
            let emit = |v| !matches!(tx.try_send(v), Err(TrySendError::Disconnected(_)));
            let mut pending = std::collections::VecDeque::<(Frame, i32)>::new();
            let mut game: Option<Game> = None;
            let mut check = Instant::now();
            let mut last_seen = Instant::now();
            let mut start = Instant::now();
            let mut count = 0;
            let mut cursor = Cursor::default();
            let mut status = "";
            let mut failures = 0;
            let mut phase: Option<(i32, i32, usize)> = None;
            loop {
                let now = Instant::now();
                if now.duration_since(start) >= Duration::from_secs(1) {
                    if !emit(Event::Rate(count)) {
                        break;
                    }
                    count = 0;
                    start = now
                }
                if now >= check {
                    check = now + Duration::from_millis(800);
                    let pid = find();
                    if game.as_ref().map(|g| g.pid) != pid.ok() || game.is_none() {
                        game = None;
                        cursor = Cursor::default();
                        pending.clear();
                        phase = None;
                        match pid.and_then(Game::attach) {
                            Ok(g) => {
                                game = Some(g);
                                last_seen = now;
                                status = "";
                                failures = 0
                            }
                            Err(e) => {
                                if status != e {
                                    if !emit(Event::Status(e)) {
                                        break;
                                    }
                                    status = e
                                }
                            }
                        }
                    }
                }
                let Some(g) = game.as_ref() else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let mut delay = 1;
                let mut committed_next = -1;
                let result = g.tick().and_then(|t| {
                    if cursor.last.is_some_and(|x| x.1 == t)
                        && now.duration_since(last_seen) < Duration::from_millis(400)
                    {
                        return Ok(None);
                    }
                    if compare {
                        // The physics tick can advance before the graph writer commits.
                        // Check the circular write index against elapsed simulation ticks.
                        let i = g.int(0x218268)?;
                        if (0..1024).contains(&i) && g.int(0x20304e0)? == 1 {
                            let viewed = g.int(0x34cf884)? as usize;
                            if let Some((pt, pi, pv)) = phase {
                                if viewed == pv
                                    && t > pt
                                    && t - pt < 128
                                    && (pi + t - pt) % 1024 != i
                                {
                                    std::thread::sleep(Duration::from_millis(1));
                                    if g.tick()? != t || g.int(0x218268)? != (pi + t - pt) % 1024 {
                                        phase = None;
                                        return Err("Tick changed");
                                    }
                                }
                            }
                            phase = Some((t, g.int(0x218268)?, viewed));
                        } else {
                            phase = None
                        }
                    }
                    let f =
                        double_read(|| g.sample(t), || thread::sleep(Duration::from_millis(1)))?;
                    if compare {
                        if let Some((pt, index, view)) = phase {
                            if pt != t
                                || view != f.slot
                                || g.int(0x218268)? != index
                                || g.tick()? != t
                            {
                                return Err("Tick changed");
                            }
                            committed_next = index;
                        }
                    }
                    if cursor.observe(g.pid, &f) {
                        Ok(Some(f))
                    } else {
                        Err("Paused")
                    }
                });
                match result {
                    Ok(Some(f)) => {
                        if compare {
                            if pending.back().is_some_and(|(x, _)| {
                                x.tick >= f.tick || x.slot != f.slot || x.identity != f.identity
                            }) {
                                pending.clear()
                            }
                            pending.push_back((f, committed_next));
                            while pending.front().is_some_and(|(x, _)| x.tick <= f.tick - 8) {
                                let (prior, index) = pending.pop_front().unwrap();
                                if !emit(Event::Sample(prior, g.reference(&prior, index).ok())) {
                                    return;
                                }
                            }
                        } else if !emit(Event::Sample(f, None)) {
                            break;
                        }
                        count += 1;
                        last_seen = now;
                        status = "";
                        failures = 0
                    }
                    Ok(None) | Err("Tick changed") => {}
                    Err(e) => {
                        if e == "No bike loaded" {
                            cursor = Cursor::default();
                        }
                        if e != status {
                            if !emit(Event::Status(e)) {
                                break;
                            }
                            status = e
                        }
                        delay = if e == "Paused" { 5 } else { 75 };
                        if e == "No bike loaded" {
                            failures += 1;
                            if failures > 10 {
                                game = None;
                                failures = 0
                            }
                        }
                    }
                }
                thread::sleep(Duration::from_millis(delay));
            }
        })
        .expect("start reader");
    rx
}
#[test]
fn paused_context_changes() {
    let mut c = Cursor::default();
    let mut f = Frame::default();
    assert!(c.observe(1, &f));
    assert!(!c.observe(1, &f));
    f.track = 2;
    assert!(c.observe(1, &f));
    f.model = 3;
    assert!(c.observe(1, &f));
    f.bike[0] = 65;
    assert!(c.observe(1, &f));
    f.settings[0] = 90.;
    assert!(c.observe(1, &f));
    assert!(!c.observe(1, &f))
}
#[test]
fn transitions() {
    let mut c = Cursor::default();
    assert!(c.changed(1, 10, 3, 44));
    assert!(!c.changed(1, 10, 3, 44));
    assert!(c.changed(1, 1, 3, 44));
    assert!(c.changed(1, 1, 4, 44));
    assert!(c.changed(1, 1, 4, 55));
    assert!(c.changed(2, 1, 4, 55));
}

// Shared by normal acquisition and developer comparison. Derived equality
// includes every field, including new fields added to Frame in future.
fn double_read(
    mut read: impl FnMut() -> crate::memory::Res<Frame>,
    pause: impl FnOnce(),
) -> crate::memory::Res<Frame> {
    let a = read()?;
    pause();
    let b = read()?;
    if a == b {
        Ok(a)
    } else {
        Err("Tick changed")
    }
}
#[test]
fn rejects_any_changed_field() {
    let a = Frame::default();
    assert_eq!(double_read(|| Ok(a), || {}), Ok(a));
    macro_rules! change {($($path:tt)*)=>{{let mut b=a;b.$($path)*;let mut pair=[a,b].into_iter();assert!(double_read(||Ok(pair.next().unwrap()),||{}).is_err())}}}
    change!(bike[0] = 1);
    change!(tick = 1);
    change!(slot = 1);
    change!(model = 1);
    change!(track = 1);
    change!(gear = 1);
    change!(identity = 1);
    change!(throttle = 0.1);
    change!(rpm = 1.);
    change!(lean = 45.);
    change!(rear_raw = 1.2);
    for i in 0..3 {
        change!(pos[i] = 1.);
        change!(vel[i] = 1.);
        change!(rider[i] = 1.)
    }
    for i in 0..2 {
        change!(travel[i] = 1.)
    }
    for i in 0..13 {
        change!(settings[i] = 1.)
    }
    let mut calls = 0;
    assert!(double_read(
        || {
            calls += 1;
            if calls == 2 {
                Err("unloaded")
            } else {
                Ok(a)
            }
        },
        || {}
    )
    .is_err());
}
