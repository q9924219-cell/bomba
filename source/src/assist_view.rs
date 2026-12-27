use super::*;
use mx_tuner::assist::{AssistConfig, AssistEngine, Exclusion, Settings, Status};
use std::sync::{
    atomic::{AtomicBool, Ordering::SeqCst},
    Arc,
};
pub struct Panel {
    pub open: bool,
    pub running: bool,
    pub engine: AssistEngine,
    pub keys: Arc<[AtomicBool; 2]>,
    settings: Settings,
    text: &'static str,
    wait: String,
    values: Option<[f64; 3]>,
    save_failed: bool,
}
impl Panel {
    pub fn new(root: PathBuf, gate: Exclusion, capture: bool) -> Self {
        let settings = if capture {
            Settings::default()
        } else {
            Settings::load(&root)
        };
        Self {
            open: false,
            running: false,
            keys: Arc::new([AtomicBool::new(false), AtomicBool::new(false)]),
            engine: AssistEngine::new(root, gate),
            settings,
            text: "Off",
            wait: String::new(),
            values: None,
            save_failed: false,
        }
    }
    pub fn scene(&mut self, id: &str) {
        self.open = id.starts_with("Lean-");
        self.wait = match id {
            "Lean-check" => "Checking bike 45%",
            "Lean-turns" => "Checking bike. Take some turns",
            "Lean-wait" | "Home-wait" => "Waiting for offline practice",
            "Lean-paused" => "Paused until next race",
            "Lean-fail" => "Bike check failed",
            _ => "",
        }
        .into();
        self.running = !self.wait.is_empty()
            || matches!(
                id,
                "Home-both" | "Lean-active" | "Lean-observe" | "Home-assist"
            );
        self.text = match id {
            "Lean-observe" => "Observing",
            "Lean-active" | "Home-assist" => "Active",
            "Lean-error" => "Offline practice only",
            _ => "Off",
        };
        self.values = (self.running && self.wait.is_empty()).then_some([
            -55.4,
            29.8,
            if id == "Lean-active" { -15.6 } else { 0. },
        ]);
        self.settings = Settings {
            mode: match id {
                "Lean-observe" => 0,
                "Lean-light" => 1,
                "Lean-strong" => 3,
                "Lean-active" | "Lean-custom" => 4,
                _ => 2,
            },
            custom: AssistConfig {
                strength: 1.12,
                window: 0.48,
                limit: 85.,
            },
        };
    }
    pub fn badge(&self) -> Option<&'static str> {
        self.running.then_some(if self.values.is_some() {
            "On"
        } else {
            "Waiting"
        })
    }
    pub fn poll(&mut self, ctx: &Context) {
        for msg in self.engine.rx.try_iter() {
            match msg {
                Status::Waiting(t) => {
                    self.values = None;
                    self.wait = t;
                }
                Status::End(t) => {
                    self.wait.clear();
                    self.running = false;
                    self.text = t;
                    self.values = None;
                }
                Status::Live {
                    roll,
                    mph,
                    action,
                    observe,
                } => {
                    self.wait.clear();
                    self.text = if observe { "Observing" } else { "Active" };
                    self.values = Some([roll, mph, action]);
                }
                Status::SaveFailed => self.save_failed = true,
            }
        }
        if self.running || self.open {
            ctx.request_repaint_after(Duration::from_millis(66));
        }
    }
    pub fn key_warning(&self) -> Option<&'static str> {
        match (self.keys[0].load(SeqCst), self.keys[1].load(SeqCst)) {
            (true, true) => Some("Ctrl+Shift+R and Ctrl+Shift+L unavailable"),
            (true, false) => Some("Ctrl+Shift+R unavailable"),
            (false, true) => Some("Ctrl+Shift+L unavailable"),
            _ => None,
        }
    }
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        if home_link(ui) {
            return true;
        }
        title(ui, "Lean assist");
        let prev = self.settings;
        let names = ["Observe", "Light", "Normal", "Strong", "Custom"];
        if cfg!(feature = "active") {
            let d = row(ui, 114., "Mode", names[prev.mode], true);
            if d != 0 {
                self.settings.mode = cycle(prev.mode, d, names.len())
            }
        } else {
            txt(ui, 24., 114., LEFT, 15., LABEL, "Mode");
            txt(ui, 311., 114., CENTER, 15., WHITE, "Observe");
            line(ui, 24., 131., 372., RULE)
        }
        let editable = !self.settings.observe();
        let mut c = self.settings.config();
        let a = slider(
            ui,
            162.,
            "Strength",
            &mut c.strength,
            0.8,
            1.25,
            100.,
            "",
            editable,
        );
        let b = slider(
            ui,
            220.,
            "Reaction window",
            &mut c.window,
            0.25,
            0.60,
            100.,
            " s",
            editable,
        );
        let d = slider(
            ui,
            278.,
            "Correction limit",
            &mut c.limit,
            40.,
            110.,
            1.,
            "°/s",
            editable,
        );
        if a || b || d {
            self.settings = Settings { mode: 4, custom: c }
        }
        if self.settings != prev {
            self.engine.update(self.settings);
        }
        for (i, name) in ["Status", "Lean angle", "Speed", "Correction"]
            .iter()
            .enumerate()
        {
            let y = 342. + i as f32 * 32.;
            txt(ui, 24., y, LEFT, 15., LABEL, name);
            let s = if i == 0 {
                fit(
                    ui,
                    if self.wait.is_empty() {
                        self.text
                    } else {
                        &self.wait
                    },
                    15.,
                    295.,
                )
            } else if let Some([r, m, a]) = self.values {
                match i {
                    1 => format!("{r:.1}°"),
                    2 => format!("{m:.1} mph"),
                    _ => format!("{a:.1}°/s"),
                }
            } else {
                "—".into()
            };
            txt(ui, 396., y, RIGHT, 15., WHITE, &s);
        }
        if let Some(s) = self
            .key_warning()
            .or(self.save_failed.then_some("Could not save settings"))
        {
            center(ui, 466., 15., LABEL, s)
        }
        if footer(ui, "", if self.running { "Stop" } else { "Start" }, true) > 0 {
            if self.running {
                self.engine.halt();
                self.wait.clear();
                self.text = "Stopping"
            } else {
                match self.engine.start(self.settings) {
                    Ok(()) => {
                        self.running = true;
                        self.text = "Starting";
                        self.values = None
                    }
                    Err(e) => self.text = e,
                }
            }
        }
        false
    }
}
pub(super) fn slider(
    ui: &Ui,
    y: f32,
    name: &str,
    v: &mut f64,
    min: f64,
    max: f64,
    steps: f64,
    unit: &str,
    enabled: bool,
) -> bool {
    let prev = *v;
    let track = rect(24., y + 12., 372., 27.);
    if enabled {
        let resp = ui
            .interact(track, Id::new(name), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() || resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                *v = (((min + (max - min) * ((p.x - 27.) as f64 / 366.).clamp(0., 1.)) * steps)
                    .round()
                    / steps)
                    .clamp(min, max);
            }
        }
    }
    let color = if enabled { WHITE } else { DIM };
    let display = if unit == "%" {
        if *v == 0. {
            "Stock".into()
        } else {
            format!("+{v:.0}%")
        }
    } else if steps == 1. {
        format!("{v:.0}{unit}")
    } else {
        format!("{v:.2}{unit}")
    };
    txt(ui, 24., y, LEFT, 15., LABEL, name);
    txt(ui, 396., y, RIGHT, 15., color, &display);
    let x = 27. + 366. * ((*v - min) / (max - min)) as f32;
    ui.painter()
        .rect_filled(rect(24., y + 24., 372., 2.), 0., BORDER);
    ui.painter()
        .rect_filled(rect(24., y + 24., x - 24., 2.), 0., color);
    ui.painter()
        .rect_filled(rect(x - 3., y + 18., 6., 14.), 0., color);
    *v != prev
}
