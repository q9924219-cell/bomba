#![windows_subsystem = "windows"]
mod assist_view;
mod boost_view;
mod build_config;
mod layout;
use layout::*;
use mx_tuner::assist::Exclusion;
use std::sync::{
    atomic::{AtomicBool, Ordering::SeqCst},
    Arc,
};
mod preset;
use eframe::egui::*;
use mx_tuner::tune::conditions::Conditions;
use mx_tuner::tune::full::{self, Choice, Details, Style, Track, STYLES, TRACKS};
use mx_tuner::{
    analysis::analyze,
    reader::{self, Event},
    ride::{Recorder, Ride, HZ},
    tune::{self, Change, Class, Guide, Plan, Profile},
};
use preset::{Item, Library};
use std::{path::PathBuf, sync::mpsc, thread, time::Duration};
const WHITE: Color32 = Color32::WHITE;
const BLACK: Color32 = Color32::BLACK;
const TARGET: u64 = 60;

#[derive(Clone, Debug, PartialEq)]
struct Card {
    title: String,
    value: String,
    reason: String,
}
#[derive(Clone, Debug, PartialEq)]
enum Screen {
    Ready(Guide),
    Mismatch(Guide),
    Choose(Bike),
    Armed,
    Paused,
    Riding(u64),
    Advice(Vec<Card>),
    Saved(String),
    Keep,
    Wait,
    Full([f64; 13], [f64; 13]),
    Problem(&'static str),
}
enum Action {
    Discard,
    Confirm(bool),
    Last,
    Select(Track),
    RidingStyle(Style),
    Choose(Bike, Class),
    Toggle,
    Save,
    Reset,
    Exit,
}
fn problem(s: &str) -> &'static str {
    match s {
        "Game not running" => "Open MX Simulator",
        "Paused" => "Paused",
        "Multiple game instances" => "Close the extra game",
        "Unsupported game build" => "Unsupported game version",
        "Read access denied" => "Game access denied",
        "Cannot check game build" => "Cannot check game version",
        _ => "Ride your own bike",
    }
}

