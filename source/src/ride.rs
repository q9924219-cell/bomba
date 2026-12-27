use crate::{math::dot, memory::Frame};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};
pub const HZ: f64 = 128.;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub tick: i32,
    pub raw: [f64; 2],
    pub speed: f64,
    pub vy: f64,
    pub throttle: f64,
    pub rpm: f64,
    pub gear: i32,
    pub epoch: u32,
    pub lean: Option<f64>,
}
impl Point {
    pub(crate) fn air(&self) -> bool {
        self.raw[0] < 0.045 && self.raw[1] < 0.045
    }
    pub fn display(&self) -> [f64; 2] {
        self.raw.map(|x| x.clamp(0., 1.))
    }
    pub fn from_frame(f: &Frame) -> Self {
        Self {
            tick: f.tick,
            lean: Some(f.lean),
            raw: [f.travel[0], f.rear_raw],
            speed: dot(f.vel, f.vel).sqrt(),
            vy: f.vel[1],
            throttle: f.throttle,
            rpm: f.rpm,
            gear: f.gear,
            epoch: 0,
        }
    }
}
#[derive(Debug, Default, Clone)]
pub struct Ride {
    pub track: i32,
    pub bike: [u8; 32],
    pub model: i32,
    pub settings: Option<[f64; 13]>,
    pub capped: bool,
    pub falls: u32,
    pub points: Vec<Point>,
}
impl Ride {
    pub fn compatible(&self, other: &Self) -> bool {
        self.track >= 0
            && self.model >= 0
            && self.track == other.track
            && self.model == other.model
            && self.bike == other.bike
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut w = io::BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
        w.write_all(b"MXR3")?;
        w.write_all(&self.falls.to_le_bytes())?;
        for x in [
            self.track,
            self.model,
            self.points.len() as i32,
            self.capped as i32,
            self.settings.is_some() as i32,
        ] {
            w.write_all(&x.to_le_bytes())?
        }
        w.write_all(&self.bike)?;
        if let Some(s) = self.settings {
            for x in s {
                w.write_all(&x.to_le_bytes())?
            }
        }
        for p in &self.points {
            w.write_all(&p.tick.to_le_bytes())?;
            w.write_all(&p.epoch.to_le_bytes())?;
            for x in [p.raw[0], p.raw[1], p.speed, p.vy, p.throttle, p.rpm] {
                w.write_all(&(x as f32).to_le_bytes())?
            }
            w.write_all(&p.gear.to_le_bytes())?;
            w.write_all(&(p.lean.unwrap_or(360.) as f32).to_le_bytes())?
        }
        w.flush()
    }
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut r = io::BufReader::new(File::open(path)?);
        let mut b = [0; 4];
        r.read_exact(&mut b)?;
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid ride");
        let v3 = &b == b"MXR3";
        if !v3 && &b != b"MXR2" {
            return Err(invalid());
        }
        let mut word = || {
            let mut b = [0; 4];
            r.read_exact(&mut b).map(|_| i32::from_le_bytes(b))
        };
        let falls = if v3 {
            u32::try_from(word()?).map_err(|_| invalid())?
        } else {
            0
        };
        let (track, model, n, capped, has) = (word()?, word()?, word()?, word()?, word()?);
        if !(0..=3_000_000).contains(&n) || !(0..=1).contains(&has) || !(0..=1).contains(&capped) {
            return Err(invalid());
        }
        let mut bike = [0; 32];
        r.read_exact(&mut bike)?;
        let settings = if has != 0 {
            let mut s = [0.; 13];
            for x in &mut s {
                let mut b = [0; 8];
                r.read_exact(&mut b)?;
                *x = f64::from_le_bytes(b);
                if !x.is_finite() {
                    return Err(invalid());
                }
            }
            Some(s)
        } else {
            None
        };
        let mut points = Vec::new();
        for _ in 0..n {
            let mut b = [0; 36];
            r.read_exact(&mut b)?;
            let i = |k: usize| i32::from_le_bytes(b[k * 4..k * 4 + 4].try_into().unwrap());
            let v: [f64; 6] = std::array::from_fn(|j| f32::from_bits(i(j + 2) as u32) as f64);
            if !v.iter().all(|x| x.is_finite()) {
                return Err(invalid());
            }
            let mut lean = None;
            if v3 {
                let mut bytes = [0; 4];
                r.read_exact(&mut bytes)?;
                let x = f32::from_le_bytes(bytes) as f64;
                if x != 360. {
                    if !(-180. ..=180.).contains(&x) {
                        return Err(invalid());
                    }
                    lean = Some(x)
                }
            }
            points.push(Point {
                lean,
                tick: i(0),
                epoch: i(1) as u32,
                raw: [v[0], v[1]],
                speed: v[2],
                vy: v[3],
                throttle: v[4],
                rpm: v[5],
                gear: i(8),
            });
        }
        Ok(Self {
            track,
            model,
            bike,
            settings,
            capped: capped != 0,
            falls,
            points,
        })
    }
    pub fn csv(path: &Path) -> io::Result<Self> {
        let s = std::fs::read_to_string(path)?;
        let mut lines = s.lines();
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid or mixed ride CSV");
        let head = lines.next().ok_or_else(invalid)?;
        let raw = head.split(',').position(|x| x == "rear_raw");
        let mut ride = Ride {
            capped: raw.is_none(),
            ..Ride::default()
        };
        let mut recorder = Recorder::default();
        for line in lines {
            let row: Vec<_> = line.split(',').collect();
            let num = |i: usize| {
                row.get(i)
                    .and_then(|x| x.parse::<f64>().ok())
                    .filter(|x| x.is_finite())
                    .ok_or_else(invalid)
            };
            let (track, model) = (num(16)? as i32, num(15)? as i32);
            if !ride.points.is_empty() && (ride.track != track || ride.model != model) {
                return Err(invalid());
            }
            ride.track = track;
            ride.model = model;
            let vel = [num(9)?, num(10)?, num(11)?];
            let p = Point {
                tick: num(0)? as i32,
                lean: None,
                raw: [num(2)?, num(raw.unwrap_or(3))?],
                speed: dot(vel, vel).sqrt(),
                vy: vel[1],
                rpm: num(12)?,
                gear: num(13)? as i32,
                throttle: num(14)?,
                epoch: 0,
            };
            recorder.add(&mut ride, p, num(1)? as usize);
        }
        Ok(ride)
    }
}
#[derive(Default)]
pub struct Recorder {
    prev: Option<(i32, usize)>,
    epoch: u32,
    tipping: Option<(i32, i32, usize)>,
    down: bool,
}
impl Recorder {
    pub fn push(&mut self, ride: &mut Ride, f: &Frame) -> bool {
        if ride.settings.is_none() {
            ride.track = f.track;
            ride.model = f.model;
            ride.bike = f.bike;
            ride.settings = Some(f.settings)
        }
        if ride.track != f.track || ride.model != f.model || ride.settings != Some(f.settings) {
            return false;
        }
        let p = Point::from_frame(f);
        let id = f.identity ^ f.slot;
        if self.down {
            if f.lean.abs() >= 30. || p.speed <= 3. || p.air() {
                return true;
            }
            self.down = false;
            self.split();
        }
        // Keep stationary frames as evidence, but never add them to moving time.
        if f.lean.abs() > 70. && !p.air() {
            let first = self
                .tipping
                .filter(|&(_, last, body)| {
                    body == id && matches!(p.tick.checked_sub(last), Some(0..=2))
                })
                .map_or(p.tick, |x| x.0);
            self.tipping = Some((first, p.tick, id));
            if p.tick.saturating_sub(first) >= (0.2 * HZ).ceil() as i32 {
                let cutoff = first.saturating_sub((0.5 * HZ) as i32);
                while ride.points.last().is_some_and(|x| x.tick >= cutoff) {
                    ride.points.pop();
                }
                ride.falls += 1;
                self.down = true;
                self.split();
                return true;
            }
        } else {
            self.tipping = None;
        }
        self.add(ride, p, id);
        true
    }
    pub fn split(&mut self) {
        self.tipping = None;
        self.prev = None
    }
    fn add(&mut self, r: &mut Ride, mut p: Point, id: usize) {
        if p.speed <= 3. {
            self.prev = None;
            return;
        }
        if self.prev == Some((p.tick, id)) {
            return;
        }
        if !self
            .prev
            .is_some_and(|(t, k)| k == id && matches!(p.tick.checked_sub(t), Some(1 | 2)))
        {
            self.epoch += 1
        }
        self.prev = Some((p.tick, id));
        p.epoch = self.epoch;
        r.points.push(p)
    }
}
