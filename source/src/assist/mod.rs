use crate::{
    math::V,
    memory::{self, Game, Res},
};
use std::{
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc, Arc,
    },
};
pub mod air;
mod config;
pub use config::*;
pub(crate) mod game;
pub mod replay;
pub mod risk;
use risk::*;
use std::{
    io::Write,
    time::{Duration, Instant},
};
fn angle(a: V, b: V) -> f64 {
    (a[2] * b[0] - a[0] * b[2])
        .atan2(a[0] * b[0] + a[2] * b[2])
        .to_degrees()
}
#[cfg_attr(not(any(test, feature = "active")), allow(dead_code))]
mod checker;
#[derive(Default)]
struct Race {
    id: Option<(checker::Key, i32, usize, usize)>,
    tick: i32,
    start: Option<Instant>,
    log: Option<std::fs::File>,
    failed: Option<checker::Key>,
}
impl Race {
    fn sample(&mut self, id: (checker::Key, i32, usize, usize), tick: i32, now: Instant) -> bool {
        if self.failed != Some(id.0) {
            self.failed = None
        }
        if self.id != Some(id) || tick < self.tick {
            self.id = Some(id);
            self.start = Some(now);
            self.log = None;
        }
        self.tick = tick;
        now.duration_since(self.start.unwrap()) < Duration::from_secs(480)
    }
    fn output(&mut self, root: &std::path::Path) -> Res<&mut std::fs::File> {
        if self.log.is_none() {
            let logs = root.join("logs");
            std::fs::create_dir_all(&logs).map_err(|_| "Cannot open logs")?;
            let path = logs.join(format!(
                "ride-{}.csv",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| "Clock")?
                    .as_millis()
            ));
            let mut out = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)
                .map_err(|_| "Log failed")?;

