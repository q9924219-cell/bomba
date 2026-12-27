use super::*;
#[path = "builder.rs"]
mod builder;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
type Numbers = [f64; 13];
const FIELDS: [&str; 7] = ["HSC", "LSC", "HSR", "LSR", "Spring", "Preload", "Oil"];
pub const NEED: &str = "Save a setup for this bike in the game first";
pub fn bike(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .trim_matches('\0')
        .trim()
        .to_string()
}
fn class(b: &str) -> Option<Class> {
    let mut data = [0; 32];
    let len = b.len().min(32);
    data[..len].copy_from_slice(&b.as_bytes()[..len]);
    Bike(0, data).detect()
}
fn size(c: Class) -> &'static str {
    if c == Class::C250 {
        "250"
    } else {
        "450"
    }
}
fn valid(s: &Numbers) -> bool {
    s.iter().all(|v| (0.0..=100.).contains(v))
}
fn clean(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    stamp: Option<builder::Stamp>,
    path: Option<PathBuf>,
    name: String,
    bike: String,
    class: Class,
    track: Track,
    s: Numbers,
}
impl Item {
    pub fn new(name: &str, bike: String, class: Class, track: Track, s: Numbers) -> Self {
        Self {
            stamp: None,
            path: None,
            name: name.to_owned(),
            bike,
            class,
            track,
            s,
        }
    }
    pub fn live(f: &mx_tuner::memory::Frame, c: Class) -> Self {
        Self::new("Current game", bike(&f.bike), c, Track::MX, f.settings)
    }
    fn encode(&self) -> String {
        format!(
            "MXP1\n{}\n{}\n{}\n{}\n{}\n",
            self.name.trim(),
            self.bike,
            size(self.class),
            self.track.name(),
            self.s.map(|x| x.to_string()).join(" ")
        ) + &self
            .stamp
            .as_ref()
            .filter(|x| x.bike == self.bike)
            .map(|x| x.encode())
            .unwrap_or_default()
    }
    fn load(path: PathBuf) -> Option<Self> {
        let data = fs::read_to_string(&path).ok()?;
        let mut lines = data.lines();
        if lines.next()? != "MXP1" {
            return None;
        }
        let name = lines.next()?;
        let b = lines.next()?;
        if !clean(name) || !clean(b) {
            return None;
        }
        let c = match lines.next()? {
            "250" => Class::C250,
            "450" => Class::C450,
            _ => return None,
        };
        let t = lines.next()?;
        let track = TRACKS.into_iter().find(|x| x.name() == t)?;
        let s: Numbers = lines
            .next()?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()
            .ok()?
            .try_into()
            .ok()?;
        let stamp = match lines.next() {
            None => None,
            Some("BikeRules1") => Some(builder::Stamp::parse(&mut lines)?),
            _ => return None,
        };
        if !valid(&s) || lines.next().is_some() {
            return None;
        }
        let mut p = Self::new(name, b.to_owned(), c, track, s);
        p.stamp = stamp;
        p.path = Some(path);
        Some(p)
    }
    fn game(path: &Path) -> Option<Self> {
        let data = fs::read(path).ok()?;
        let text = String::from_utf8_lossy(&data);
        let fields = text
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k, v.trim()));
        let b = fields.clone().find(|(k, _)| *k == "bike")?.1;
        if !clean(b) || fields.clone().filter(|(k, _)| *k == "bike").count() != 1 {
            return None;
        }
        let mut s = [0.; 13];
        for (i, v) in s.iter_mut().enumerate() {
            let key = tune::key(i);
            *v = fields.clone().find(|(k, _)| *k == key)?.1.parse().ok()?;
        }
        tune::render(&data, b, s).ok()?;
        let c = class(b).unwrap_or(Class::C250);
        let track = if Profile(Guide::MX, c).matches(&s) == 13 {
            Track::MX
        } else {
            Track::Hybrid
        };
        Some(Self::new(
            &path.file_name()?.to_string_lossy(),
            b.into(),
            c,
            track,
            s,
        ))
    }
    fn duplicate(&self) -> Self {
        let mut p = self.clone();
        p.path = None;
        p.name.push_str(" copy");
        p
    }
    fn export(&self, game: &Path) -> Result<String, &'static str> {
        let bytes = tune::matching_template(game, &self.bike, self.s).map_err(|_| NEED)?;
        let mut slug = self
            .name
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("_");
        slug.truncate(32);
        if slug.is_empty() {
            slug = "preset".into()
        }
        for n in 1..=99999 {
            let name = format!("{slug}_{n:02}");
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(game.join(&name))
            {
                Ok(mut f) => {
                    f.write_all(&bytes).map_err(|_| "Could not write setup")?;
                    return Ok(format!("/readsetup {name}"));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                _ => return Err("Could not save setup"),
            }
        }
        Err("No free setup name")
    }
}
fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
fn write_new(path: &Path, data: &str) -> io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    f.write_all(data.as_bytes())?;
    f.sync_all()
}
pub fn rides(dir: &Path) -> Vec<(PathBuf, Ride)> {
    let mut paths: Vec<_> = fs::read_dir(dir.join("rides"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mxr"))
        .collect();
    paths.sort_by_cached_key(|p| {
        let id = p
            .file_stem()
            .and_then(|x| x.to_str())
            .and_then(|s| s.strip_prefix("Ride-"))
            .and_then(|s| s.parse::<u128>().ok())
            .unwrap_or_default();
        std::cmp::Reverse((
            if id < 1_000_000_000_000 {
                id * 1000000
            } else {
                id
            },
            p.metadata().and_then(|m| m.modified()).ok(),
        ))
    });
    paths
        .into_iter()
        .filter_map(|p| {
            let r = Ride::load(&p).ok()?;
            Some((p, r))
        })
        .collect()
}
#[derive(Clone)]
struct Draft {
    built_from: Option<Numbers>,
    item: Item,
    base: Numbers,
    last: usize,
}
impl Draft {
    fn new(item: Item) -> Self {
        Self {
            built_from: None,
            base: item.s,
            item,
            last: 0,
        }
    }
    fn profile(&self) -> Profile {
        self.item.track.profile(self.item.class, &self.base)
    }
    fn step(&mut self, i: usize, up: bool) {
        if let Some(v) = self.profile().next(i, self.item.s[i], up) {
            self.item.s[i] = v;
            self.last = i
        }
    }
    fn warning(&self) -> Option<String> {
        let p = self.profile();
        let s = self.item.s;
        let base = self.built_from.as_ref().unwrap_or(&self.base);
        if self.built_from.is_some() && builder::check(p, base, &s) {
            return None;
        }
        for i in std::iter::once(self.last).chain(0..13) {
            if self.built_from.is_some()
                && !p.table()[i].iter().any(|&n| n as f64 == s[i])
                && !(p.0 == Guide::Hybrid
                    && p.partner(i)
                        .is_some_and(|(_, j)| base[i] == s[i] && base[j] == s[j]))
            {
                return Some(format!(
                    "Check {} {}",
                    if i < 7 { "Fork" } else { "Shock" },
                    FIELDS[i % 7]
                ));
            }
            let Some((_, j)) = p.partner(i) else { continue };
            if base[i] == s[i]
                && base[j] == s[j]
                && (self.built_from.is_none() || p.0 == Guide::Hybrid)
            {
                continue;
            }
            if !builder::pair(p, &s, i, j) {
                let opts = p.table()[j]
                    .iter()
                    .filter(|&&v| {
                        let mut x = s;
                        x[j] = v as f64;
                        builder::pair(p, &x, i, j)
                    })
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                let end = if j < 7 { "Fork" } else { "Shock" };
                return Some(if opts.is_empty() {
                    format!("Change {end} {} or reset", FIELDS[i % 7])
                } else {
                    format!("{end} {} needs {opts}", FIELDS[j % 7])
                });
            }
        }
        None
    }
    fn save(&mut self, dir: &Path) -> io::Result<()> {
        let p = &self.item;
        if self
            .built_from
            .is_some_and(|s| !builder::check(self.profile(), &s, &p.s))
            || !clean(&p.name)
            || !clean(&p.bike)
            || !valid(&p.s)
            || self.warning().is_some()
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(dir)?;
        let path = p
            .path
            .clone()
            .unwrap_or_else(|| dir.join(format!("preset-{}.mxp", stamp())));
        if path.parent() != Some(dir) || path.extension().is_none_or(|e| e != "mxp") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if p.path.is_some() {
            let tmp = dir.join(format!("edit-{}.tmp", stamp()));
            write_new(&tmp, &p.encode())?;
            fs::rename(tmp, &path)?;
        } else {
            write_new(&path, &p.encode())?
        }
        self.item.path = Some(path);
        self.base = self.item.s;
        Ok(())
    }
}

#[derive(PartialEq, Eq, Copy, Clone)]
enum Page {
    Build,
    BuildTrack,
    Built,
    Changes,
    Home,
    List,
    Import,
    Sources,
    Info,
    Edit,
    View,
    Delete,
    Command,
    Message,
}
pub struct Library {
    pub track_id: i32,
    pub track_type: Track,
    builder: builder::Builder,
    dir: PathBuf,
    game: PathBuf,
    root: PathBuf,
    page: Page,
    items: Vec<Item>,
    offset: usize,
    draft: Option<Draft>,
    bikes: Vec<String>,
    message: String,
    from_result: bool,
}
impl Library {
    pub fn new(root: PathBuf, game: PathBuf) -> Self {
        let dir = root.join("setups");
        let mut lib = Self {
            track_id: -1,
            track_type: Track::MX,
            builder: Default::default(),
            root,
            dir,
            game,
            page: Page::Home,
            items: vec![],
            offset: 0,
            draft: None,
            bikes: vec![],
            message: String::new(),
            from_result: false,
        };
        lib.seed();
        lib
    }
    fn seed(&mut self) {
        if fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        for (file, b, name) in tune::STARTERS {
            let marker = self.dir.join(format!("starter-{file}.done"));
            if marker.exists() {
                continue;
            }
            let Some(mut p) = tune::game_files(&self.game)
                .into_iter()
                .find(|p| p == &self.game.join(file))
                .and_then(|p| Item::game(&p))
            else {
                continue;
            };
            if p.bike != b {
                continue;
            }
            p.name = name.into();
            p.track = Track::Hybrid;
            let path = self.dir.join(format!("starter-{file}.mxp"));
            if write_new(&path, &p.encode()).is_ok() || path.is_file() {
                let _ = write_new(&marker, "1");
            }
        }
    }
    fn presets(&self) -> Vec<Item> {
        tune::game_files(&self.dir)
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "mxp"))
            .filter_map(Item::load)
            .collect()
    }
    fn games(&self) -> Vec<Item> {
        tune::game_files(&self.game)
            .into_iter()
            .filter_map(|path| Item::game(&path))
            .collect()
    }
    pub fn open(&mut self) {
        self.seed();
        self.builder.editing = false;
        self.page = Page::List;
        self.items = self.presets();
        self.offset = 0;
        self.from_result = false;
    }
    fn sources(&mut self, live: Option<Item>) {
        self.items = live.into_iter().collect();
        if let Some((path, r)) = rides(&self.root)
            .into_iter()
            .find(|(_, r)| r.settings.is_some())
        {
            let b = bike(&r.bike);
            let t = Choice::read(&path)
                .unwrap_or_else(|| Choice::load(&self.root, r.track))
                .0;
            self.items.push(Item::new(
                "Last ride",
                b,
                Bike(r.model, r.bike)
                    .lookup(&self.root)
                    .unwrap_or(Class::C250),
                t,
                r.settings.unwrap(),
            ));
        }
        self.items.extend(self.presets());
        self.offset = 0;
        self.page = Page::Sources;
    }
    pub fn begin(&mut self, mut p: Item, from_result: bool) {
        self.builder.editing = false;
        if p.path.is_none() {
            let stem = if from_result || !clean(&p.name) {
                format!("{} {}", builder::label_bike(&p.bike), p.track.name())
            } else {
                p.name.clone()
            };
            p.name = builder::unique(&self.presets(), &stem);
        }
        self.bikes = self
            .games()
            .into_iter()
            .map(|x| x.bike)
            .chain(rides(&self.root).into_iter().map(|(_, r)| bike(&r.bike)))
            .filter(|b| clean(b))
            .collect();
        self.bikes.sort();
        self.bikes.dedup();
        self.draft = Some(Draft::new(p));
        self.from_result = from_result;
        self.page = Page::Info;
    }
    fn remove(&mut self) -> io::Result<()> {
        let path = self
            .draft
            .as_ref()
            .and_then(|d| d.item.path.as_ref())
            .ok_or(io::ErrorKind::InvalidInput)?;
        if path.parent() != Some(self.dir.as_path()) || path.extension().is_none_or(|x| x != "mxp")
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::remove_file(path)
    }
    fn back(&mut self) {
        match self.page {
            Page::Home | Page::List => self.page = Page::Home,
            Page::Info if self.from_result => self.page = Page::Home,
            Page::Build => self.page = Page::Home,
            Page::BuildTrack | Page::Changes | Page::Built => self.page = Page::Build,
            Page::Sources if self.builder.editing => self.page = Page::Edit,
            Page::Edit if self.builder.editing => {
                self.page = if self.builder.manual {
                    Page::Build
                } else {
                    Page::Built
                }
            }
            Page::Edit => self.page = Page::Info,
            Page::Command | Page::Delete => self.page = Page::View,
            Page::Message if self.from_result => self.page = Page::Home,
            _ => self.open(),
        }
    }
    pub fn active(&self) -> bool {
        self.page != Page::Home
    }
    fn fail(&mut self, msg: &str) {
        self.message = msg.into();
        self.page = Page::Message
    }

    pub fn listing(&self) -> bool {
        self.page == Page::List
    }
    pub fn returns_to_result(&self) -> bool {
        self.from_result && self.page == Page::Info
    }
    pub fn demo_build(&mut self, id: &str) {
        self.build_new();
        match id {
            name if name.starts_with("Bike-") => {
                let b = &mut self.builder;
                b.index = b
                    .bikes
                    .iter()
                    .position(|x| name.ends_with(&builder::label_bike(x)))
                    .unwrap();
                b.t = if name.contains("Hybrid") {
                    Track::Hybrid
                } else {
                    Track::MX
                };
                b.sand = false;
                b.conditions[0] = Conditions::auto(b.t);
                if name.contains("Huge") {
                    b.conditions[0].v[3] = 4
                }
                if name.contains("Rough") {
                    b.conditions[0].v[1] = 4;
                    b.conditions[0].v[6] = 4
                }
                b.rename(&self.items);
                self.generate(false)
            }
            "Built" => self.generate(false),
            "Sand-build" | "Changes" | "Sand-built" => {
                let b = &mut self.builder;
                b.index = b.bikes.iter().position(|x| x == "fc450(2017)").unwrap_or(0);
                b.t = Track::Hybrid;
                b.sand = true;
                b.conditions[0].v[3] = 4;
                b.rename(&self.items);
                if id == "Changes" {
                    self.page = Page::Changes
                } else if id == "Sand-built" {
                    self.generate(false)
                }
            }
            "Build-track" => self.page = Page::BuildTrack,
            "Manual" => self.generate(true),
            "Blank-name" => self.builder.name.clear(),
            _ => {}
        }
    }
    pub fn close(&mut self) {
        self.page = Page::Home
    }
    pub fn show(&mut self, ui: &mut Ui, live: Option<Item>) {
        if matches!(self.page, Page::List | Page::Build | Page::Command) {
            if home_link(ui) {
                self.close();
                return;
            }
        } else if back(ui) {
            self.back();
            return;
        }
        match self.page {
            Page::Build => self.build_ui(ui),
            Page::BuildTrack => self.build_track(ui),
            Page::Changes => {
                title(ui, "Setup changes");
                let (base, s) = self.preview_numbers();
                columns(ui, &s, Some(&base), false);
                if footer(ui, "", "Done", true) > 0 {
                    self.page = Page::Build
                }
            }
            Page::Built => {
                let d = self.draft.as_mut().unwrap();
                title(ui, &d.item.name);
                columns(ui, &d.item.s, None, false);
                let warning = d.warning();
                if let Some(w) = &warning {
                    missing(ui, w)
                } else if !self.builder.ridden {
                    center(ui, 466., 15., LABEL, "Starting setup, not ridden yet")
                }
                match footer(ui, "Edit", "Save", warning.is_none()) {
                    -1 => {
                        self.builder.editing = true;
                        self.page = Page::Edit
                    }
                    1 => {
                        if d.save(&self.dir).is_ok() {
                            self.builder.editing = false;
                            self.page = Page::View
                        } else {
                            self.fail("Could not save preset")
                        }
                    }
                    _ => {}
                }
            }
            Page::List | Page::Import | Page::Sources => {
                let listing = self.listing();
                let name = match self.page {
                    Page::Import => "Import",
                    Page::Sources => "Start from",
                    _ => "My setups",
                };
                title(ui, name);
                if self.items.is_empty() {
                    center(
                        ui,
                        254.,
                        17.,
                        LABEL,
                        if listing {
                            "No presets yet"
                        } else {
                            "No setups found"
                        },
                    )
                }
                let rows = self
                    .items
                    .iter()
                    .map(|p| {
                        (
                            p.name.clone(),
                            if self.page == Page::Import {
                                p.bike.clone()
                            } else {
                                p.track.name().into()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                if let Some(i) = list(ui, name, 100., &rows) {
                    let mut p = self.items[i].clone();
                    if listing {
                        self.draft = Some(Draft::new(p));
                        self.page = Page::View
                    } else {
                        if self.page == Page::Sources {
                            p.path = None;
                            p.name.clear()
                        }
                        self.begin(p, false)
                    }
                    return;
                }
                if listing {
                    match footer(ui, "Import from game", "Build new", true) {
                        -1 => {
                            self.page = Page::Import;
                            self.items = self.games()
                        }
                        1 => self.build_new(),
                        _ => {}
                    }
                }
            }
            Page::Info => {
                let d = self.draft.as_mut().unwrap();
                let p = &mut d.item;
                title(
                    ui,
                    if p.path.is_some() {
                        "Edit details"
                    } else {
                        "New setup"
                    },
                );
                field(ui, 118., "Name", &mut p.name);
                let delta = row(ui, 154., "Bike", &p.bike, true);
                if delta != 0 && !self.bikes.is_empty() {
                    let index = self.bikes.iter().position(|x| x == &p.bike).unwrap_or(0);
                    p.bike = self.bikes[cycle(index, delta, self.bikes.len())].clone();
                    p.class = class(&p.bike).unwrap_or(Class::C250);
                }
                if row(ui, 190., "Bike size", size(p.class), true) != 0 && p.bike != "rm125" {
                    p.class = if p.class == Class::C250 {
                        Class::C450
                    } else {
                        Class::C250
                    }
                }
                let types = [Track::SX, Track::MX, Track::Hybrid];
                let g = if p.track == Track::Sand {
                    if p.track.profile(p.class, &p.s).0 == Guide::Hybrid {
                        Track::Hybrid
                    } else {
                        Track::MX
                    }
                } else {
                    p.track
                };
                let delta = row(ui, 226., "Guide", g.name(), true);
                if delta != 0 {
                    p.track =
                        types[cycle(types.iter().position(|x| *x == g).unwrap_or(1), delta, 3)]
                }
                if row(
                    ui,
                    262.,
                    "Surface",
                    if p.track == Track::Sand {
                        "Sand"
                    } else {
                        "Hardpack"
                    },
                    true,
                ) != 0
                {
                    p.track = if p.track == Track::Sand {
                        g
                    } else {
                        Track::Sand
                    }
                }
                let ok = clean(&p.name) && clean(&p.bike);
                if !ok {
                    missing(
                        ui,
                        if !clean(&p.name) {
                            "Type a name first"
                        } else {
                            "Choose a bike first"
                        },
                    )
                }
                if footer(ui, "", "Edit numbers", ok) > 0 {
                    self.page = Page::Edit
                }
            }
            Page::Edit | Page::View => {
                let editing = self.page == Page::Edit;
                if editing
                    && self.builder.editing
                    && self.builder.manual
                    && link(ui, 29., "Start from")
                {
                    self.sources(live);
                    return;
                }
                let d = self.draft.as_mut().unwrap();
                title(ui, &d.item.name);
                if let Some((i, up)) = columns(ui, &d.item.s, None, editing) {
                    d.step(i, up)
                }
                if editing {
                    let warning = d.warning();
                    if let Some(w) = &warning {
                        missing(ui, w)
                    }
                    match footer(ui, "Reset", "Save", warning.is_none()) {
                        -1 => d.item.s = d.base,
                        1 => {
                            if d.save(&self.dir).is_ok() {
                                self.page = Page::View;
                                self.from_result = false;
                                self.builder.editing = false
                            } else {
                                self.fail("Could not save preset")
                            }
                        }
                        _ => {}
                    }
                } else {
                    txt(
                        ui,
                        24.,
                        446.,
                        LEFT,
                        15.,
                        LABEL,
                        &fit(
                            ui,
                            &format!("{} · {}", d.item.bike, d.item.track.name()),
                            15.,
                            190.,
                        ),
                    );
                    txt(ui, 260., 446., LEFT, 15., WHITE, "Duplicate");
                    if hit(ui, rect(254., 429., 80., 34.)) {
                        let p = d.item.duplicate();
                        self.begin(p, false);
                        return;
                    }
                    if link(ui, 446., "Delete") {
                        self.page = Page::Delete;
                        return;
                    }
                    match footer(ui, "Edit", "Load in game", true) {
                        -1 => {
                            let p = d.item.clone();
                            self.begin(p, false)
                        }
                        1 => match d.item.export(&self.game) {
                            Ok(cmd) => {
                                self.message = cmd;
                                self.page = Page::Command
                            }
                            Err(msg) => self.fail(msg),
                        },
                        _ => {}
                    }
                }
            }
            Page::Delete => {
                title(ui, "Delete setup");
                center(
                    ui,
                    252.,
                    24.,
                    WHITE,
                    &format!("Delete {}?", self.draft.as_ref().unwrap().item.name),
                );
                match footer(ui, "Cancel", "Delete", true) {
                    -1 => self.page = Page::View,
                    1 => {
                        if self.remove().is_ok() {
                            self.open()
                        } else {
                            self.fail("Could not delete preset")
                        }
                    }
                    _ => {}
                }
            }
            Page::Message => {
                title(ui, "Setups");
                center(ui, 254., 24., WHITE, &self.message);
                if footer(ui, "", "Done", true) > 0 {
                    self.back()
                }
            }
            Page::Command => {
                if command(ui, &self.message) {
                    self.close()
                }
            }
            Page::Home => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Temp, Library) {
        let dir = std::env::temp_dir().join(format!(
            "mxt-preset-{}-{}-{:?}",
            std::process::id(),
            stamp(),
            std::thread::current().id()
        ));
        let game = dir.join("game");
        fs::create_dir_all(&game).unwrap();
        for (file, b, _) in tune::STARTERS {
            let data = if let Some(src) = std::env::var_os("MX_GAME_FIXTURES") {
                fs::read(PathBuf::from(src).join(file)).unwrap()
            } else {
                let mut text = format!("bike={b}\nbike_texture={b}\n");
                for (i, v) in [92, 75, 85, 60, 100, 45, 85, 85, 70, 89, 88, 50, 80]
                    .into_iter()
                    .enumerate()
                {
                    text += &format!("{}={v}.000000\n", tune::key(i))
                }
                text.into_bytes()
            };
            fs::write(game.join(file), data).unwrap()
        }
        (Temp(dir.clone()), Library::new(dir, game))
    }
    #[test]
    fn all_three_unchanged_exports_identical_and_separate() {
        let (_t, lib) = fixture();
        assert_eq!(lib.presets().len(), 3);
        for (name, b, title) in tune::STARTERS {
            let p = lib.presets().into_iter().find(|p| p.name == title).unwrap();
            assert_eq!(p.bike, b);
            assert_eq!(p.track, Track::Hybrid);
            assert_eq!(
                p.class,
                if name == "450" {
                    Class::C450
                } else {
                    Class::C250
                }
            );
            let data = fs::read(lib.game.join(name)).unwrap();
            let other =
                String::from_utf8_lossy(&data).replace("bike_texture=", "bike_texture=WRONG");
            fs::write(lib.game.join(format!("newer{name}")), other).unwrap();
            let first = p.export(&lib.game).unwrap();
            let second = p.export(&lib.game).unwrap();
            assert_ne!(first, second);
            for cmd in [first, second] {
                let path = lib.game.join(cmd.strip_prefix("/readsetup ").unwrap());
                assert_ne!(path, lib.game.join(name));
                assert_eq!(data, fs::read(path).unwrap())
            }
            assert_eq!(data, fs::read(lib.game.join(name)).unwrap());
        }
        let mut other = lib.presets()[0].clone();
        other.bike = "different".into();
        assert_eq!(other.export(&lib.game), Err(NEED));
    }
    #[test]
    fn offline_create_edit_duplicate_import_delete_skip_broken_and_dont_reseed() {
        let (_t, mut lib) = fixture();
        lib.open();
        let original = lib.items[0].clone();
        lib.sources(None);
        let mut source = lib.items[0].clone();
        source.path = None;
        source.name = "Test".into();
        lib.begin(source, false);
        let d = lib.draft.as_mut().unwrap();
        d.save(&lib.dir).unwrap();
        d.step(6, true);
        d.save(&lib.dir).unwrap();
        assert_eq!(d.item.s[6], 86.);
        assert_eq!(d.item.s[9], 89.);
        let mut dupe = Draft::new(d.item.duplicate());
        dupe.save(&lib.dir).unwrap();
        assert_ne!(d.item.path, dupe.item.path);
        let mut import = Draft::new(Item::game(&lib.game.join("125")).unwrap());
        import.save(&lib.dir).unwrap();
        assert_eq!(lib.presets().len(), 6);
        lib.draft = Some(Draft::new(original.clone()));
        lib.remove().unwrap();
        fs::write(lib.dir.join("broken.mxp"), b"MXP1\nbad\n").unwrap();
        let reopened = Library::new(lib.root.clone(), lib.game.clone());
        assert_eq!(reopened.presets().len(), 5);
        assert!(!reopened.presets().contains(&original));
        assert_eq!(
            Item::load(dupe.item.path.clone().unwrap()).unwrap(),
            dupe.item
        )
    }
    #[test]
    fn pair_warning_blocks_save_until_fixed() {
        let (_t, lib) = fixture();
        let mut d = Draft::new(lib.presets()[0].duplicate());
        d.step(3, true);
        assert!(d.warning().is_none());
        d.step(3, true);
        d.step(3, true);
        assert!(d.warning().unwrap().contains("LSC"));
        assert!(d.save(&lib.dir).is_err());
        d.step(1, false); // 72 is Hybrid-only and cannot accompany the LSR edit.
        assert!(d.warning().is_some());
        d.step(1, false); // 70 pairs with 75.
        d.save(&lib.dir).unwrap();
    }
    #[test]
    fn builder_empty_history_edit_save_export_every_bike_and_guide() {
        let (_temp, mut lib) = fixture();
        assert!(rides(&lib.root).is_empty());
        for (_, b, _) in tune::STARTERS {
            for t in [Track::MX, Track::Hybrid, Track::SX] {
                lib.build_new();
                lib.builder.index = lib.builder.bikes.iter().position(|name| name == b).unwrap();
                lib.builder.t = t;
                lib.builder.rename(&lib.items);
                let name = lib.builder.name.clone();
                lib.generate(false);
                assert!(lib.page == Page::Built && !lib.builder.ridden);
                let d = lib.draft.as_mut().unwrap();
                assert_eq!(d.item.name, name);
                assert_eq!(d.item.bike, b);
                assert_eq!(
                    d.item.class,
                    if b == "fc450(2017)" {
                        Class::C450
                    } else {
                        Class::C250
                    }
                );
                let old = d.item.s[6];
                d.step(6, true);
                assert_ne!(d.item.s[6], old);
                d.save(&lib.dir).unwrap();
                let path = d.item.path.clone().unwrap();
                let saved = Item::load(path).unwrap();
                let cmd = saved.export(&lib.game).unwrap();
                let file = lib.game.join(cmd.strip_prefix("/readsetup ").unwrap());
                let game = Item::game(&file).unwrap();
                assert_eq!(game.s, saved.s);
                assert_eq!(game.bike, b);
                lib.build_new();
                lib.builder.index = lib.builder.bikes.iter().position(|x| x == b).unwrap();
                lib.builder.t = t;
                lib.builder.rename(&lib.items);
                assert_ne!(lib.builder.name, name);
                lib.generate(false);
                assert_eq!(lib.draft.as_ref().unwrap().item.s, saved.s);
            }
        }
    }
    #[test]
    fn qualified_same_bike_only_at_sixty_moving_seconds() {
        use mx_tuner::ride::Point;
        let (_t, mut lib) = fixture();
        let rides = lib.root.join("rides");
        fs::create_dir_all(&rides).unwrap();
        let baseline = crate::build_config::MX;
        let write = |id: usize, n: i32, name: &str| {
            let mut r = Ride {
                model: 3,
                track: 13,
                settings: Some(baseline),
                ..Default::default()
            };
            r.bike[..name.len()].copy_from_slice(name.as_bytes());
            r.points = (0..n)
                .map(|tick| Point {
                    tick,
                    speed: 40.,
                    raw: [0.4; 2],
                    ..Default::default()
                })
                .collect();
            r.save(&rides.join(format!("Ride-{id}.mxr"))).unwrap()
        };
        let load = |lib: &mut Library| {
            lib.build_new();
            lib.builder.index = lib.builder.bikes.iter().position(|b| b == "rm125").unwrap();
            lib.builder.t = Track::MX;
            lib.preview_numbers()
        };
        write(1, 7680, "250sxf(2018)");
        write(2, 7679, "rm125");
        assert_ne!(load(&mut lib).1, baseline);
        write(3, 7680, "rm125");
        assert_eq!(load(&mut lib), (baseline, baseline));
        lib.builder.conditions[0].v[1] = 4;
        let (_, rough) = lib.preview_numbers();
        assert_eq!(rough[0], 85.); // one softer HSC step from the rough-track value
        assert_eq!(rough[11], baseline[11]);
    }
    #[test]
    fn repeated_bike_build_survives_reopening_and_preserves_original() {
        for name in ["fc450(2017)", "250sxf(2018)", "rm125"] {
            let (_t, mut lib) = fixture();
            let original = lib
                .presets()
                .into_iter()
                .find(|p| p.bike == name)
                .unwrap()
                .path
                .unwrap();
            let bytes = fs::read(&original).unwrap();
            let configure = |lib: &mut Library| {
                lib.build_new();
                lib.builder.index = lib.builder.bikes.iter().position(|b| b == name).unwrap();
                lib.builder.t = Track::MX;
                lib.builder.conditions[0].v[1] = 4;
                lib.builder.conditions[0].v[6] = 4;
                lib.builder.rename(&lib.items);
            };
            configure(&mut lib);
            let (_, s) = lib.preview_numbers();
            lib.generate(false);
            let d = lib.draft.as_mut().unwrap();
            assert_eq!(d.item.s, s);
            d.save(&lib.dir).unwrap();
            let saved = Item::load(d.item.path.clone().unwrap()).unwrap();
            assert_eq!(saved.stamp.as_ref().unwrap().bike, name);
            let mut reopened = Library::new(lib.root.clone(), lib.game.clone());
            configure(&mut reopened);
            assert_eq!(reopened.preview_numbers(), (s, s));
            assert_eq!(fs::read(original).unwrap(), bytes);
        }
    }
    #[test]
    fn built_numbers_match_a_recorded_ride() {
        let (t, mut lib) = fixture();
        lib.build_new();
        lib.generate(false);
        let p = lib.draft.as_ref().unwrap().item.clone();
        let mut r = Ride {
            track: 13,
            model: 3,
            settings: Some(p.s),
            ..Default::default()
        };
        r.bike[..p.bike.len()].copy_from_slice(p.bike.as_bytes());
        r.points.push(Default::default());
        let dir = t.0.join("rides");
        fs::create_dir_all(&dir).unwrap();
        r.save(&dir.join("Ride-1788888.mxr")).unwrap();
        lib.build_new();
        lib.generate(false);
        assert!(lib.builder.ridden)
    }
    #[test]
    fn editor_survives_game_open_close_and_new_bike() {
        let (_t, mut lib) = fixture();
        let mut s = Session::new(lib.root.clone());
        lib.begin(lib.presets()[0].clone(), false);
        lib.page = Page::Edit;
        let d = lib.draft.as_mut().unwrap();
        d.step(6, true);
        d.item.name = "Edited".into();
        let snapshot = d.item.clone();
        let ctx = Context::default();
        for event in [
            Event::Sample(Default::default(), None),
            Event::Status("Game not running"),
            Event::Sample(
                mx_tuner::memory::Frame {
                    track: 19,
                    ..Default::default()
                },
                None,
            ),
        ] {
            s.event(event);
            let _ = ctx.run(Default::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    lib.show(ui, s.latest.as_ref().map(|f| Item::live(f, Class::C450)))
                });
            });
            assert!(lib.page == Page::Edit);
            assert_eq!(lib.draft.as_ref().unwrap().item, snapshot);
        }
    }
    #[test]
    fn newest_offline_ride_select_recalculate_save_and_preset() {
        let (t, lib) = fixture();
        let mut s = Session::new(t.0.clone());
        s.setups = lib.game.clone();
        s.action(Action::Last);
        assert_eq!(s.screen(), Screen::Problem("No rides yet"));
        s.action(Action::Reset);
        let Some(real) = std::env::var_os("MX_TEST_RIDE") else {
            return;
        };
        let dir = t.0.join("rides");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Ride-1798340681.mxr");
        fs::copy(real, &path).unwrap();
        fs::copy(&path, dir.join("Ride-1798300000.mxr")).unwrap();
        s.action(Action::Last);
        assert_eq!(s.finished.as_ref(), Some(&path));
        s.action(Action::Select(Track::Hybrid));
        s.action(Action::RidingStyle(Style::Charge));
        assert_eq!(s.choice, Choice(Track::Hybrid, Style::Charge));
        s.action(Action::RidingStyle(Style::Practice));
        let mut d = Draft::new(s.suggestion().unwrap());
        d.save(&lib.dir).unwrap();
        assert_eq!(d.item.s[11], 50.);
        s.action(Action::Save);
        assert!(matches!(s.screen(), Screen::Saved(_)));
    }
}

use mx_tuner::tune::conditions::{self, Conditions};
#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Closed,
    Rows,
    Info,
    List,
    Delete,
    Offer,
    Failed,
}
#[derive(Default)]
pub struct Profiles {
    sand: bool,
    mode: Mode,
    t: Track,
    track: i32,
    current: Conditions,
    draft: Conditions,
    list: Vec<Conditions>,
    links: Vec<Item>,
    offset: usize,
    offer: Option<Item>,
    initialized: bool,
}
impl Profiles {
    pub fn refresh(&mut self, lib: &Library, t: Track, track: i32) {
        if self.mode == Mode::Closed && (!self.initialized || self.track != track || self.t != t) {
            self.current = Conditions::selected(&lib.root, t, track);
            self.initialized = true;
            self.track = track;
            self.t = t;
        }
    }
    pub fn open(&mut self, lib: &Library) {
        self.sand = self.is_sand();
        self.draft = self.current.clone();
        self.links = lib.presets();
        self.mode = Mode::Rows;
    }
    fn apply(&mut self, lib: &Library, b: &str) {
        let path = Conditions::preference(&lib.root, self.t, self.track);
        if self.draft.save(&path).is_err() {
            self.mode = Mode::Failed;
            return;
        }
        self.current = self.draft.clone();
        self.mode = Mode::Closed;
        self.offer = self
            .links
            .iter()
            .find(|p| {
                p.bike == b
                    && p.path.as_ref().is_some_and(|x| {
                        x.file_name().unwrap_or_default().to_string_lossy() == self.current.link
                    })
            })
            .cloned();
        if self.offer.is_some() {
            self.mode = Mode::Offer
        }
    }
    fn list(&mut self, lib: &Library) {
        self.list = vec![Conditions::auto(self.t)];
        self.list.extend(
            tune::game_files(&lib.dir)
                .into_iter()
                .filter(|p| p.extension().is_some_and(|x| x == "profile"))
                .filter_map(|p| {
                    Conditions::load(&p, self.t)
                        .filter(|x| p == Conditions::file(&lib.root, self.t, x.id))
                }),
        );
        self.offset = 0;
        self.mode = Mode::List;
    }

    pub fn active(&self) -> bool {
        self.mode != Mode::Closed
    }
    pub fn summary(&self) -> String {
        self.current.summary(self.t)
    }
    pub fn surface(&mut self, lib: &Library) {
        let mut next = self.current.clone();
        next.v[0] = if self.is_sand() { 1 } else { 3 };
        next.id = 0;
        next.name = "Custom".into();
        if next
            .save(&Conditions::preference(&lib.root, self.t, self.track))
            .is_ok()
        {
            self.current = next
        } else {
            self.mode = Mode::Failed
        }
    }
    pub fn is_sand(&self) -> bool {
        self.t == Track::Sand || self.t == Track::SX && self.current.v[0] == 3
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        lib: &mut Library,
        b: &str,
        tx: &mpsc::Sender<Action>,
        guide: Track,
    ) {
        let t = self.t;
        if back(ui) {
            self.mode = match self.mode {
                Mode::List | Mode::Failed => Mode::Rows,
                Mode::Info => Mode::List,
                Mode::Delete => Mode::Info,
                _ => Mode::Closed,
            };
            return;
        }
        match self.mode {
            Mode::Rows => {
                title(ui, &format!("{} track details", conditions::family(t)));
                if link(ui, 73., "Profiles") {
                    self.list(lib);
                    return;
                }
                track_rows(ui, t, &mut self.draft, "profile-rows");
                match footer(ui, "Reset", "Done", true) {
                    -1 => {
                        self.draft = Conditions::auto(t);
                        if t == Track::SX && self.sand {
                            self.draft.v[0] = 3
                        }
                    }
                    1 => {
                        if self.draft.id == 0 && self.draft.v != [0; 18] {
                            self.draft.name = "Custom".into()
                        }
                        if self.draft.id == 0 && self.draft.name.is_empty() {
                            self.mode = Mode::Info;
                            return;
                        }
                        if self.draft.id != 0
                            && self
                                .draft
                                .save(&Conditions::file(&lib.root, t, self.draft.id))
                                .is_err()
                        {
                            self.mode = Mode::Failed
                        } else {
                            self.apply(lib, b);
                            self.commit_surface(tx, guide)
                        }
                    }
                    _ => {}
                }
            }
            Mode::Info => {
                title(ui, "Profile details");
                field(ui, 118., "Name", &mut self.draft.name);
                let mut opts = vec![(String::new(), "None".to_string())];
                for p in &self.links {
                    if (p.track == Track::SX) == (t == Track::SX) {
                        if let Some(file) = p.path.as_ref().and_then(|p| p.file_name()) {
                            opts.push((file.to_string_lossy().into_owned(), p.name.clone()))
                        }
                    }
                }
                let pos = opts
                    .iter()
                    .position(|x| x.0 == self.draft.link)
                    .unwrap_or(0);
                let delta = row(ui, 154., "Linked preset", &opts[pos].1, true);
                if delta != 0 {
                    self.draft.link = opts[cycle(pos, delta, opts.len())].0.clone()
                }
                if self.draft.id != 0 {
                    if row(ui, 190., "Duplicate", "", false) != 0 {
                        self.draft.name = format!("{} copy", self.draft.name);
                        self.draft.id = 0
                    }
                    if row(ui, 226., "Delete", "", false) != 0 {
                        self.mode = Mode::Delete
                    }
                }
                let valid =
                    clean(&self.draft.name) && !self.draft.name.trim().eq_ignore_ascii_case("auto");
                if !valid {
                    missing(
                        ui,
                        if clean(&self.draft.name) {
                            "Choose a name other than Auto"
                        } else {
                            "Type a name first"
                        },
                    )
                }
                if footer(ui, "", "Save profile", valid) > 0 {
                    if self.draft.id == 0 {
                        self.draft.id = stamp()
                    }
                    if self
                        .draft
                        .save(&Conditions::file(&lib.root, t, self.draft.id))
                        .is_err()
                    {
                        self.mode = Mode::Failed
                    } else {
                        self.apply(lib, b);
                        self.commit_surface(tx, guide)
                    }
                }
            }
            Mode::List => {
                title(ui, &format!("{} profiles", conditions::family(t)));
                let items = self
                    .list
                    .iter()
                    .map(|c| {
                        (
                            c.name.clone(),
                            if c.id == self.current.id && c.v == self.current.v {
                                "Current".into()
                            } else {
                                String::new()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                if let Some(i) = list(ui, "profiles", 100., &items) {
                    self.draft = self.list[i].clone();
                    if t == Track::SX {
                        self.sand = self.draft.v[0] == 3
                    }
                    self.mode = Mode::Rows;
                }
                match footer(
                    ui,
                    if self.draft.id == 0 {
                        "Save as"
                    } else {
                        "Edit profile"
                    },
                    "New",
                    true,
                ) {
                    -1 => {
                        if self.draft.id == 0 && self.draft.name == "Auto" {
                            self.draft.name =
                                format!("{} profile {}", conditions::family(t), self.list.len())
                        }
                        self.mode = Mode::Info
                    }
                    1 => {
                        self.draft = Conditions::auto(t);
                        self.draft.name =
                            format!("{} profile {}", conditions::family(t), self.list.len());
                        self.mode = Mode::Info
                    }
                    _ => {}
                }
            }
            Mode::Delete | Mode::Offer => {
                let del = self.mode == Mode::Delete;
                title(
                    ui,
                    if del {
                        "Delete profile"
                    } else {
                        "Linked preset"
                    },
                );
                center(
                    ui,
                    252.,
                    24.,
                    WHITE,
                    &if del {
                        format!("Delete {}?", self.draft.name)
                    } else {
                        format!("Load {} in game?", self.offer.as_ref().unwrap().name)
                    },
                );
                match footer(ui, "No", "Yes", true) {
                    -1 => self.mode = if del { Mode::Info } else { Mode::Closed },
                    1 => {
                        if del {
                            if fs::remove_file(Conditions::file(&lib.root, t, self.draft.id))
                                .is_ok()
                            {
                                self.initialized = false;
                                self.mode = Mode::Closed
                            } else {
                                self.mode = Mode::Failed
                            }
                        } else {
                            let p = self.offer.take().unwrap();
                            self.mode = Mode::Closed;
                            if b == p.bike {
                                lib.draft = Some(Draft::new(p.clone()));
                                match p.export(&lib.game) {
                                    Ok(cmd) => {
                                        lib.message = cmd;
                                        lib.page = Page::Command
                                    }
                                    Err(e) => lib.fail(e),
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Mode::Failed => {
                title(ui, "Profiles");
                center(ui, 254., 24., WHITE, "Could not save profile");
                if footer(ui, "", "Done", true) > 0 {
                    self.mode = Mode::Rows
                }
            }
            Mode::Closed => {}
        }
    }
    fn commit_surface(&mut self, tx: &mpsc::Sender<Action>, guide: Track) {
        if self.t != Track::SX && self.mode != Mode::Failed {
            let next = if self.sand { Track::Sand } else { guide };
            if next != self.t {
                let _ = tx.send(Action::Select(next));
                self.t = next;
            }
        }
    }
}
pub fn last_bike(root: &Path) -> (i32, String) {
    rides(root)
        .into_iter()
        .find(|(_, r)| r.settings.is_some())
        .map(|(_, r)| (r.track, bike(&r.bike)))
        .unwrap_or((-1, String::new()))
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn restart_track_switch_link_and_snapshot() {
        let dir = std::env::temp_dir().join(format!("mx-profile-{}", stamp()));
        let mut lib = Library::new(dir.clone(), dir.join("game"));
        let mut draft = Draft::new(Item::new(
            "Bike preset",
            "rm125".into(),
            Class::C250,
            Track::Hybrid,
            [50.; 13],
        ));
        draft.save(&lib.dir).unwrap();
        let mut u = Profiles::default();
        u.refresh(&lib, Track::MX, 13);
        u.open(&lib);
        u.draft.v[0] = 2;
        u.draft.id = 33;
        u.draft.name = "Loam".into();
        u.draft.link = draft
            .item
            .path
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let path = Conditions::file(&dir, Track::MX, 33);
        u.draft.save(&path).unwrap();
        u.apply(&lib, "fc450(2017)");
        assert!(u.offer.is_none());
        u.apply(&lib, "rm125");
        assert!(u.mode == Mode::Offer);
        let mut v = Profiles::default();
        v.refresh(&lib, Track::SX, 13);
        assert_eq!(v.current.v, [0; 18]);
        v.open(&lib);
        v.draft.v[0] = 1;
        v.apply(&lib, "rm125");
        v.refresh(&lib, Track::Hybrid, 13);
        assert_eq!(v.current.name, "Loam");
        v.refresh(&lib, Track::Sand, 13);
        assert_eq!(v.current.name, "Loam");
        v.refresh(&lib, Track::SX, 13);
        assert_eq!(v.current.v[0], 1);
        let ride = dir.join("ride.mxr");
        u.current.record(&ride, Track::MX).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(Conditions::selected(&dir, Track::MX, 13).id, 0);
        assert_eq!(Conditions::recorded(&ride, Track::Hybrid).name, "Loam");
        assert_eq!(Conditions::recorded(&ride, Track::SX).name, "Auto");
        lib.open();
        assert_eq!(lib.items.len(), 1);
        fs::remove_dir_all(dir).unwrap()
    }
}

impl Library {
    pub fn preview(&mut self, editor: bool) {
        self.open();
        if editor {
            if let Some(p) = self.items.iter().find(|p| p.bike == "fc450(2017)") {
                self.draft = Some(Draft::new(p.clone()));
                self.page = Page::Edit
            }
        }
    }
}

impl Profiles {
    pub fn scene(&mut self, lib: &mut Library, t: Track, id: &str) {
        self.refresh(lib, t, 13);
        self.open(lib);
        let Some(p) = lib.presets().into_iter().find(|p| p.bike == "fc450(2017)") else {
            return;
        };
        self.draft.name = "Race day".into();
        self.draft.id = 1;
        self.draft.link = "starter-450.mxp".into();
        match id {
            "MX-feel" | "MX-jumps" | "MX-track" | "Sand" => {
                self.draft.v[1] = 3;
                self.draft.v[3] = 3;
                self.draft.v[5] = 3;
                self.draft.v[6] = 4;
                self.draft.v[12] = 3;
                self.draft.v[16] = 2;
                self.draft.v[17] = 4;
            }
            "SX-feel" | "SX-track" | "SX-no-whoops" => {
                self.draft.v[3] = if id != "SX-no-whoops" { 4 } else { 1 };
                self.draft.v[4] = 2;
                self.draft.v[5] = 1;
                self.draft.v[13] = 4;
                self.draft.v[14] = 2;
            }
            "Profiles" | "SX-profiles" => {
                self.list(lib);
                self.list.push(self.draft.clone())
            }
            "Profile-details" => self.mode = Mode::Info,
            "New-profile" => {
                self.draft = Conditions::auto(t);
                self.draft.name = "MX profile 2".into();
                self.mode = Mode::Info
            }
            "Delete-profile" => self.mode = Mode::Delete,
            "Linked-preset" => {
                self.mode = Mode::Offer;
                self.offer = Some(p)
            }
            "Profile-error" => self.mode = Mode::Failed,
            _ => {
                self.mode = Mode::Closed;
                lib.preview(false);
                lib.draft = Some(Draft::new(p.clone()));
                match id {
                    "Setup" => lib.page = Page::View,
                    "Editor" => lib.page = Page::Edit,
                    "Pair-warning" => {
                        let d = lib.draft.as_mut().unwrap();
                        for _ in 0..3 {
                            d.step(3, true)
                        }
                        lib.page = Page::Edit
                    }
                    "Start-from" => {
                        lib.sources(None);
                        let mut r = p.clone();
                        r.name = "Last ride".into();
                        lib.items.insert(0, r);
                    }
                    "Import" => {
                        lib.items = lib.games();
                        lib.page = Page::Import;
                    }
                    "Edit-details" => lib.begin(p, false),
                    "New-setup" => {
                        let mut new = p.duplicate();
                        new.name.clear();
                        lib.begin(new, false)
                    }
                    "Duplicate" => lib.begin(p.duplicate(), false),
                    "Delete-setup" => lib.page = Page::Delete,
                    "Use" => {
                        lib.message = "/readsetup fc450_01".into();
                        lib.page = Page::Command
                    }
                    "Missing-setup" => lib.fail(NEED),
                    "Long-list" => {
                        for _ in 0..4 {
                            lib.items.extend(lib.presets())
                        }
                    }
                    "Empty-list" => lib.items.clear(),
                    _ => {}
                }
            }
        }
    }
}
