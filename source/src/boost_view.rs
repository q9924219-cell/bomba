use super::*;
use mx_tuner::MAX_BOOST;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    time::Instant,
};
fn levels(s: &str) -> (f64, f64) {
    let mut words = s.split_whitespace();
    match (
        words.next().and_then(|x| x.parse::<u8>().ok()),
        words.next().and_then(|x| x.parse::<u8>().ok()),
        words.next(),
    ) {
        (Some(a), Some(b), None) if a <= MAX_BOOST && b <= MAX_BOOST => (a.into(), b.into()),
        _ => (10., 10.),
    }
}
#[test]
fn validated_levels() {
    for s in ["", "100 101", "101 100", "NaN 1", "1 -2", "2 4 5"] {
        assert_eq!(levels(s), (10., 10.))
    }
    assert_eq!(levels("0 30"), (0., 30.));
    for i in 0..=100 {
        assert_eq!(levels(&format!("{i} {i}")), (i as f64, i as f64));
    }
}
struct Worker {
    child: Child,
    messages: mpsc::Receiver<String>,
    ping: Instant,
}
impl Worker {
    fn launch() -> std::io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--practice-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let pipe = child.stdout.take().unwrap();
        let (tx, messages) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            messages,
            ping: Instant::now(),
        })
    }
    fn send(&mut self, msg: &str) {
        if let Some(input) = self.child.stdin.as_mut() {
            if writeln!(input, "{msg}").is_err() {
                self.child.stdin.take();
            }
        }
        self.ping = Instant::now();
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.send("quit");
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}
pub struct Panel {
    pub open: bool,
    gate: Exclusion,
    lease: Option<mx_tuner::assist::Lease>,
    worker: Option<Worker>,
    grip: f64,
    power: f64,
    status: String,
    active: bool,
    stopping: bool,
    restored: bool,
    pub failed: bool,
    path: PathBuf,
    closing: bool,
    ack: bool,
}
impl Panel {
    pub fn new(gate: Exclusion, path: PathBuf) -> Self {
        let (grip, power) = levels(&std::fs::read_to_string(&path).unwrap_or_default());
        Self {
            open: false,
            gate,
            lease: None,
            worker: None,
            grip,
            power,
            path,
            closing: false,
            ack: false,
            status: String::new(),
            active: false,
            stopping: false,
            restored: false,
            failed: false,
        }
    }
    pub fn notice(&self) -> Option<&'static str> {
        if self.failed {
            Some("Restore unverified. Restart MX Simulator.")
        } else if self.active {
            Some("On")
        } else if self.worker.is_some() || self.status.starts_with("Waiting") {
            Some("Waiting")
        } else {
            None
        }
    }
    pub fn scene(&mut self, id: &str) {
        self.open = id.starts_with("Boost-");
        self.active = matches!(id, "Boost-on" | "Home-both");
        self.failed = id == "Boost-failed";
        self.status = match id {
            "Boost-wait" | "Home-wait" => "Waiting for offline practice",
            "Boost-race" => "Waiting for race",
            _ => "",
        }
        .into();
        self.grip = if self.active { MAX_BOOST.into() } else { 10. };
        self.power = if self.active { 0. } else { 10. };
    }
    fn start(&mut self) {
        if std::env::var_os("MX_CAPTURE").is_some() || !cfg!(feature = "active") || self.failed {
            return;
        }
        let Some(lock) = self.gate.boost() else {
            self.status = "Stop recording first".into();
            return;
        };
        match Worker::launch() {
            Ok(mut w) => {
                self.lease = Some(lock);
                self.status = "Checking offline practice…".into();
                self.restored = false;
                self.stopping = false;
                w.send(&format!("start {} {}", self.grip, self.power));
                self.worker = Some(w);
            }
            Err(_) => self.status = "Could not start MX Practice".into(),
        }
    }
    fn stop(&mut self) {
        if let Some(w) = &mut self.worker {
            self.stopping = true;
            self.status = "Restoring original values…".into();
            w.send("off");
        }
    }
    pub fn close_check(&mut self, ctx: &Context) {
        if self.ack {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && (self.worker.is_some() || self.failed) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.closing = true;
            if !self.stopping {
                self.stop()
            }
        }
        if self.closing && self.worker.is_none() && !self.failed {
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
    }
    pub fn shutdown(&mut self) {
        self.worker.take();
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(w) = &mut self.worker else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        if !self.stopping && w.ping.elapsed() > Duration::from_millis(500) {
            w.send("ping");
        }
        loop {
            match w.messages.try_recv() {
                Ok(msg) => {
                    if let Some(s) = msg.strip_prefix("WAIT ") {
                        if !self.stopping {
                            self.active = false;
                            self.status = s.into();
                        }
                    } else if msg.starts_with("ON ") {
                        if !self.stopping {
                            self.active = true;
                            self.status = String::new();
                        }
                    } else if msg.starts_with("OFF ") {
                        self.active = false;
                        self.restored = true;
                        self.status = "Original grip and power restored".into();
                    } else if let Some(e) = msg.strip_prefix("ERROR ") {
                        self.status = e.into();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.worker.take();
                    self.active = false;
                    self.stopping = false;
                    if self.restored {
                        self.lease.take();
                    } else {
                        self.failed = true;
                        self.status = "Restore unverified. Restart MX Simulator.".into();
                    }
                    break;
                }
            }
        }
    }
    pub fn show(&mut self, ui: &Ui) -> bool {
        if self.failed {
            center(
                ui,
                252.,
                15.,
                WHITE,
                "Restart MX Simulator before riding again",
            );
            if footer(ui, "", "Close", true) > 0 {
                self.ack = true;
                ui.ctx().send_viewport_cmd(ViewportCommand::Close)
            }
            return false;
        }
        let back = home_link(ui);
        title(ui, "Grip and power");
        if !cfg!(feature = "active") {
            center(ui, 268., 15., LABEL, "Unavailable in this build");
            return back;
        }
        txt(
            ui,
            24.,
            113.,
            LEFT,
            15.,
            LABEL,
            "Offline only. Stock to +100% in 1% steps.",
        );
        let running = self.notice().is_some();
        let enabled = !self.stopping && !self.failed;
        let grip = assist_view::slider(
            ui,
            173.,
            "Extra grip",
            &mut self.grip,
            0.,
            MAX_BOOST.into(),
            1.,
            "%",
            enabled,
        );
        let power = assist_view::slider(
            ui,
            253.,
            "Extra power",
            &mut self.power,
            0.,
            MAX_BOOST.into(),
            1.,
            "%",
            enabled,
        );
        let zero = self.grip == 0. && self.power == 0.;
        if grip || power {
            if std::env::var_os("MX_CAPTURE").is_none()
                && std::fs::write(&self.path, format!("{} {}\n", self.grip, self.power)).is_err()
            {
                self.status = "Cannot save levels".into()
            }

            if zero {
                self.stop()
            } else if let Some(w) = &mut self.worker {
                w.send(&format!("set {} {}", self.grip, self.power))
            }
        }
        line(ui, 24., 326., 372., RULE);
        txt(ui, 24., 356., LEFT, 15., LABEL, "Status");
        let label = if self.stopping {
            "Restoring"
        } else if self.active {
            "On"
        } else if running {
            &self.status
        } else {
            "Off"
        };
        txt(
            ui,
            396.,
            356.,
            RIGHT,
            15.,
            WHITE,
            &fit(ui, label, 15., 294.),
        );
        if !running {
            center(ui, 401., 15., LABEL, &fit(ui, &self.status, 15., 372.))
        }
        if zero {
            center(ui, 463., 15., LABEL, "Increase grip or power first")
        }
        if footer(
            ui,
            "",
            if running { "Turn off" } else { "Turn on" },
            !self.failed && !self.stopping && (running || !zero),
        ) > 0
        {
            if running {
                self.stop()
            } else {
                self.start()
            }
        }
        back
    }
}