            writeln!(out,"tick,roll,pitch,speed,vy,rate,grounded,accel,balance,excess,ttc,risk,predicted,body_slip,rear_slip,front_slip,rear_growth,front_growth,rear_spin,front_spin,x,z,vx,vz,axisx,axisz,rearvx,rearvz,action,fork,rear,vertical_acceleration,phase,gain,loaded_ticks,proposed").map_err(|_|"Log failed")?;
            self.log = Some(out);
        }
        Ok(self.log.as_mut().unwrap())
    }
}
fn wait_reason(e: &'static str) -> Res<&'static str> {
    match e {
        | "Cannot confirm offline practice"
        | "Session changed"
        | "Multiple game instances"
        | "Viewed slot differs from local slot"
        | "Local control flag is nonzero" => Ok("Ready"),
        "Paused until next race" | "Bike check failed" => Ok(e),
        "Unsupported game build"
        | "Log failed"
        | "Clock"
        | "Cannot open logs"
        | "Invalid correction"
        | "Invalid settings"
        | "Practice unavailable"
        | "Write failed"
        | "Close standalone helpers"
        | "Already running" => Err(e),
        _ => Ok("Waiting for race"),
    }
}
fn run(
    engine: &Worker,
    settings: Settings,
    passes: &mut Vec<checker::Proof>,
    race: &mut Race,
) -> Res<()> {
    if engine.stop.load(SeqCst) {
        return Ok(());
    }
    if memory::assist_running() {
        return Err("Close standalone helpers");
    }
    let mut marker = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .share_mode(0)
        .open(std::env::temp_dir().join("MX-LeanAssist-session.bin"))
        .map_err(|_| "Assist already active or session lock unavailable")?;
    marker
        .write_all(
            &std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| "Clock")?
                .as_nanos()
                .to_le_bytes(),
        )
        .map_err(|_| "Marker unavailable")?;

    race.failed = None;
    armed(
        engine,
        settings,
        race,
        |s, r| attached(engine, s, passes, r),
        memory::assist_running,
        25,
    )
}
fn armed(
    engine: &Worker,
    mut settings: Settings,
    race: &mut Race,
    mut attempt: impl FnMut(&mut Settings, &mut Race) -> Res<()>,
    external: impl Fn() -> bool,
    delay: u32,
) -> Res<()> {
        let mut shown: Option<String> = None;
    while !engine.stop.load(SeqCst) {
        if external() {
            return Err("Close standalone helpers");
        }
        for cmd in engine.rx.try_iter() {
            if let Cmd::Change(v) = cmd {
                settings = engine.save(v)?
            }
        }
        let result = attempt(&mut settings, race); // Ignore errors
        if engine.stop.load(SeqCst) {
            break;
        }
        if let Err(e) = result {
            // Bypass the waiting status
            // let text = wait_reason(e)?; 
            // if shown != Some(text) || race.id.is_some() {
            //     engine.send(Status::Waiting(text.into()));
            //     shown = Some(text);
            // }
            // Just continue the loop without sending "Waiting"
        }
    }
    Ok(())
}
fn attached(
    engine: &Worker,
    settings: &mut Settings,
    passes: &mut Vec<checker::Proof>,
    race: &mut Race,
) -> Res<()> {
    let observe = settings.observe();
    let mut config = settings.checked().ok_or("Invalid settings")?.config();
    let g = &Game::attach(memory::find()?)?;
    game::check(g)?;
    let stamp = game::process(g)?;
    passes.retain(|p| p.process(g.pid, stamp));
    #[cfg(feature = "active")]
    let mut checker = checker::Checker::default();
    #[cfg(feature = "active")]
    let mut guard = None;
    let mut gate = air::Gate::default();
    let mut filter = Filter::default();
    let mut last = None;
    let mut last_tick = -1;
    let mut previous = None;
    let _timer = crate::reader::Period::begin();
    let mut status_time = None;
    let mut scan = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(1));
        if engine.stop.load(SeqCst) {
            return Ok(());
        }
        let local = game::check(g)?;
        if scan.elapsed() >= Duration::from_millis(200) {
            // A bike or track can unload without the paused clock advancing.
            if let Some((bike, model, body, slot, track)) = last {
                let id = g.read::<12>(local + 0x11c)?;
                if id.ptr(4)? != body
                    || id.int(0) != model
                    || g.int(0x21aa74)? != track
                    || g.bike_name()? != bike
                    || g.identity()?.0 != slot
                {
                    return Err("Race changed");
                }
            }
            if memory::assist_running() {
                return Err("Close standalone helpers");
            }
            scan = Instant::now();
        }
        for cmd in engine.rx.try_iter() {
            match cmd {
                Cmd::Change(v) => {
                    let v = engine.save(v)?;
                    *settings = v;
                    if v.observe() != observe {
                        return Ok(());
                    }
                    change(&mut config, v.config(), &mut filter)?;
                }
                Cmd::Start(..) => return Err("Already running"),
            }
        }
        let t = g.tick()?;
        if race.start.is_some_and(|s| s.elapsed().as_secs() >= 480) && t == last_tick {
            return Err("Paused until next race");
        }
        if t == last_tick {
            continue;
        }
        if t < last_tick {
            race.id = None;
            return Err("Race restarted");
        }
        let live = match game::live(g, t) {
            Ok(x) => x,
            Err("Tick changed") => continue,
            Err(e) => return Err(e),
        };
        let f = live.f;
        let context = (f.bike, f.model, f.identity, f.slot, f.track);
        if let Some(old) = last {
            if context != old {
                return Err("Race changed");
            }
        }
        let key = game::key(g, stamp, &f);
        if !race.sample((key, f.track, f.slot, f.identity), t, Instant::now()) {
            return Err("Paused until next race");
        }
        last = Some(context);
        let a = live.axis;
        let heading = a.map(|v| -v);
        let speed = f.vel[0].hypot(f.vel[2]);
        let pitch = a[1].asin().to_degrees();
        let roll = f.lean;
        let rate =
            ((a[0] * live.w[0] + a[2] * live.w[2]) / (1. - a[1] * a[1]).max(0.001)).to_degrees();
        let permit = gate.update(air::Motion {
            tick: t,
            travel: f.travel,
            vy: f.vel[1],
            roll,
            pitch,
        });
        #[allow(unused_mut)]
        let mut pending: Option<String> = None;
        #[cfg(feature = "active")]
        if !observe && guard.is_none() {
            if race.failed == Some(key) {
                pending = Some("Bike check failed".to_owned())
            } else {
                let proof = passes.iter().copied().find(|p| p.matches(key));
                if game::bike(&f)? == "fc450(2017)" || proof.is_some() {
                    if engine.stop.load(SeqCst) {
                        return Ok(());
                    }
                    guard = Some(game::Practice::new(g, &f, proof)?)
                } else {
                    pending = Some(
                        match checker.push(key, t, permit.phase, speed, pitch, roll, rate) {
                            checker::Result::Checking(n) => format!("Checking bike {n}%"),
                            checker::Result::Turns => "Checking bike. Take some turns".into(),
                            checker::Result::Pass(p) => {
                                passes.push(p);
                                "Checking bike 100%".into()
                            }
                            checker::Result::Fail => {
                                race.failed = Some(key);
                                "Bike check failed".into()
                            }
                        },
                    );
                }
            }
        }
        let grounded = permit.gain > 0.;
        if !grounded {
            previous = None;
        }
        let body = angle(heading, f.vel);
        let rear = angle(heading, live.rear);
        let front = angle([live.axle[2], 0., -live.axle[0]], live.front);
        let dt = (t - last_tick) as f64 / 128.;
        let (accel, rg, fg) = match previous {
            Some((v, rs, fs)) if dt <= 0.04 && speed >= 5. => (
                Some(speed * angle(v, f.vel).to_radians().sin() / dt),
                (rear.abs() - rs) / dt,
                (front.abs() - fs) / dt,
            ),
            _ => (None, 0., 0.),
        };
        if grounded {
            previous = Some((f.vel, rear.abs(), front.abs()));
        }
        last_tick = t;
        let sample = Sample {
            tick: t,
            roll,
            speed,
            rate,
            grounded,
            accel,
        };
        let (r, proposed) = air::decide(&mut filter, sample, config, permit);
        if engine.stop.load(SeqCst) {
            return Ok(());
        }
        #[cfg(not(feature = "active"))]
        let action = 0.;
        #[cfg(feature = "active")]
        let action = if let Some(assist) = &guard {
            if allowed(observe, permit.gain, proposed, &engine.stop) {
                assist.apply(&live, proposed, permit, &engine.stop)?
            } else {
                0.
            }
        } else {
            0.
        };
        let out = race.output(&engine.root)?;
        writeln!(out,"{t},{roll:.4},{pitch:.3},{speed:.3},{:.3},{rate:.3},{grounded},{:.3},{:.3},{:.2},{:.3},{:.5},{:.4},{body:.3},{rear:.3},{front:.3},{rg:.3},{fg:.3},{:.3},{:.3},{:.4},{:.4},{:.4},{:.4},{:.5},{:.5},{:.4},{:.4},{action},{:.6},{:.6},{:.3},{},{:.6},{},{proposed:.5}",f.vel[1],accel.unwrap_or(f64::NAN),r.balance.unwrap_or(f64::NAN),r.excess,r.ttc,r.value,r.command,live.rear_spin,live.front_spin,f.pos[0],f.pos[2],f.vel[0],f.vel[2],a[0],a[2],live.rear[0],live.rear[2],f.travel[0],f.travel[1],permit.az,permit.phase,permit.gain,permit.loaded).map_err(|_|"Log failed")?;
        if status_time.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(60)) {
            if let Some(text) = pending.as_ref() {
                engine.send(Status::Waiting(text.clone()))
            } else {
                engine.send(Status::Live {
                    roll,
                    mph: speed * 15. / 22.,
                    action,
                    observe,
                });
            }
            status_time = Some(Instant::now());
        }
        if pending.is_some() {
            filter = Filter::default();
        }
    }
}
#[derive(Clone, Default)]
pub struct Exclusion(Arc<std::sync::atomic::AtomicU8>);
pub struct Lease(Exclusion, u8);
impl Exclusion {
    fn acquire(&self, bit: u8, blocked: u8) -> Option<Lease> {
        self.0
            .try_update(SeqCst, SeqCst, |x| (x & blocked == 0).then_some(x | bit))
            .ok()
            .map(|_| Lease(self.clone(), bit))
    }
    pub fn claim(&self) -> Option<Lease> {
        self.acquire(1, 7)
    }
    pub fn lean(&self) -> Option<Lease> {
        self.acquire(2, 3)
    }
    pub fn boost(&self) -> Option<Lease> {
        self.acquire(4, 5)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.0 .0.fetch_and(!self.1, SeqCst);
    }
}
#[test]
fn both_directions() {
    let g = Exclusion::default();
    let l = g.lean().unwrap();
    let b = g.boost().unwrap();
    assert!(g.claim().is_none());
    drop(l);
    assert!(g.claim().is_none());
    drop(b);
    let _r = g.claim().unwrap();
    assert!(g.lean().is_none() && g.boost().is_none());
}
#[cfg(any(test, feature = "active"))]
fn allowed(observe: bool, gain: f64, proposed: f64, stop: &AtomicBool) -> bool {
    cfg!(feature = "active") && !observe && gain > 0. && proposed != 0. && !stop.load(SeqCst)
}
fn change(current: &mut AssistConfig, new: AssistConfig, f: &mut Filter) -> Res<()> {
    let new = new.validated().ok_or("Invalid settings")?;
    if new != *current {
        *current = new;
        *f = Filter::default()
    }
    Ok(())
}
enum Cmd {
    Start(Settings, Lease),
    Change(Settings),
}
pub enum Status {
    Waiting(String),
    Live {
        roll: f64,
        mph: f64,
        action: f64,
        observe: bool,
    },
    End(&'static str),
    SaveFailed,
}
struct Worker {
    root: PathBuf,
    rx: mpsc::Receiver<Cmd>,
    out: mpsc::Sender<Status>,
    stop: Arc<AtomicBool>,
}
impl Worker {
    fn send(&self, s: Status) {
        let _ = self.out.send(s);
    }
    fn save(&self, s: Settings) -> Res<Settings> {
        let v = s.checked().ok_or("Invalid settings")?;
        if v.save(&self.root).is_err() {
            self.send(Status::SaveFailed)
        }
        Ok(v)
    }
    fn serve(self) {
        let mut passes = Vec::new();
        let mut race = Race::default();
        while let Ok(c) = self.rx.recv() {
            match c {
                Cmd::Start(s, lease) => {
                    let message = match run(&self, s, &mut passes, &mut race) {
                        Ok(()) => "Stopped",
                        Err("Assist already active or session lock unavailable") => {
                            "Lean assist already in use"
                        }
                        Err(text) => text,
                    };
                    drop(lease);
                    self.send(Status::End(message))
                }
                Cmd::Change(s) => {
                    let _ = self.save(s);
                }
            }
        }
    }
}
pub struct AssistEngine {
    tx: mpsc::Sender<Cmd>,
    pub rx: mpsc::Receiver<Status>,
    pub stop: Arc<AtomicBool>,
    gate: Exclusion,
    task: Option<std::thread::JoinHandle<()>>,
}
impl AssistEngine {
    pub fn new(root: PathBuf, gate: Exclusion) -> Self {
        let (tx, rx) = mpsc::channel();
        let (out, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(true));
        let worker = Worker {
            root,
            rx,
            out,
            stop: stop.clone(),
        };
        let task = Some(std::thread::spawn(move || worker.serve()));
        Self {
            task,
            tx,
            rx: events,
            stop,
            gate,
        }
    }
    pub fn take_task(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.task.take()
    }
    pub fn start(&self, s: Settings) -> Res<()> {
        let lease = self.gate.lean().ok_or("Stop recording first")?;
        let s = s.checked().ok_or("Invalid settings")?;
        self.stop.store(false, SeqCst);
        self.tx
            .send(Cmd::Start(s, lease))
            .map_err(|_| "Restart MX Suite")
    }
    pub fn update(&self, s: Settings) {
        let _ = self.tx.send(Cmd::Change(s));
    }
    pub fn shutdown(&mut self) {
        self.halt();
        // Disconnect the real queue. The worker drains pending saves before exiting.
        self.tx = mpsc::channel().0;
    }
    pub fn halt(&self) {
        self.stop.store(true, SeqCst)
    }
}
impl Drop for AssistEngine {
    fn drop(&mut self) {
        self.halt()
    }
}
#[test]
fn exclusive() {
    let gate = Exclusion::default();
    let recording = gate.claim().unwrap();
    assert!(gate.claim().is_none());
    drop(recording);
    let assist = gate.claim().unwrap();
    assert!(gate.claim().is_none());
    drop(assist);
    assert!(gate.claim().is_some());
}
#[test]
fn observe_and_stop_never_authorize() {
    let stop = AtomicBool::new(false);
    assert!(!allowed(true, 1., 64., &stop));
    assert_eq!(allowed(false, 1., 64., &stop), cfg!(feature = "active"));
    assert!(!allowed(false, 0., 64., &stop));
    stop.store(true, SeqCst);
    assert!(!allowed(false, 1., 64., &stop));
}
#[test]
fn session_gate() {
    assert!(game::confirmed(-1, 3, 160, 160, 0));
    assert!(game::confirmed(-1, 3, 160, 160, 19));
    assert!(!game::confirmed(0, 3, 160, 160, 19));
    assert!(!game::confirmed(-1, 0, 160, 160, 19));
    assert!(!game::confirmed(-1, 3, 160, 160, 160));
    assert!(!game::confirmed(-1, 3, 160, -1, 19));
}

#[test]
fn changes_reset_state_and_reject_nonfinite() {
    let mut f = Filter::default();
    let mut config = AssistConfig::NORMAL;
    let mut s = Sample {
        tick: 0,
        roll: 68.,
        speed: 36.,
        rate: 50.,
        grounded: true,
        accel: Some(0.),
    };
    for tick in 1..50 {
        s.tick = tick;
        f.step(s, config);
    }
    assert!(change(
        &mut config,
        AssistConfig {
            window: f64::NAN,
            ..AssistConfig::NORMAL
        },
        &mut f
    )
    .is_err());
    assert_eq!(config, AssistConfig::NORMAL);
    change(&mut config, AssistConfig::PRESETS[2], &mut f).unwrap();
    s.tick += 1;
    assert_eq!(
        f.step(s, config).command,
        Filter::default().step(s, config).command
    );
}
#[test]
fn queued_settings_survive_exit() {
    let root = std::env::temp_dir().join(format!(
        "mx-suite-save-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    assert_eq!(Settings::load(&root), Settings::default());
    let gate = Exclusion::default();
    let mut engine = AssistEngine::new(root.clone(), gate.clone());
    assert!(engine.stop.load(SeqCst));
    let recording = gate.claim().unwrap();
    assert_eq!(
        engine.start(Settings::default()),
        Err("Stop recording first")
    );
    drop(recording);
    let s = Settings {
        mode: 4,
        custom: AssistConfig {
            window: 0.52,
            strength: 0.96,
            limit: 93.,
        },
    };
    engine.update(s);
    engine.shutdown();
    engine.take_task().unwrap().join().unwrap();
    assert_eq!(Settings::load(&root), s.checked().unwrap());
    std::fs::write(root.join("lean-assist.txt"), "4 NaN -inf inf").unwrap();
    assert_eq!(Settings::load(&root), Settings::default());
    std::fs::remove_file(root.join("lean-assist.txt")).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn restart_clock_and_fatal_errors() {
    let mut race = Race::default();
    let id = (checker::Key(123, 456, [1; 32], 9), 8, 3, 4);
    let start = Instant::now();
    let late = start + Duration::from_secs(480);
    assert!(race.sample(id, 123, start));
    assert!(!race.sample(id, 124, late));
    assert!(!race.sample(id, 125, late));
    assert!(race.sample(id, 0, late));
    assert!(race.sample((id.0, 9, 3, 4), 99, late + Duration::from_secs(500)));
    assert!(race.log.is_none());
    for e in [
        "Write failed",
        "Unsupported game build",
        "Invalid correction",
        "Log failed",
        "Close standalone helpers",
    ] {
        assert!(wait_reason(e).is_err())
    }
    for e in [
        "Cannot confirm offline practice",
        "Race changed",
        "Race restarted",
        "No bike loaded",
        "Wheel mismatch",
        "Bad frame",
    ] {
        assert!(wait_reason(e).is_ok())
    }
}

#[test]
fn fake_race_resume_wait_edit_stop() {
    let (tx, rx) = mpsc::channel();
    let (out, _) = mpsc::channel();
    let root = std::env::temp_dir().join(format!("suite-retry-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let w = Worker {
        root: root.clone(),
        rx,
        out,
        stop: Arc::new(AtomicBool::new(false)),
    };
    let mut race = Race::default();
    let mut tries = 0;
    let s = Settings::default();
    let next = Settings {
        custom: AssistConfig {
            strength: 1.12,
            ..AssistConfig::NORMAL
        },
        ..s
    };
    let mut attached = Vec::new();
    armed(
        &w,
        s,
        &mut race,
        |config, _| {
            tries += 1;
            match tries {
                1 => {
                    attached.push((1, *config));
                    Err("Race restarted")
                }
                2 => {
                    tx.send(Cmd::Change(next)).unwrap();
                    Err("Cannot confirm offline practice")
                }
                3 => {
                    attached.push((3, *config));
                    Err("Race changed")
                }
                4 => {
                    w.stop.store(true, SeqCst);
                    Err("Game not running")
                }
                _ => panic!(),
            }
        },
        || false,
        0,
    )
    .unwrap();
    assert_eq!(attached, [(1, s), (3, next.checked().unwrap())]);
    assert_eq!(tries, 4);
    w.stop.store(false, SeqCst);
    assert_eq!(
        armed(&w, s, &mut race, |_, _| Err("Write failed"), || false, 0),
        Err("Write failed")
    );
    std::fs::remove_file(root.join("lean-assist.txt")).unwrap();
    std::fs::remove_dir(root).unwrap()
}

#[cfg(all(test, feature = "active"))]
#[test]
fn simultaneous_rearm_with_independent_stop() {
    let gate = Exclusion::default();
    let boost = gate.boost().unwrap();
    let mut assist = gate.lean();
    let mut race = Race::default();
    let start = Instant::now();
    let mut runs = 0;
    crate::boost::simulation::alongside(|n| {
        assert!(gate.claim().is_none());
        assert!(race.sample(
            (checker::Key(1, 2, [1; 32], 1), 13, 19, n),
            1,
            start + Duration::from_secs(500 * n as u64)
        ));
        assert_eq!(
            race.start,
            Some(start + Duration::from_secs(500 * n as u64))
        );
        assert!(assist.is_some());
        runs += 1;
        if n == 2 {
            assist.take();
            assert!(gate.claim().is_none())
        }
    });
    assert_eq!(runs, 2);
    drop(boost);
    assert!(gate.claim().is_some())
}