#[test]
fn detect_and_remember_class() {
    fn bike(n: &str) -> Bike {
        let mut id = [0; 32];
        id[..n.len()].copy_from_slice(n.as_bytes());
        Bike(28, id)
    }
    assert_eq!(bike("yz250f-2025").detect(), Some(Class::C250));
    assert_eq!(bike("2024-crf450r").detect(), Some(Class::C450));
    assert_eq!(bike("rm125").detect(), Some(Class::C250));
    for n in ["unknown", "250-450", "1250", ""] {
        assert_eq!(bike(n).detect(), None)
    }
    let root = std::env::temp_dir().join(format!(
        "mx-class-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let id = bike("yz125");
    let mut s = Session::new(root.clone());
    let sample = || {
        Event::Sample(
            mx_tuner::memory::Frame {
                model: id.0,
                bike: id.1,
                ..Default::default()
            },
            None,
        )
    };
    s.event(sample());
    assert_eq!(s.screen(), Screen::Choose(id));
    s.action(Action::Toggle);
    assert!(s.rec.is_none());
    s.action(Action::Choose(id, Class::C450));
    assert_eq!(s.screen(), Screen::Ready(Guide::MX));
    let mut reloaded = Session::new(root.clone());
    reloaded.event(sample());
    assert_eq!(reloaded.class, Some(Class::C450));
    assert_eq!(bike("kx125").lookup(&root), None);
    reloaded.action(Action::Select(Track::SX));
    reloaded.action(Action::Toggle);
    reloaded.action(Action::Select(Track::MX));
    assert_eq!(reloaded.active, Some(Profile(Guide::SX, Class::C450)));
    assert_eq!(reloaded.guide, Guide::SX);
    assert_eq!(Choice::load(&root, 0).0, Track::SX);
    for name in ["surface-0.txt", "last-style.txt"] {
        std::fs::remove_file(root.join("rides").join(name)).unwrap();
    }
    std::fs::remove_file(id.file(&root)).unwrap();
    std::fs::remove_dir(root.join("rides")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
fn card(c: &Change, revert: bool) -> Card {
    let end = if c.index < 7 { "Fork" } else { "Rear" };
    let why = if revert {
        "Your previous setup worked better."
    } else if c.new < c.old && !matches!(c.index % 7, 2 | 3) {
        "has travel to spare."
    } else if c.reason.contains("packing") {
        "needs to recover faster between bumps."
    } else if c.reason.contains("secondary") {
        "bounces after landings."
    } else if c.reason.contains("dives") {
        "dives too far when slowing."
    } else if c.reason.contains("landing") {
        "bottoms out on landings."
    } else if c.reason.contains("bump") {
        "bottoms out over bumps."
    } else {
        "is running out of travel."
    };
    Card {
        title: tune::NAMES[c.index].into(),
        value: format!("{:.0} → {:.0}", c.old, c.new),
        reason: if revert {
            why.into()
        } else {
            format!("{end} {why}")
        },
    }
}
fn result(plan: &Plan) -> Screen {
    if plan.changes.is_empty() {
        return Screen::Keep;
    }
    // A full rollback is a single action, even when many fields differ.
    if plan.changes.len() > 2 {
        return Screen::Advice(vec![Card {
            title: "Restore".into(),
            value: "Previous setup".into(),
            reason: "Your previous setup worked better.".into(),
        }]);
    }
    Screen::Advice(
        plan.changes
            .iter()
            .map(|c| card(c, plan.verdict.starts_with("Worse")))
            .collect(),
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bike(i32, [u8; 32]);
impl Bike {
    fn detect(self) -> Option<Class> {
        if preset::bike(&self.1) == "rm125" {
            return Some(Class::C250);
        }
        let mut detected = None;
        for chunk in self.1.split(|b| !b.is_ascii_digit()) {
            let c = match chunk {
                b"250" => Class::C250,
                b"450" => Class::C450,
                _ => continue,
            };
            if detected.is_some_and(|prev| prev != c) {
                return None;
            }
            detected = Some(c)
        }
        detected
    }
    fn file(self, dir: &std::path::Path) -> PathBuf {
        let id = self
            .1
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        dir.join("rides").join(format!("class-{}-{id}.txt", self.0))
    }
    fn lookup(self, dir: &std::path::Path) -> Option<Class> {
        self.detect().or_else(
            || match std::fs::read_to_string(self.file(dir)).ok()?.trim() {
                "250" => Some(Class::C250),
                "450" => Some(Class::C450),
                _ => None,
            },
        )
    }
    fn remember(self, dir: &std::path::Path, c: Class) -> std::io::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(dir.join("rides"))?;
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(self.file(dir))?;
        f.write_all(if c == Class::C250 { b"250" } else { b"450" })
    }
}
struct Session {
    blocked: bool,
    assist_generation: Option<[u8; 16]>,
    setups: PathBuf,
    latest: Option<mx_tuner::memory::Frame>,
    paused: bool,
    finished: Option<PathBuf>,
    bike: Option<Bike>,
    class: Option<Class>,
    guide: Guide,
    choice: Choice,
    details: Details,
    active: Option<Profile>,
    dir: PathBuf,
    ride: Ride,
    rec: Option<Recorder>,
    ticks: u64,
    plan: Plan,
    status: Option<&'static str>,
    outcome: Option<Screen>,
}
impl Session {
    fn new(dir: PathBuf) -> Self {
        Self {
            blocked: false,
            assist_generation: None,
            bike: None,
            class: None,
            setups: tune::folder(),
            guide: Guide::MX,
            choice: Choice::load(&dir, -1),
            details: Details::default(),
            latest: None,
            paused: false,
            finished: None,
            active: None,
            dir,
            ride: Ride::default(),
            rec: None,
            ticks: 0,
            plan: Plan::default(),
            status: Some("Open MX Simulator"),
            outcome: None,
        }
    }
    fn record_status(&self) -> Option<&'static str> {
        if self.blocked {
            Some("Close Lean Assist to record")
        } else {
            self.status
        }
    }
    fn check_assist(&mut self) {
        // Lean Assist holds this file exclusively. Its per-run value also
        // detects a complete start/stop between two checks (including pause).
        let marker = std::env::temp_dir().join("MX-LeanAssist-session.bin");
        let generation = match std::fs::File::open(marker) {
            Ok(mut f) => {
                use std::io::Read;
                let mut bytes = [0; 16];
                f.read_exact(&mut bytes).map(|_| bytes)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok([0; 16]),
            Err(e) => Err(e),
        };
        self.assist_state(generation.ok(), mx_tuner::memory::assist_running())
    }
    fn assist_state(&mut self, generation: Option<[u8; 16]>, running: bool) {
        self.blocked = running || generation.is_none();
        if self.rec.is_some() && (self.blocked || generation != self.assist_generation) {
            self.rec = None;
            self.ride = Ride::default();
            self.finished = None;
            self.ticks = 0;
            self.plan = Plan::default();
            self.details = Details::default();
            self.outcome = Some(Screen::Problem("Close Lean Assist to record"));
        }
        self.assist_generation = generation;
    }
    fn screen(&self) -> Screen {
        if let Some(s) = &self.outcome {
            return s.clone();
        }
        if self.status.is_some() && self.rec.is_none() {
            return Screen::Ready(self.guide);
        }
        if self.rec.is_some() {
            if self.paused {
                return if self.ride.points.is_empty() {
                    Screen::Armed
                } else {
                    Screen::Paused
                };
            }
            return Screen::Riding((self.ticks / HZ as u64).min(TARGET));
        }

        if let (Some(bike), None) = (self.bike, self.class) {
            return Screen::Choose(bike);
        }
        Screen::Ready(self.guide)
       fn event(&mut self, e: Event) {
        match e {
            // If Event is still a custom enum, ensure it has these variants.
            // If it's just egui::Event, these lines will fail unless you define them.
            // Assuming you have a custom Event enum:
            Event::Status(s) => {
                if matches!(s, "Game not running" | "No bike loaded" | "Unsupported game build") {
                    if self.rec.is_some() {
                        self.finish()
                    }
                    self.latest = None;
                    self.bike = None;
                    self.class = None;
                    self.paused = false
                }
                self.status = Some(problem(s));
                if let Some(r) = &mut self.rec {
                    r.split()
                }
            }
            Event::Sample(f, _) => {
                self.status = None;
                let changed = self.latest.is_some_and(|old| {
                    f.tick < old.tick
                        || f.identity != old.identity
                        || f.slot != old.slot
                        || f.track != old.track
                        || f.model != old.model
                        || f.bike != old.bike
                        || f.settings != old.settings
                });
                if changed && self.rec.is_some() {
                    self.finish()
                }
                if self.outcome.is_none()
                    && self.rec.is_none()
                    && self.latest.is_none_or(|old| old.track != f.track)
                {
                    self.choice = Choice::load(&self.dir, f.track);
                    self.guide = self.choice.0.guide();
                }
                self.latest = Some(f);
                self.paused = false;
                let bike = Bike(f.model, f.bike);
                if self.bike != Some(bike) {
                    if self.rec.is_some() {
                        self.finish()
                    }
                    self.bike = Some(bike);
                    self.class = bike.lookup(&self.dir);
                }
                if let Some(r) = &mut self.rec {
                    let len = self.ride.points.len();
                    if !r.push(&mut self.ride, &f) {
                        self.finish();
                        return;
                    }
                    let pts = &self.ride.points;
                    if pts.len() < len {
                        self.ticks = (analyze(&self.ride).seconds * HZ).round() as u64;
                    }
                    if pts.len() > len {
                        let p = pts[len];
                        self.ticks += if len > 0 && pts[len - 1].epoch == p.epoch {
                            (p.tick - pts[len - 1].tick) as u64
                        } else {
                            1
                        };
                    }
                }
            }
            Event::Rate(_) => {}
        }
    }
    fn evaluate(&mut self, path: &std::path::Path, report: &mx_tuner::analysis::Report) -> Screen {
        let files: Vec<_> = std::fs::read_dir(self.dir.join("rides"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "mxr"))
            .collect();
        (self.plan, self.details) = full::evaluate(
            &self.ride,
            report,
            &files,
            path,
            self.choice,
            self.active.unwrap().1,
        );
        self.details.falls = self.ride.falls;
        if path
            .with_extension(format!(
                "answered-{}",
                mx_tuner::tune::conditions::family(self.choice.0)
            ))
            .exists()
        {
            self.details.update = None;
        }
        if let Some(g) = self.details.mismatch {
            return Screen::Mismatch(g);
        }
        if self.details.wait {
            return Screen::Wait;
        }
        if self.details.full && !self.plan.changes.is_empty() {
            let before = self.ride.settings.unwrap();
            let mut after = before;
            for change in &self.plan.changes {
                after[change.index] = change.new
            }
            return Screen::Full(before, after);
        }
        let mut screen = result(&self.plan);
        if let Screen::Advice(cards) = &mut screen {
            cards[0].reason = self.details.reason.clone()
        }
        screen
    }
    fn finish(&mut self) {
        self.check_assist();
        if self.rec.is_none() {
            return;
        }
        self.details.falls = self.ride.falls;
        self.rec = None;
        let dir = self.dir.join("rides");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros();
        let path = dir.join(format!("Ride-{now}.mxr"));
        self.outcome = Some(if self.ride.points.is_empty() {
            Screen::Problem("Ride before stopping")
        } else if std::fs::create_dir_all(&dir)
            .and_then(|_| self.ride.save(&path))
            .and_then(|_| self.choice.tag(&path))
            .is_err()
        {
            Screen::Problem("Couldn’t save ride")
        } else {
            let report = analyze(&self.ride);
            if self.ride.settings.is_none() {
                Screen::Problem("Missing bike setup")
            } else {
                if Conditions::selected(&self.dir, self.choice.0, self.ride.track)
                    .record(&path, self.choice.0)
                    .is_err()
                {
                    self.outcome = Some(Screen::Problem("Could not save profile"));
                    return;
                }
                self.finished = Some(path.clone());
                self.evaluate(&path, &report)
            }
        });
    }
    fn last(&mut self) {
        let Some((path, r)) = preset::rides(&self.dir).into_iter().next() else {
            self.outcome = Some(Screen::Problem("No rides yet"));
            return;
        };
        if r.settings.is_none() {
            self.outcome = Some(Screen::Problem("Missing bike setup"));
            return;
        }
        let b = Bike(r.model, r.bike);
        let Some(c) = b.lookup(&self.dir) else {
            self.outcome = Some(Screen::Choose(b));
            return;
        };
        self.choice = Choice::read(&path).unwrap_or_else(|| Choice::load(&self.dir, r.track));
        self.guide = self.choice.0.guide();
        self.active = Some(Profile(self.guide, c));
        self.ride = r;
        self.finished = Some(path.clone());
        self.outcome = Some(self.evaluate(&path, &analyze(&self.ride)));
    }
    fn suggestion(&self) -> Option<Item> {
        if !matches!(self.outcome, Some(Screen::Advice(_) | Screen::Full(..))) {
            return None;
        }
        let mut s = self.ride.settings?;
        for ch in &self.plan.changes {
            s[ch.index] = ch.new
        }
        Some(Item::new(
            &self.choice.title(),
            preset::bike(&self.ride.bike),
            self.active?.1,
            self.choice.0,
            s,
        ))
    }
    fn action(&mut self, a: Action) {
        match a {
            Action::Confirm(yes) => {
                if let (Some(u), Some(path)) = (self.details.update.take(), self.finished.clone()) {
                    let t = self.choice.0;
                    if yes {
                        let mut c = Conditions::recorded(&path, t);
                        c.v[u.row] = u.value;
                        let mut current = Conditions::selected(&self.dir, t, self.ride.track);
                        if current == Conditions::recorded(&path, t) {
                            current.v = c.v;
                            if current.id == 0 {
                                current.name = "Custom".into()
                            }
                            let dest = if current.id == 0 {
                                Conditions::preference(&self.dir, t, self.ride.track)
                            } else {
                                Conditions::file(&self.dir, t, current.id)
                            };
                            if current.save(&dest).is_err() {
                                self.outcome = Some(Screen::Problem("Could not update profile"));
                                return;
                            }
                        }
                        if c.record(&path, t).is_err() {
                            self.outcome = Some(Screen::Problem("Could not update ride"));
                            return;
                        }
                    }
                    let _ = std::fs::write(
                        path.with_extension(format!(
                            "answered-{}",
                            mx_tuner::tune::conditions::family(t)
                        )),
                        "1",
                    );
                    self.outcome = Some(self.evaluate(&path, &analyze(&self.ride)));
                }
            }
            Action::Last if self.rec.is_none() => self.last(),
            Action::Select(_) | Action::RidingStyle(_)
                if matches!(
                    self.screen(),
                    Screen::Ready(_)
                        | Screen::Mismatch(_)
                        | Screen::Advice(_)
                        | Screen::Keep
                        | Screen::Full(..)
                        | Screen::Wait
                ) =>
            {
                let choice = match a {
                    Action::Select(t) => Choice(t, self.choice.1),
                    Action::RidingStyle(r) => Choice(self.choice.0, r),
                    _ => unreachable!(),
                };
                if choice == self.choice {
                    return;
                }
                let id = if self.finished.is_some() {
                    self.ride.track
                } else {
                    self.latest
                        .map_or_else(|| preset::last_bike(&self.dir).0, |f| f.track)
                };
                if choice.remember(&self.dir, id).is_err()
                    || self
                        .finished
                        .as_ref()
                        .is_some_and(|path| choice.tag(path).is_err())
                {
                    self.outcome = Some(Screen::Problem("Could not save selection"));
                    return;
                }
                if let Some(path) = &self.finished {
                    if choice.0 != self.choice.0
                        && !path
                            .with_extension(mx_tuner::tune::conditions::family(choice.0))
                            .exists()
                    {
                        let _ =
                            Conditions::selected(&self.dir, choice.0, id).record(path, choice.0);
                    }
                }
                self.choice = choice;
                self.guide = choice.0.guide();
                if let (Some(path), Some(profile)) = (self.finished.clone(), self.active) {
                    self.active = Some(Profile(self.guide, profile.1));
                    self.outcome = Some(self.evaluate(&path, &analyze(&self.ride)))
                }
            }
            Action::Choose(b, c) if self.screen() == Screen::Choose(b) => {
                if b.remember(&self.dir, c).is_ok() {
                    if self.bike == Some(b) {
                        self.class = Some(c)
                    }
                    if matches!(self.outcome, Some(Screen::Choose(_))) {
                        self.last()
                    }
                } else {
                    self.outcome = Some(Screen::Problem("Could not save bike class"))
                }
            }
            Action::Discard if self.rec.is_some() => {
                self.rec = None;
                self.ride = Ride::default();
                self.ticks = 0;
                self.outcome = None;
                self.finished = None;
            }
            Action::Toggle if self.rec.is_some() => self.finish(),
            Action::Toggle if self.record_status().is_none() => {
                self.check_assist();
                if self.blocked {
                    return;
                }
                self.outcome = None;
                if self.status.is_none() {
                    let Some(class) = self.class else { return };
                    self.finished = None;
                    self.details = Details::default();
                    if let Some(f) = self.latest {
                        self.choice = Choice::load(&self.dir, f.track);
                        self.guide = self.choice.0.guide();
                    }
                    self.active = Some(Profile(self.guide, class));
                    self.ride = Ride::default();
                    self.plan = Plan::default();
                    if let Some(f) = self.latest {
                        self.ride.track = f.track;
                        self.ride.bike = f.bike;
                        self.ride.model = f.model;
                        self.ride.settings = Some(f.settings)
                    }
                    self.rec = Some(Recorder::default());
                    self.ticks = 0;
                }
            }
            Action::Save if matches!(self.outcome, Some(Screen::Advice(_) | Screen::Full(..))) => {
                let bike = String::from_utf8_lossy(&self.ride.bike);
                if let Some(settings) = self.ride.settings {
                    self.outcome = Some(
                        match tune::save_setup(
                            &self.dir,
                            self.setups.clone(),
                            bike.trim_matches('\0'),
                            settings,
                            &self.plan,
                            self.active.expect("recorded profile"),
                            self.choice,
                            &self.details,
                        ) {
                            Ok(cmd) => Screen::Saved(cmd),
                            Err(e) if e.contains("template") || e.contains("mismatch") => {
                                Screen::Problem(preset::NEED)
                            }
                            Err(_) => Screen::Problem("Couldn’t save setup"),
                        },
                    )
                }
            }
            Action::Reset => {
                self.outcome = None;
                self.finished = None;
                self.details = Details::default();
                if self.latest.is_none() {
                    let (track, _) = preset::last_bike(&self.dir);
                    self.choice = Choice::load(&self.dir, track);
                    self.guide = self.choice.0.guide();
                }
                if let Some(f) = self.latest {
                    self.choice = Choice::load(&self.dir, f.track);
                    self.guide = self.choice.0.guide()
                }
            }
            Action::Exit => {
                if self.rec.is_some() {
                    self.finish()
                }
            }
            _ => {}
        }
    }
}
fn register(
    tx: mpsc::Sender<Action>,
    stop: Arc<AtomicBool>,
    keys: Arc<[AtomicBool; 2]>,
    ctx: Context,
) {
    thread::spawn(move || unsafe {
        use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
        for (i, vk) in [0x52, 0x4c].into_iter().enumerate() {
            if RegisterHotKey(
                std::ptr::null_mut(),
                i as i32 + 1,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                vk,
            ) == 0
            {
                keys[i].store(true, SeqCst);
                ctx.request_repaint();
            }
        }
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), WM_HOTKEY, WM_HOTKEY) > 0 {
            if msg.wParam == 2 {
                stop.store(true, SeqCst);
                ctx.request_repaint()
            } else if msg.wParam == 1 && tx.send(Action::Toggle).is_err() {
                break;
            }
        }
    });
}
fn worker(
    gate: Exclusion,
    ctx: Context,
    actions: mpsc::Receiver<Action>,
    out: mpsc::Sender<(
        Screen,
        Choice,
        Details,
        Option<Item>,
        Option<Item>,
        Option<&'static str>,
        (i32, String),
    )>,
) {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let mut offline = preset::last_bike(&dir);
    let mut recording = None;
    let mut session = Session::new(dir);
    session.choice = Choice::load(&session.dir, offline.0);
    session.guide = session.choice.0.guide();
    let reader = reader::start(false);
    let mut sent = None;
    let mut last_path = None;
    let mut checked = None;
    loop {
        if checked.is_none_or(|t: std::time::Instant| t.elapsed() >= Duration::from_millis(100)) {
            session.check_assist();
            checked = Some(std::time::Instant::now());
        }
        for a in actions.try_iter() {
            let exit = matches!(a, Action::Exit);
            if matches!(a, Action::Toggle) && session.rec.is_none() {
                recording = gate.claim();
                if recording.is_none() {
                    continue;
                }
            }
            session.action(a);
            if session.rec.is_none() {
                recording.take();
            }
            if exit {
                return;
            }
        }
        match reader.recv_timeout(Duration::from_millis(40)) {
            Ok(e) => session.event(e),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = out.send((
                    Screen::Problem("Restart MX Suite"),
                    session.choice,
                    session.details.clone(),
                    None,
                    None,
                    None,
                    offline.clone(),
                ));
                ctx.request_repaint();
                return;
            }
            Err(_) => {}
        }
        if session.rec.is_none() {
            recording.take();
        }
        if session.finished.is_some() && session.finished != last_path {
            last_path = session.finished.clone();
            offline = (session.ride.track, preset::bike(&session.ride.bike));
        }
        let live = session
            .latest
            .as_ref()
            .zip(session.class)
            .map(|(f, c)| Item::live(f, c));
        let view = (
            session.screen(),
            session.choice,
            session.details.clone(),
            live,
            session.suggestion(),
            session.record_status(),
            session
                .latest
                .map(|f| (f.track, preset::bike(&f.bike)))
                .unwrap_or_else(|| offline.clone()),
        );
        if sent.as_ref() != Some(&view) {
            if out.send(view.clone()).is_err() {
                return;
            }
            sent = Some(view);
            ctx.request_repaint()
        }
    }
}
fn progress(t: u64) -> String {
    if t >= TARGET {
        "Enough data".into()
    } else {
        format!("{t} / {TARGET} s")
    }
}
struct App {
    assist: assist_view::Panel,
    boost: boost_view::Panel,
    home_screen: bool,
    cancel: bool,
    profiles: preset::Profiles,
    identity: (i32, String),
    library: Library,
    live: Option<Item>,
    suggestion: Option<Item>,
    status: Option<&'static str>,
    guide: Guide,
    choice: Choice,
    details: Details,
    view: Screen,
    adjust: bool,
    sand_guide: Track,
    tx: mpsc::Sender<Action>,
    rx: mpsc::Receiver<(
        Screen,
        Choice,
        Details,
        Option<Item>,
        Option<Item>,
        Option<&'static str>,
        (i32, String),
    )>,

    capture: Option<(PathBuf, usize, u32)>,
}
const SHOTS: &[&str] = &[
    "Home",
    "Home-open",
    "Build",
    "Build-track",
    "Sand-build",
    "Changes",
    "Sand-built",
    "Bike-MX-Auto-FC450",
    "Bike-MX-Auto-250SXF",
    "Bike-MX-Auto-RM125",
    "Bike-Hybrid-Auto-FC450",
    "Bike-Hybrid-Auto-250SXF",
    "Bike-Hybrid-Auto-RM125",
    "Bike-MX-Huge-FC450",
    "Bike-MX-Huge-250SXF",
    "Bike-MX-Huge-RM125",
    "Bike-MX-Rough-FC450",
    "Bike-MX-Rough-250SXF",
    "Bike-MX-Rough-RM125",
    "Built",
    "Blank-name",
    "Manual",
    "Cancel",
    "Ready",
    "Offline",
    "Recording",
    "Enough",
    "Armed",
    "Paused",
    "Last-ride",
    "Paired-change",
    "Full-setup",
    "Revert",
    "Keep",
    "Wait",
    "Ride-details",
    "Saved",
    "Guide-warning",
    "Bike-size",
    "No-rides",
    "Error",
    "Update",
    "MX-track",
    "MX-jumps",
    "MX-feel",
    "SX-feel",
    "Sand",
    "SX-track",
    "SX-no-whoops",
    "Profiles",
    "SX-profiles",
    "Profile-details",
    "New-profile",
    "Delete-profile",
    "Linked-preset",
    "Profile-error",
    "Setups",
    "Setup",
    "Editor",
    "Pair-warning",
    "Import",
    "Start-from",
    "New-setup",
    "Edit-details",
    "Duplicate",
    "Delete-setup",
    "Use",
    "Missing-setup",
    "Long-list",
    "Empty-list",
    "Home-assist",
    "Home-both",
    "Home-wait",
    "Lean-check",
    "Lean-turns",
    "Lean-wait",
    "Lean-paused",
    "Lean-fail",
    "Boost-off",
    "Boost-on",
    "Boost-race",
    "Boost-wait",
    "Boost-failed",
    "Lean-observe",
    "Lean-light",
    "Lean-normal",
    "Lean-strong",
    "Lean-custom",
    "Lean-active",
    "Lean-error",
];
fn preview(i: usize) -> Screen {
    match i {
        0 => Screen::Ready(Guide::MX),
        8 => Screen::Choose(Bike(28, [0; 32])),
        9 => Screen::Ready(Guide::SX),
        10 => Screen::Armed,
        11 => Screen::Paused,
        1 => Screen::Riding(32),
        2 => Screen::Riding(60),
        3 | 4 => result(&Plan {
            changes: vec![
                Change {
                    index: 8,
                    old: 60.,
                    new: 65.,
                    reason: "sustained loads".into(),
                    confidence: "Low",
                },
                Change {
                    index: 0,
                    old: 90.,
                    new: 85.,
                    reason: "travel".into(),
                    confidence: "Low",
                },
            ],
            ..Plan::default()
        }),
        5 => Screen::Saved("/readsetup MXT_1798336123456".into()),
        6 => Screen::Keep,
        _ => Screen::Problem(problem("Game not running")),
    }
}
impl App {
    fn new(ctx: &Context, tasks: mpsc::Sender<thread::JoinHandle<()>>) -> Self {
        style(ctx);
        let (tx, actions) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        let capture = std::env::var_os("MX_CAPTURE").map(|d| (PathBuf::from(d), 0, 0));
        let gate = Exclusion::default();
        let boost = boost_view::Panel::new(
            gate.clone(),
            std::env::current_exe()
                .unwrap()
                .with_file_name("grip-power.txt"),
        );
        let mut assist = assist_view::Panel::new(
            std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .to_owned(),
            gate.clone(),
            capture.is_some(),
        );
        if let Some(h) = assist.engine.take_task() {
            let _ = tasks.send(h);
        }
        if capture.is_none() {
            register(
                tx.clone(),
                assist.engine.stop.clone(),
                assist.keys.clone(),
                ctx.clone(),
            );
            let ctx = ctx.clone();
            let _ = tasks.send(thread::spawn(move || worker(gate, ctx, actions, out)));
        }
        let root = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        Self {
            assist,
            boost,
            home_screen: true,
            cancel: false,
            profiles: Default::default(),
            identity: (-1, String::new()),
            library: Library::new(root, tune::folder()),
            live: None,
            suggestion: None,
            status: Some("Open MX Simulator"),
            guide: Guide::MX,
            choice: Choice::default(),
            details: Details::default(),
            view: Screen::Ready(Guide::MX),
            adjust: false,
            sand_guide: Track::MX,
            tx,
            rx,
            capture,
        }
    }

    fn scene(&mut self, id: &str) {
        self.assist.scene(id);
        self.boost.scene(id);
        self.home_screen = false;
        self.cancel = false;
        self.profiles = Default::default();
        self.library.close();
        self.adjust = false;
        self.choice = Choice::default();
        self.status = None;
        self.view = Screen::Ready(Guide::MX);
        self.details = Details {
            bike: "fc450(2017)".into(),
            ..Default::default()
        };
        match id {
            s if s.starts_with("Lean-") || s.starts_with("Boost-") => {}
            "Home" | "Home-both" | "Home-wait" | "Home-open" | "Home-assist" => {
                self.home_screen = true;
                if id == "Home" {
                    self.status = Some("Open MX Simulator")
                }
            }
            name if name.starts_with("Bike-MX-") || name.starts_with("Bike-Hybrid-") => {
                self.library.demo_build(name)
            }
            "Build" | "Build-track" | "Sand-build" | "Changes" | "Sand-built" | "Built"
            | "Blank-name" | "Manual" => self.library.demo_build(id),
            "Cancel" => {
                self.view = preview(1);
                self.cancel = true
            }
            "Ready" => self.choice.0 = Track::Hybrid,
            "Offline" => {
                self.status = Some("Open MX Simulator");
                self.choice = Choice(Track::Sand, Style::Charge);
                self.sand_guide = Track::Hybrid
            }
            "Recording" => self.view = preview(1),
            "Enough" => self.view = preview(2),
            "Paused" => self.view = Screen::Paused,
            "Armed" => self.view = Screen::Armed,
            "Last-ride" | "Ride-details" => {
                self.adjust = id == "Ride-details";
                self.view = Screen::Advice(vec![Card {
                    title: "Shock spring rate".into(),
                    value: "50 → 55".into(),
                    reason: "Rear bottoms out on landings.".into(),
                }])
            }
            "Paired-change" => self.view = preview(3),
            "Full-setup" | "Revert" => {
                let (c, s, p, d) = full::sample();
                self.choice = c;
                self.details = d;
                self.details.revert = id == "Revert";
                self.details.bike = "fc450(2017)".into();
                let mut next = s;
                for ch in p.changes {
                    next[ch.index] = ch.new
                }
                self.view = Screen::Full(s, next)
            }
            "Keep" => self.view = Screen::Keep,
            "Wait" => self.view = Screen::Wait,
            "Saved" => self.view = Screen::Saved("/readsetup hybrid_charge_01".into()),
            "Guide-warning" => self.view = Screen::Mismatch(Guide::Hybrid),
            "Bike-size" => self.view = preview(8),
            "No-rides" => self.view = Screen::Problem("No rides yet"),
            "Error" => self.view = Screen::Problem("Could not save setup"),
            "Update" => {
                self.view = Screen::Keep;
                self.details.update = Some(mx_tuner::tune::conditions::Update {
                    text: "Jumps measured big. Update?".into(),
                    ..Default::default()
                })
            }
            _ => {
                self.choice.0 = if id.starts_with("SX") {
                    Track::SX
                } else if id == "Sand" {
                    Track::Sand
                } else {
                    Track::MX
                };
                self.profiles.scene(&mut self.library, self.choice.0, id);
            }
        }
    }
    fn options(&mut self, ui: &Ui, ready: bool) {
        let guides = [Track::SX, Track::MX, Track::Hybrid];
        let g = if self.choice.0 == Track::Sand {
            self.sand_guide
        } else {
            self.choice.0
        };
        let d = row(ui, 118., "Guide", g.name(), true);
        if d != 0 {
            let next = guides[cycle(guides.iter().position(|x| *x == g).unwrap_or(1), d, 3)];
            if next != Track::SX {
                self.sand_guide = next
            }
            if self.choice.0 != Track::Sand || next == Track::SX {
                let _ = self.tx.send(Action::Select(next));
            }
        }
        let d = row(ui, 154., "Riding", self.choice.1.name(), true);
        if d != 0 {
            let _ = self.tx.send(Action::RidingStyle(
                STYLES[cycle(self.choice.1 as usize, d, 4)],
            ));
        }
        let sand =
            self.choice.0 == Track::Sand || self.choice.0 == Track::SX && self.profiles.is_sand();
        if row(
            ui,
            190.,
            "Surface",
            if sand { "Sand" } else { "Hardpack" },
            true,
        ) != 0
        {
            if ready && g == Track::SX {
                self.profiles.surface(&self.library)
            } else {
                if !sand {
                    self.sand_guide = g
                }
                let _ = self.tx.send(Action::Select(if sand {
                    self.sand_guide
                } else {
                    Track::Sand
                }));
            }
        }
        if ready && row(ui, 226., "Track details", &self.profiles.summary(), false) != 0 {
            self.profiles.open(&self.library)
        }
    }

    fn go_home(&mut self) {
        self.assist.open = false;
        self.boost.open = false;
        self.cancel = false;
        self.adjust = false;
        self.library.close();
        self.profiles = Default::default();
        self.home_screen = true;
        let _ = self.tx.send(Action::Reset);
    }
    fn body(&mut self, ui: &mut Ui) {
        let tx = self.tx.clone();
        let send = |a| {
            let _ = tx.send(a);
        };
        let ready = matches!(self.view, Screen::Ready(_));
        let riding = matches!(
            self.view,
            Screen::Riding(_) | Screen::Armed | Screen::Paused
        );
        if self.boost.open || self.boost.failed {
            if self.boost.show(ui) {
                self.go_home()
            }
            return;
        }
        if self.assist.open {
            if self.assist.show(ui) {
                self.go_home()
            }
            return;
        }
        self.library.track_id = self.identity.0;
        self.library.track_type = self.choice.0;
        if self.library.active() {
            let returning = self.library.returns_to_result();
            self.library.show(ui, self.live.clone());
            if !self.library.active() && !returning {
                self.go_home()
            }
            return;
        }
        if self.home_screen && !self.profiles.active() {
            match home(
                ui,
                self.status == Some("Open MX Simulator"),
                self.assist.badge(),
                self.boost.notice(),
                self.assist.key_warning(),
            ) {
                Some(6) => {
                    self.home_screen = false;
                    self.boost.open = true
                }
                Some(5) => {
                    self.home_screen = false;
                    self.assist.open = true
                }
                Some(0) => {
                    self.home_screen = false;
                    self.view = Screen::Ready(self.choice.0.guide());
                    send(Action::Reset)
                }
                Some(1) => {
                    self.home_screen = false;
                    send(Action::Last)
                }
                Some(2) => self.library.build_new(),
                Some(3) => self.library.open(),
                Some(4) => {
                    self.profiles
                        .refresh(&self.library, self.choice.0, self.identity.0);
                    self.profiles.open(&self.library)
                }
                _ => {}
            }
            return;
        }
        if !self.profiles.active() {
            self.profiles
                .refresh(&self.library, self.choice.0, self.identity.0)
        }
        if self.profiles.active() {
            let guide = if self.choice.0 == Track::Sand {
                self.sand_guide
            } else {
                self.choice.0
            };
            self.profiles
                .show(ui, &mut self.library, &self.identity.1, &self.tx, guide);
            return;
        }
        if self.adjust {
            if back(ui) {
                self.adjust = false;
                return;
            }
            title(ui, "Ride details");
            self.options(ui, false);
            if footer(ui, "", "Done", true) > 0 {
                self.adjust = false
            }
            return;
        }
        if riding {
            if self.cancel {
                if back(ui) {
                    self.cancel = false;
                    return;
                }
                title(ui, "Cancel recording");
                center(ui, 248., 24., WHITE, "Discard this ride?");
                match footer(ui, "Keep recording", "Discard ride", true) {
                    -1 => self.cancel = false,
                    1 => {
                        send(Action::Discard);
                        self.go_home()
                    }
                    _ => {}
                }
                return;
            }
            if top(ui, "‹ Cancel") {
                self.cancel = true;
                return;
            }
            title(ui, "Recording");
            match self.view {
                Screen::Riding(t) if t < TARGET => {
                    let n = t.to_string();
                    let x = (420. - width(ui, &n, 60.) - width(ui, "/ 60 s", 24.) - 18.) / 2.;
                    txt(ui, x, 245., LEFT, 60., WHITE, &n);
                    txt(
                        ui,
                        x + width(ui, &n, 60.) + 18.,
                        259.,
                        LEFT,
                        24.,
                        LABEL,
                        "/ 60 s",
                    );
                    center(ui, 322., 15., LABEL, "Keep riding")
                }
                Screen::Riding(t) => center(ui, 245., 24., WHITE, &progress(t)),
                Screen::Armed => center(ui, 245., 24., WHITE, "Unpause to start"),
                _ => center(ui, 245., 24., WHITE, "Paused"),
            }
            if footer(ui, "", "Stop and see changes", true) > 0 {
                send(Action::Toggle)
            }
            return;
        }
        if home_link(ui) {
            self.go_home();
            return;
        }
        if ready {
            title(ui, "Record a ride");
            self.options(ui, true);
            for (i, s) in [
                "1. Start recording",
                "2. Ride for at least 60 seconds",
                "3. Stop to see what to change",
            ]
            .iter()
            .enumerate()
            {
                txt(ui, 26., 298. + 32. * i as f32, LEFT, 15., LABEL, s)
            }
            let record_status = if self.assist.running {
                Some("Turn off Lean assist to record")
            } else if self.boost.notice().is_some() {
                Some("Turn off Grip and power to record")
            } else {
                self.status
            };
            if let Some(status) = record_status {
                missing(
                    ui,
                    if status == "Open MX Simulator" {
                        "Open MX Simulator first"
                    } else if status == "Ride your own bike" {
                        "Start a race on your own bike first"
                    } else {
                        status
                    },
                )
            }
            if footer(ui, "", "Start recording", record_status.is_none()) > 0 {
                send(Action::Toggle)
            }
            return;
        }
        if self.details.falls > 0 && !matches!(self.view, Screen::Saved(_) | Screen::Choose(_)) {
            let n = self.details.falls;
            center(
                ui,
                29.,
                15.,
                LABEL,
                &format!("{n} fall{} ignored", if n == 1 { "" } else { "s" }),
            );
        }
        if let Some(u) = &self.details.update {
            title(ui, "Track conditions");
            center(ui, 252., 24., WHITE, &u.text);
            match footer(ui, "No", "Yes", true) {
                1 => send(Action::Confirm(true)),
                -1 => send(Action::Confirm(false)),
                _ => {}
            }
            return;
        }
        match &self.view {
            Screen::Saved(cmd) => {
                if command(ui, cmd) {
                    self.go_home()
                }
                return;
            }
            Screen::Choose(b) => {
                title(ui, "Bike size");
                center(ui, 252., 24., WHITE, "Which class?");
                match footer(ui, "250", "450", true) {
                    -1 => send(Action::Choose(*b, Class::C250)),
                    1 => send(Action::Choose(*b, Class::C450)),
                    _ => {}
                }
                return;
            }
            Screen::Mismatch(_) => {
                title(ui, "What to change");
                center(ui, 252., 24., WHITE, "This setup is outside MX range");
                if footer(ui, "", "Switch to Hybrid", true) > 0 {
                    send(Action::Select(Track::Hybrid))
                }
                return;
            }
            Screen::Problem(msg) => {
                title(ui, "What to change");
                center(ui, 252., 24., WHITE, msg);
                if footer(ui, "", "Record a ride", true) > 0 {
                    self.view = Screen::Ready(self.choice.0.guide());
                    send(Action::Reset)
                }
                return;
            }
            _ => {}
        }
        if link(ui, 29., "Details") {
            self.adjust = true;
            return;
        }
        if !matches!(self.view, Screen::Full(..)) {
            title(ui, "What to change")
        }
        let bike = self
            .details
            .bike
            .split('(')
            .next()
            .unwrap_or("")
            .to_uppercase();
        let info = [
            &self.details.verdict,
            &self.details.progress,
            &self.details.same,
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
        match &self.view {
            Screen::Advice(cards) => {
                let two = cards.len() == 2;
                center(ui, if two { 111. } else { 214. }, 15., LABEL, &bike);
                for (i, c) in cards.iter().enumerate() {
                    let y = if two { 141. + i as f32 * 132. } else { 252. };
                    center(ui, y, 24., WHITE, &c.title);
                    if let Some((old, new)) = c.value.split_once(" → ") {
                        txt(ui, 166., y + 61., RIGHT, 60., WHITE, old);
                        txt(ui, 254., y + 61., LEFT, 60., WHITE, new);
                        let p = ui.painter();
                        let h = y + 62.;
                        let pen = Stroke::new(4_f32, LABEL);
                        p.line_segment([pos2(188., h), pos2(230., h)], pen);
                        p.add(Shape::line(
                            vec![pos2(213., h - 17.), pos2(230., h), pos2(213., h + 17.)],
                            pen,
                        ));
                    } else {
                        center(ui, y + 61., 24., WHITE, &c.value)
                    }
                }
                center(
                    ui,
                    if two { 397. } else { 377. },
                    15.,
                    LABEL,
                    &cards[0].reason,
                );
                center(ui, 426., 15., LABEL, &fit(ui, &info, 15., 372.));
            }
            Screen::Full(before, after) => {
                txt(
                    ui,
                    24.,
                    72.,
                    LEFT,
                    24.,
                    WHITE,
                    &fit(ui, &self.choice.title(), 24., 263.),
                );
                txt(ui, 396., 73., RIGHT, 15., LABEL, &fit(ui, &bike, 15., 99.));
                columns(ui, after, Some(before), false);
                center(ui, 434., 15., WHITE, &self.details.reason);
                center(ui, 465., 15., LABEL, &fit(ui, &info, 15., 372.));
            }
            Screen::Keep | Screen::Wait => {
                center(ui, 199., 15., LABEL, &bike);
                center(
                    ui,
                    239.,
                    24.,
                    WHITE,
                    if self.view == Screen::Keep {
                        "Keep your setup"
                    } else {
                        "Ride once more"
                    },
                );
                center(ui, 292., 15., LABEL, &info);
                if footer(ui, "", "Done", true) > 0 {
                    self.go_home()
                }
            }
            Screen::Problem(s) => {
                center(ui, 251., 24., WHITE, s);
                if footer(ui, "", "Done", true) > 0 {
                    send(Action::Reset)
                }
            }
            _ => {}
        }
        if matches!(self.view, Screen::Advice(_) | Screen::Full(..)) {
            let full = matches!(self.view, Screen::Full(..));
            let preset = if full { "Save as preset" } else { "" };
            if !full {
                center(ui, 464., 15., LABEL, "Save as preset");
                if hit(ui, rect(140., 448., 140., 32.)) {
                    if let Some(p) = self.suggestion.clone() {
                        self.library.begin(p, true)
                    }
                }
            }
            match footer(
                ui,
                preset,
                if self.details.revert {
                    "Go back"
                } else {
                    "Save this change"
                },
                true,
            ) {
                -1 => {
                    if let Some(p) = self.suggestion.clone() {
                        self.library.begin(p, true)
                    }
                }
                1 => send(Action::Save),
                _ => {}
            }
        }
    }
}

fn copy_command(ctx: &Context, cmd: &str) {
    ctx.copy_text(cmd.to_owned())
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.assist.poll(ctx);
        self.boost.poll(ctx);
        if self.capture.is_none() {
            if ctx.input(|i| i.viewport().close_requested()) {
                self.assist.engine.halt()
            }
            self.boost.close_check(ctx);
        }
        for (s, choice, details, live, suggestion, status, identity) in self.rx.try_iter() {
            if matches!(s, Screen::Riding(_) | Screen::Paused | Screen::Armed) {
                self.home_screen = false;
                self.assist.open = false;
                self.boost.open = false;
                self.library.close();
                self.adjust = false;
            } else {
                self.cancel = false
            }
            self.identity = identity;
            if !matches!(s, Screen::Ready(_) | Screen::Choose(_)) {
                self.profiles = Default::default()
            }
            self.live = live;
            self.suggestion = suggestion;
            self.status = status;
            self.choice = choice;
            self.details = details;
            let g = choice.0.guide();
            self.guide = g;
            self.view = s;
            if matches!(self.view, Screen::Ready(_) | Screen::Riding(_)) {
                self.adjust = false
            }
        }
        if let Some((_, i, 0)) = &self.capture {
            ctx.data_mut(|d| {
                d.insert_temp(
                    Id::new("preview-offset"),
                    match SHOTS[*i] {
                        "MX-jumps" => 180f32,
                        "MX-feel" | "SX-feel" => 800f32,
                        _ => 0f32,
                    },
                )
            });
            self.scene(SHOTS[*i]);
        }
        CentralPanel::default()
            .frame(eframe::egui::Frame::new().fill(BLACK))
            .show(ctx, |ui| self.body(ui));
        if let Some((dir, i, n)) = &mut self.capture {
            *n += 1;
            if *n == 6 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
            }
            let shot = ctx.input(|x| {
                x.events.iter().find_map(|e| {
                    if let EventUI::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(im) = shot {
                let data: Vec<u8> = im.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(
                    dir.join(format!("{}.png", SHOTS[*i])),
                    &data,
                    im.width() as u32,
                    im.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                *i += 1;
                *n = 0;
                if *i == SHOTS.len() {
                    self.capture = None;
                    ctx.send_viewport_cmd(ViewportCommand::Close)
                }
            }
            ctx.request_repaint_after(Duration::from_millis(32))
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.boost.shutdown();
        self.assist.engine.shutdown();
        let _ = self.tx.send(Action::Exit);
    }
}
use eframe::egui::Event as EventUI;
#[cfg(test)]
mod pause_tests {
    use super::*;
    use mx_tuner::memory::Frame as Data;
    fn frame(tick: i32) -> Data {
        let mut bike = [0; 32];
        bike[..5].copy_from_slice(b"fc450");
        Data {
            tick,
            track: 13,
            model: 74,
            identity: 100,
            bike,
            settings: [
                92., 75., 85., 60., 100., 45., 85., 85., 70., 89., 88., 45., 80.,
            ],
            vel: [30., 0., 0.],
            travel: [0.4, 0.4],
            rear_raw: if tick % 900 < 8 { 1.04 } else { 0.4 },
            ..Data::default()
        }
    }
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap()
        }
    }
    fn setup() -> (Temp, Session) {
        let dir = std::env::temp_dir().join(format!(
            "mx-pause-{}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let mut s = Session::new(dir.clone());
        s.setups = dir.join("game");
        s.event(Event::Sample(frame(100), None));
        s.event(Event::Status("Paused"));
        (Temp(dir), s)
    }
    #[test]
    fn live_clock_and_saved_ride_exclude_falls() {
        let (_temp, mut s) = setup();
        s.action(Action::Toggle);
        for tick in 101..301 {
            let mut f = frame(tick);
            if (201..261).contains(&tick) {
                f.lean = 80.
            }
            s.event(Event::Sample(f, None))
        }
        assert_eq!(s.ticks, 36 + 40);
        s.action(Action::Toggle);
        let saved = Ride::load(s.finished.as_ref().unwrap()).unwrap();
        assert_eq!(saved.falls, 1);
        assert_eq!(s.details.falls, 1);
        assert_eq!(saved.points.len(), 76);
        assert_eq!(saved.points[0].lean, Some(0.));
    }
    #[test]
    fn assist_blocks_start_and_allows_clean_restart() {
        let (_temp, mut s) = setup();
        s.assist_state(None, true);
        assert_eq!(s.record_status(), Some("Close Lean Assist to record"));
        s.action(Action::Toggle);
        assert!(s.rec.is_none());
        s.assist_state(Some([0; 16]), false);
        s.action(Action::Toggle);
        assert!(s.rec.is_some());
        s.assist_state(None, true);
        assert!(s.rec.is_none());
        assert_eq!(s.screen(), Screen::Problem("Close Lean Assist to record"));
    }
    #[test]
    fn assist_cancels_even_while_paused() {
        for interrupted in [true, false] {
            let (_temp, mut s) = setup();
            s.action(Action::Toggle);
            s.event(Event::Sample(frame(101), None));
            s.event(Event::Status("Paused"));
            assert!(s.rec.is_some());
            s.assist_state(Some([1; 16]), interrupted);
            assert!(s.rec.is_none() && s.ride.points.is_empty() && s.finished.is_none());
            assert!(!s.dir.join("rides").exists());
            assert_eq!(s.screen(), Screen::Problem("Close Lean Assist to record"));
        }
    }
    #[test]
    fn ride_1798340681_fc450_all_tracks() {
        let Some(real) = std::env::var_os("MX_TEST_RIDE") else {
            return;
        };
        let (_tmp, mut s) = setup();
        let path = s.dir.join("rides/Ride-1798340681.mxr");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(real, &path).unwrap();
        s.ride = Ride::load(&path).unwrap();
        s.finished = Some(path.clone());
        let report = analyze(&s.ride);
        let settings = s.ride.settings.unwrap();
        let sx = Profile(Guide::SX, Class::C450);
        let mx = Profile(Guide::MX, Class::C450);
        assert_eq!((sx.matches(&settings), mx.matches(&settings)), (12, 8));
        s.active = Some(mx);
        s.outcome = Some(s.evaluate(&path, &report));
        assert_eq!(s.screen(), Screen::Mismatch(Guide::Hybrid));
        assert!(s.plan.changes.is_empty());
        s.action(Action::Save);
        assert_eq!(s.screen(), Screen::Mismatch(Guide::Hybrid));
        for track in [Track::Hybrid, Track::SX, Track::Sand] {
            s.action(Action::Select(track));
            assert_eq!(s.choice.0, track);
            assert_eq!(s.details.bike, "fc450(2017)");
            assert_eq!(s.plan.changes.len(), 1);
            let c = &s.plan.changes[0];
            assert_eq!(
                (tune::NAMES[c.index], c.old, c.new),
                ("Shock spring rate", 45., 50.)
            );
            assert!(matches!(s.screen(), Screen::Advice(_)));
        }
        let older = [
            90., 63., 75., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
        ];
        s.ride.settings = Some(older);
        s.outcome = Some(s.evaluate(&path, &report));
        assert!(s.details.mismatch.is_none());
        s.action(Action::Select(Track::MX));
        assert!(matches!(s.screen(), Screen::Advice(_)));
        assert_eq!(s.plan.changes[0].index, 8);
        assert!(s.paused)
    }
    #[test]
    fn paused_full_setup_persists_edits_and_never_overwrites() {
        let (_temp, mut s) = setup();
        let mut initial = frame(100);
        initial.settings = [
            92., 75., 85., 70., 80., 45., 85., 85., 70., 90., 80., 65., 45.,
        ];
        s.event(Event::Sample(initial, None));
        s.event(Event::Status("Paused"));
        s.action(Action::Select(Track::Sand));
        s.action(Action::RidingStyle(Style::Charge));
        let choice = Choice(Track::Sand, Style::Charge);
        assert_eq!(s.choice, choice);
        assert_eq!(Choice::load(&s.dir, 13), choice);
        assert_eq!(Choice::load(&s.dir, 99), Choice(Track::MX, Style::Charge));
        let dir = s.dir.join("rides");
        let mut previous = None;
        for trial in 0..3 {
            s.action(Action::Toggle);
            assert_eq!(s.screen(), Screen::Armed);
            for i in 0..12800 {
                let mut f = frame(101 + trial * 12800 + i);
                f.settings = initial.settings;
                if i % 1600 < 30 {
                    f.travel = [0.; 2];
                    f.rear_raw = 0.;
                    f.vel[1] = -18.
                }
                s.event(Event::Sample(f, None))
            }
            s.event(Event::Status("Paused"));
            s.action(Action::Toggle);
            let path = s.finished.clone().unwrap();
            assert_eq!(Choice::read(&path), Some(choice));
            if trial < 2 {
                assert_eq!(s.plan.changes.len(), 2);
                assert_eq!(s.plan.changes[1].index, 12);
                assert!(!s.details.full);
                let archived = dir.join(format!("Ride-100{trial}.mxr"));
                std::fs::rename(path, &archived).unwrap();
                previous = Some(archived)
            }
        }
        assert!(matches!(s.screen(), Screen::Full(..)));
        let path = s.finished.clone().unwrap();
        s.action(Action::Select(Track::MX));
        assert!(!s.details.full);
        assert_eq!(Choice::read(&path), Some(Choice(Track::MX, Style::Charge)));
        s.action(Action::Select(Track::Sand));
        assert!(s.details.full);
        s.action(Action::RidingStyle(Style::Practice));
        assert!(s.details.progress.contains("Base setup"));
        assert_eq!(Choice::read(&previous.unwrap()), Some(choice));
        s.action(Action::RidingStyle(Style::Charge));
        assert_eq!(Choice::read(&path), Some(choice));
        assert!(s.paused);
        std::fs::create_dir(&s.setups).unwrap();
        let mut data = "bike=fc450\n".to_string();
        for i in 0..13 {
            data += &format!("{}=0\n", tune::key(i))
        }
        std::fs::write(s.setups.join("mxtuner_fc450_1684"), data).unwrap();
        std::fs::write(s.setups.join("sand_charge_01"), "existing").unwrap();
        std::fs::create_dir(s.dir.join("setups")).unwrap();
        std::fs::write(s.dir.join("setups/sand_charge_02"), "local").unwrap();
        s.action(Action::Save);
        assert_eq!(
            s.screen(),
            Screen::Saved("/readsetup sand_charge_03".into())
        );
        assert_eq!(
            std::fs::read_to_string(s.setups.join("sand_charge_01")).unwrap(),
            "existing"
        );
        assert_eq!(
            std::fs::read_to_string(s.dir.join("setups/sand_charge_02")).unwrap(),
            "local"
        );
        assert_eq!(
            std::fs::read(s.setups.join("sand_charge_03")).unwrap(),
            std::fs::read(s.dir.join("setups/sand_charge_03")).unwrap()
        )
    }
    #[test]
    fn paused_arm_resume_stop_switch_save_copy() {
        let (_tmp, mut s) = setup();
        assert_eq!(s.latest, Some(frame(100)));
        assert_eq!(s.screen(), Screen::Ready(Guide::MX));
        s.action(Action::Select(Track::SX));
        assert_eq!(s.screen(), Screen::Ready(Guide::SX));
        s.action(Action::Toggle);
        assert_eq!(s.screen(), Screen::Armed);
        assert_eq!(s.ride.settings, Some(frame(100).settings));
        let mut still = frame(101);
        still.vel = [0.; 3];
        s.event(Event::Sample(still, None));
        assert_eq!(s.ticks, 0);
        for i in 102..3942 {
            s.event(Event::Sample(frame(i), None))
        }
        s.event(Event::Status("Paused"));
        assert_eq!(s.screen(), Screen::Paused);
        assert_eq!(s.ticks, 3840);
        for _ in 0..80 {
            s.event(Event::Rate(0))
        }
        assert_eq!(s.ticks, 3840);
        for i in 3942..7782 {
            s.event(Event::Sample(frame(i), None))
        }
        s.event(Event::Status("Paused"));
        assert_eq!(s.ticks, 7680);
        s.action(Action::Toggle);
        assert!(matches!(s.screen(), Screen::Advice(_)));
        assert_eq!(s.plan.changes[0].new, 50.);
        let path = s.finished.clone();
        assert_eq!(analyze(&s.ride).seconds, 60.);
        s.action(Action::Select(Track::MX));
        assert_eq!(s.screen(), Screen::Mismatch(Guide::Hybrid));
        assert!(s.plan.changes.is_empty());
        assert_eq!(s.active.unwrap().0, Guide::MX);
        assert_eq!(s.finished, path);
        assert_eq!(Choice::load(&s.dir, 13).0, Track::MX);
        s.action(Action::Select(Track::Hybrid));
        assert_eq!(s.plan.changes[0].new, 50.);
        std::fs::create_dir(&s.setups).unwrap();
        let mut data = "bike=fc450\n".to_string();
        for i in 0..13 {
            data += &format!("{}=0\n", tune::key(i))
        }
        std::fs::write(s.setups.join("mxtuner_fc450_1684"), data).unwrap();
        s.action(Action::Save);
        let Screen::Saved(cmd) = s.screen() else {
            panic!("save failed")
        };
        let name = cmd.strip_prefix("/readsetup ").unwrap();
        assert_eq!(name, "hybrid_practice_01");
        let bytes = std::fs::read(s.setups.join(name)).unwrap();
        assert_eq!(
            bytes,
            std::fs::read(s.dir.join("setups").join(name)).unwrap()
        );
        let output = Context::default().run(Default::default(), |ctx| copy_command(ctx, &cmd));
        assert!(output
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c,OutputCommand::CopyText(text) if text==&cmd)));
    }
    #[test]
    fn switch_changes_target_immediately() {
        let (_tmp, mut s) = setup();
        let mut initial = frame(100);
        initial.settings = [
            92., 75., 85., 70., 80., 45., 85., 85., 70., 90., 80., 65., 45.,
        ];
        s.event(Event::Sample(initial, None));
        s.event(Event::Status("Paused"));
        s.action(Action::Toggle);
        for i in 101..7781 {
            let mut f = frame(i);
            f.settings = initial.settings;
            s.event(Event::Sample(f, None))
        }
        s.event(Event::Status("Paused"));
        s.action(Action::Toggle);
        assert_eq!(s.plan.changes[0].index, 11);
        s.action(Action::Select(Track::SX));
        assert_eq!(s.plan.changes[0].index, 7);
        s.action(Action::Select(Track::MX));
        assert_eq!(s.plan.changes[0].index, 11);
    }
    #[test]
    fn race_track_bike_or_chassis_change_preserves_file() {
        for case in 0..5 {
            let (_tmp, mut s) = setup();
            s.action(Action::Toggle);
            s.event(Event::Sample(frame(101), None));
            s.event(Event::Status("Paused"));
            let mut f = frame(101);
            match case {
                0 => f.tick = 0,
                1 => f.track += 1,
                2 => f.model += 1,
                3 => f.identity += 1,
                _ => f.bike[0] = 99,
            }
            s.event(Event::Sample(f, None));
            assert!(s.rec.is_none());
            let file = std::fs::read_dir(s.dir.join("rides"))
                .unwrap()
                .find(|e| {
                    e.as_ref()
                        .is_ok_and(|entry| entry.path().extension().is_some_and(|x| x == "mxr"))
                })
                .unwrap()
                .unwrap()
                .path();
            let saved = Ride::load(&file).unwrap();
            assert_eq!(saved.points.len(), 1);
            assert_eq!(saved.track, 13);
            assert_eq!(saved.model, 74);
        }
    }
    #[test]
    fn clear_only_when_gone() {
        for reason in ["Game not running", "No bike loaded"] {
            let (_tmp, mut s) = setup();
            s.event(Event::Status("Viewed slot differs from local slot"));
            assert!(s.latest.is_some());
            s.event(Event::Status(reason));
            assert!(s.latest.is_none() && s.bike.is_none());
        }
    }
}
fn main() -> eframe::Result {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--practice-worker")) {
        #[cfg(feature = "active")]
        mx_tuner::boost::run();
        return Ok(());
    }
    let icon = IconData {
        rgba: include_bytes!("../icon.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: ViewportBuilder::default()
            .with_inner_size([420., 560.])
            .with_resizable(false)
            .with_icon(icon),
        ..Default::default()
    };
    let (tasks, finished) = mpsc::channel();
    let result = eframe::run_native(
        "MX Suite",
        opts,
        Box::new(move |c| Ok(Box::new(App::new(&c.egui_ctx, tasks)))),
    );
    // Do not hold up an egui frame to wait for the session and log workers.
    for task in finished.try_iter() {
        let _ = task.join();
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use mx_tuner::memory::Frame as Data;
    #[test]
    fn timing_and_pause() {
        let mut s = Session::new(PathBuf::new());
        let sample = |tick, speed| {
            Event::Sample(
                Data {
                    tick,
                    vel: [speed, 0., 0.],
                    track: 13,
                    model: 28,
                    ..Default::default()
                },
                None,
            )
        };
        assert_eq!(s.screen(), Screen::Ready(Guide::MX));
        s.bike = Some(Bike(28, [0; 32]));
        s.class = Some(Class::C250);
        s.event(sample(0, 0.));
        assert_eq!(s.screen(), Screen::Ready(Guide::MX));
        s.action(Action::Toggle);
        s.event(sample(1, 0.));
        assert_eq!(s.ticks, 0);
        for t in 2..4098 {
            s.event(sample(t, 35.))
        }
        assert_eq!(s.screen(), preview(1));
        s.event(Event::Status("Paused"));
        assert_eq!(s.screen(), Screen::Paused);
        for t in 5000..8584 {
            s.event(sample(t, 35.))
        }
        assert_eq!(s.screen(), preview(2));
        assert_eq!(analyze(&s.ride).seconds, 60.);
        assert_eq!(progress(32), "32 / 60 s");
        assert_eq!(progress(60), "Enough data");
    }
    #[test]
    fn short_reasons() {
        for index in 0..13 {
            for reason in [
                "packing",
                "secondary",
                "dives",
                "landing",
                "bump",
                "sustained",
            ] {
                let c = Change {
                    index,
                    old: 70.,
                    new: 75.,
                    reason: reason.into(),
                    confidence: "Low",
                };
                for revert in [true, false] {
                    let text = card(&c, revert).reason;
                    assert!(text.split_whitespace().count() <= 8 && !text.contains('%'))
                }
            }
        }
        assert_eq!(result(&Plan::default()), Screen::Keep);
        assert!(matches!(preview(3),Screen::Advice(c) if c.len()==2&&c[0].value=="60 → 65"));
    }
    #[test]
    fn record_stop_and_rearm() {
        let dir = std::env::temp_dir().join(format!(
            "mx-minimal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let mut s = Session::new(dir.clone());
        s.status = None;
        s.bike = Some(Bike(28, [0; 32]));
        s.class = Some(Class::C250);
        s.action(Action::Toggle);
        for tick in 0..7680 {
            s.event(Event::Sample(
                Data {
                    tick,
                    vel: [30., 0., 0.],
                    travel: [0.4; 2],
                    settings: [
                        90., 63., 75., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
                    ],
                    rear_raw: 0.4,
                    track: 13,
                    model: 28,
                    ..Default::default()
                },
                None,
            ))
        }
        s.action(Action::Toggle);
        assert_eq!(s.screen(), Screen::Keep);
        let file = std::fs::read_dir(dir.join("rides"))
            .unwrap()
            .find(|e| {
                e.as_ref()
                    .is_ok_and(|entry| entry.path().extension().is_some_and(|x| x == "mxr"))
            })
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(Ride::load(&file).unwrap().points.len(), 7680);
        s.action(Action::Toggle);
        assert_eq!(s.screen(), Screen::Riding(0));
        std::fs::remove_file(file.with_extension("MX")).unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir.join("rides")).unwrap();
        std::fs::remove_dir(dir).unwrap()
    }
}
