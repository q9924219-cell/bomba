use std::path::Path;
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AssistConfig {
    pub strength: f64,
    pub window: f64,
    pub limit: f64,
}
impl AssistConfig {
    pub const NORMAL: Self = Self {
        strength: 1.,
        window: 0.40,
        limit: 70.,
    };
    pub const PRESETS: [Self; 3] = [
        Self {
            strength: 0.80,
            window: 0.25,
            limit: 40.,
        },
        Self::NORMAL,
        Self {
            strength: 1.25,
            window: 0.60,
            limit: 110.,
        },
    ];
    pub fn preset(k: f64) -> Self {
        Self::PRESETS[if k < 1. {
            0
        } else if k > 1. {
            2
        } else {
            1
        }]
    }
    pub fn validated(self) -> Option<Self> {
        [self.strength, self.window, self.limit]
            .iter()
            .all(|x| x.is_finite())
            .then(|| Self {
                strength: self.strength.clamp(0.8, 1.25),
                window: self.window.clamp(0.25, 0.6),
                limit: self.limit.clamp(40., 110.),
            })
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub mode: usize,
    pub custom: AssistConfig,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: if cfg!(feature = "active") { 2 } else { 0 },
            custom: AssistConfig::NORMAL,
        }
    }
}
impl Settings {
    pub fn observe(self) -> bool {
        !cfg!(feature = "active") || self.mode == 0
    }
    pub fn config(self) -> AssistConfig {
        if self.observe() {
            AssistConfig::NORMAL
        } else if self.mode == 4 {
            self.custom
        } else {
            AssistConfig::PRESETS
                .get(self.mode - 1)
                .copied()
                .unwrap_or(AssistConfig::NORMAL)
        }
    }
    pub fn checked(self) -> Option<Self> {
        if self.mode > 4 {
            return None;
        }
        Some(Self {
            mode: if cfg!(feature = "active") {
                self.mode
            } else {
                0
            },
            custom: self.custom.validated()?,
        })
    }
    fn parse(s: &str) -> Option<Self> {
        let mut v = s.split_whitespace();
        let mode = v.next()?.parse().ok()?;
        let mut n = || v.next()?.parse().ok();
        let custom = AssistConfig {
            strength: n()?,
            window: n()?,
            limit: n()?,
        };
        if v.next().is_some() {
            return None;
        }
        Self { mode, custom }.checked()
    }
    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(root.join("lean-assist.txt"))
            .ok()
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default()
    }
    pub(super) fn save(self, root: &Path) -> std::io::Result<()> {
        let c = self.custom;
        std::fs::write(
            root.join("lean-assist.txt"),
            format!("{} {} {} {}\n", self.mode, c.strength, c.window, c.limit),
        )
    }
}
#[test]
fn invalid_settings() {
    for s in [
        "",
        "4 1 2",
        "4 NaN 0.4 70",
        "1 1 inf 70",
        "2 1 0.4 -inf",
        "9 1 0.4 70",
        "2 1 0.4 70 extra",
    ] {
        assert_eq!(Settings::parse(s), None);
        assert_eq!(
            Settings::parse(s).unwrap_or_default().config(),
            AssistConfig::NORMAL
        )
    }
    let a = Settings::parse("4 10 -1 800").unwrap();
    assert_eq!(
        a.custom,
        AssistConfig {
            strength: 1.25,
            window: 0.25,
            limit: 110.
        }
    );
    assert_eq!(
        Settings::parse("4 0 1 -1").unwrap().custom,
        AssistConfig {
            strength: 0.8,
            window: 0.6,
            limit: 40.
        }
    );
    assert_eq!(Settings { mode: 0, ..a }.config(), AssistConfig::NORMAL);
}
