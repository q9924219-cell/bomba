use crate::math::*;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::{Debug::ReadProcessMemory, ToolHelp::*},
        Threading::{OpenProcess, PROCESS_VM_READ},
    },
};
pub type Res<T> = Result<T, &'static str>;
const SHA: &str = "b1cc5dc3905bf2e319e919fd7359652bab8e8b4e2069bbece2c24241d710f6cf";
const NO: &str = "No bike loaded";

pub(crate) const G: usize = 0x1ea21c0;
const CLOCK: usize = G + 0xb220;
pub(crate) struct Handle(pub(crate) HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn wide(w: &[u16]) -> OsString {
    OsString::from_wide(w.split(|&x| x == 0).next().unwrap_or_default())
}
fn known(bytes: &[u8]) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == SHA
}
pub struct Game {
    pub(crate) h: Handle,
    pub base: usize,
    pub pid: u32,
}
// Legacy helper names, including the original offline test archive.
pub fn assist_running() -> bool {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return true;
        }
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as _;
        if Process32FirstW(snap.0, &mut pe) == 0 {
            return true;
        }
        loop {
            let name = wide(&pe.szExeFile).to_string_lossy().to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "mx practice.exe"
                    | "practice-control.exe"
                    | "rolltest.exe"
                    | "leanassist.exe"
                    | "lean assist.exe"
                    | "lean-assist.exe"
                    | "assist.exe"
            ) {
                return true;
            }
            if Process32NextW(snap.0, &mut pe) == 0 {
                break;
            }
        }
        false
    }
}
pub fn find() -> Res<u32> {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return Err("Cannot list processes");
        }
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut ok = Process32FirstW(snap.0, &mut pe);
        let mut pid = None;
        while ok != 0 {
            let name = wide(&pe.szExeFile).to_string_lossy().to_lowercase();
            if name == "mx.exe"
                || name == "mxsimulator.exe"
                || (name.starts_with("mx-")
                    && name.as_bytes().get(3).is_some_and(u8::is_ascii_digit)
                    && name.ends_with(".exe"))
            {
                if pid.is_some() {
                    return Err("Multiple game instances");
                }
                pid = Some(pe.th32ProcessID)
            }
            ok = Process32NextW(snap.0, &mut pe)
        }
        pid.ok_or("Game not running")
    }
}
fn own(mode: i32, guard: i32, slot: i32, view: i32, flags: &[u8]) -> Res<usize> {
    if !(0..160).contains(&view) {
        return Err("Viewed slot out of range");
    }
    let control = |i: usize| i32::from_le_bytes(flags[i * 4..i * 4 + 4].try_into().unwrap());
    let s = if mode == -1 {
        (0..160)
            .find(|&i| control(i) == 0)
            .ok_or("No offline slot under local control")?
    } else {
        if !(0..160).contains(&guard) {
            return Err("Network guard indicates no active player");
        }
        if !(0..160).contains(&slot) {
            return Err("Network player slot out of range");
        }
        slot as usize
    };
    if view as usize != s {
        return Err("Viewed slot differs from local slot");
    }
    if control(s) != 0 {
        return Err("Local control flag is nonzero");
    }
    Ok(s)
}
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    pub tick: i32,
    pub slot: usize,
    pub model: i32,
    pub track: i32,
    pub gear: i32,
    pub throttle: f64,
    pub rpm: f64,
    pub pos: V,
    pub vel: V,
    pub rider: V,
    pub lean: f64,
    pub rear_raw: f64,
    pub travel: [f64; 2],
    pub settings: [f64; 13],
    pub identity: usize,
    pub bike: [u8; 32],
}
pub(crate) struct Block<const N: usize>(pub(crate) [u8; N]);
impl<const N: usize> Block<N> {
    fn get<const K: usize>(&self, i: usize) -> [u8; K] {
        self.0[i..i + K].try_into().unwrap()
    }
    pub(crate) fn int(&self, i: usize) -> i32 {
        i32::from_le_bytes(self.get(i))
    }
    pub(crate) fn f(&self, i: usize) -> f64 {
        f32::from_le_bytes(self.get(i)) as f64
    }
    pub(crate) fn vec<const K: usize>(&self, i: usize) -> [f64; K] {
        std::array::from_fn(|j| f64::from_le_bytes(self.get(i + 8 * j)))
    }
    pub(crate) fn ptr(&self, i: usize) -> Res<usize> {
        let a = usize::from_le_bytes(self.get(i));
        if (65536..0x800000000000).contains(&a) {
            Ok(a)
        } else {
            Err(NO)
        }
    }
}
impl Game {
    pub fn attach(pid: u32) -> Res<Self> {
        unsafe {
            let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid));
            let mut m: MODULEENTRY32W = zeroed();
            m.dwSize = size_of::<MODULEENTRY32W>() as _;
            if Module32FirstW(snap.0, &mut m) == 0 {
                return Err("Cannot resolve game module");
            }
            let path = wide(&m.szExePath);
            let file = std::fs::read(path).map_err(|_| "Cannot check game build")?;
            if !known(&file) {
                return Err("Unsupported game build");
            }
            let h = Handle(OpenProcess(PROCESS_VM_READ, 0, pid));
            if h.0.is_null() {
                return Err("Read access denied");
            }
            Ok(Self {
                h,
                base: m.modBaseAddr as usize,
                pid,
            })
        }
    }
    pub(crate) fn read<const N: usize>(&self, a: usize) -> Res<Block<N>> {
        let mut b = Block([0; N]);
        let mut n = 0;
        if unsafe { ReadProcessMemory(self.h.0, a as _, b.0.as_mut_ptr().cast(), N, &mut n) } == 0
            || n != N
        {
            Err(NO)
        } else {
            Ok(b)
        }
    }
    pub fn int(&self, rva: usize) -> Res<i32> {
        Ok(self.read::<4>(self.base + rva)?.int(0))
    }
    pub fn tick(&self) -> Res<i32> {
        self.int(CLOCK)
    }
    pub fn identity(&self) -> Res<(usize, usize)> {
        let b = self.read::<28>(self.base + 0x21b3ac)?;
        let (state, mode, guard, slot) = (b.int(24), b.int(12), b.int(0), b.int(4));
        let view = self.int(0x34cf884)?;
        let flags = self.read::<640>(self.base + G + 0xb740)?;
        let result = if !matches!(state, 0 | 2 | 3) {
            Err("State does not permit local control")
        } else {
            own(mode, guard, slot, view, &flags.0)
        };
        #[cfg(debug_assertions)]
        {
            thread_local! {static LAST:std::cell::Cell<Option<[i32;8]>>=const{std::cell::Cell::new(None)};}
            let flag = |i: i32| {
                if (0..160).contains(&i) {
                    flags.int(i as usize * 4)
                } else {
                    i32::MIN
                }
            };
            let first = (0..160).find(|&i| flag(i) == 0).unwrap_or(-1);
            let raw = [
                state,
                mode,
                guard,
                slot,
                view,
                flag(view),
                flag(slot),
                first,
            ];
            if LAST.with(|last| last.replace(Some(raw))) != Some(raw) {
                let fmt = |i| {
                    if i == i32::MIN {
                        "N/A".to_string()
                    } else {
                        format!("{i}")
                    }
                };
                eprintln!("identity {result:?} state={state} mode={mode} guard={guard} slot={slot} viewed={view} viewed_flag={} slot_flag={} first_local={first}",fmt(flag(view)),fmt(flag(slot)));
            }
        }
        let s = result?;
        let p = self.read::<8>(self.base + G + 0xb240 + 8 * s)?.ptr(0)?;
        Ok((s, p))
    } // Developer-only cross-check. Never used for travel calculations.
    pub fn reference(&self, f: &Frame, committed_next: i32) -> Res<[f64; 2]> {
        let i = self.int(0x218268)?;
        if self.int(0x20304e0)? == 0
            || !(0..1024).contains(&i)
            || self.int(0x34cf884)? != f.slot as i32
        {
            return Err("Graph unavailable");
        }
        let now = self.tick()?;
        let age = now - f.tick;
        if !(0..1024).contains(&age) {
            return Err("Expired reference");
        }
        // The later cursor can lag the later physics tick. Use the index
        // validated at capture, never infer it from the current tick.
        if !(0..1024).contains(&committed_next) {
            return Err("No capture index");
        }
        let off = self.base + 4 * ((committed_next + 1023) % 1024) as usize;
        let result = [
            self.read::<4>(off + 0x202f4e0)?.f(0),
            self.read::<4>(off + 0x202c4e0)?.f(0),
        ];
        if self.tick()? != now || self.int(0x218268)? != i {
            return Err("Tick changed");
        }
        Ok(result)
    }
    pub(crate) fn bike_name(&self) -> Res<[u8; 32]> {
        let list = self.read::<16>(self.base + 0x21a2e8)?;
        let i = list.int(12);
        if !(0..4096).contains(&i) {
            return Err(NO);
        }
        let p = self.read::<8>(list.ptr(0)? + i as usize * 8)?.ptr(0)?;
        let mut name = self.read::<32>(p)?.0;
        let n = name.iter().position(|&c| c == 0).ok_or(NO)?;
        name[n..].fill(0);
        Ok(name)
    }
    pub fn sample(&self, tick: i32) -> Res<Frame> {
        let (slot, p) = self.identity()?;
        let links = self.read::<104>(p + 0x11c)?;
        let model = links.int(0);
        if !(0..512).contains(&model) {
            return Err(NO);
        }
        let ranges = self.read::<52>(self.base + 0x1e67e0 + 0x9bc * model as usize + 0xe0)?;
        let chassis = links.ptr(4)?;
        let c = self.read::<184>(chassis + 0x130)?;
        let rider_pos = self.read::<24>(links.ptr(0x34)? + 0x130)?.vec(0);
        let pos = c.vec(0);
        let vel = c.vec(0xa0);
        let matrix: R = c.vec(0x40);
        let rider = local(rider_pos, pos, matrix);
        // c begins at chassis + 0x130, matrix row Y at +0x190.
        let lean = matrix[4].atan2(matrix[5]).to_degrees();
        let j = self.read::<248>(links.ptr(0x54)?)?;
        let a = self.read::<160>(j.ptr(0x40)? + 0x130)?;
        let b = self.read::<160>(j.ptr(0x58)? + 0x130)?;
        let front = fork(
            a.vec(0),
            a.vec(64),
            b.vec(0),
            b.vec(64),
            j.vec(0xa0),
            j.vec(0xe0),
            ranges.f(0),
        );
        let k = self.read::<320>(links.ptr(0x5c)?)?;
        let back = rear_raw(
            self.read::<32>(k.ptr(64)? + 0x150)?.vec(0),
            self.read::<32>(k.ptr(88)? + 0x150)?.vec(0),
            k.vec(0x120),
            k.vec(0xe0),
            k.int(48) & 2 != 0,
            ranges.f(48),
        );
        let values = self.read::<52>(p + 0x618)?;
        let setup = self.read::<776>(self.base + 0x2195a8)?;
        let settings = std::array::from_fn(|i| setup.vec::<1>((12 - i) * 64)[0]);
        let track = self.int(0x21aa74)?;
        let bike = self.bike_name().unwrap_or_default();
        let throttle = values.f(0);
        let rpm = values.f(48) * 30. / std::f64::consts::PI;
        if ![front, back, rpm, throttle, lean]
            .iter()
            .chain(&pos)
            .chain(&vel)
            .chain(&rider)
            .chain(&settings)
            .all(|x| x.is_finite())
            || ranges.f(0) <= 0.
            || ranges.f(48) <= 0.
        {
            return Err(NO);
        }
        if self.identity()? != (slot, p)
            || self.read::<104>(p + 0x11c)?.0 != links.0
            || self.tick()? != tick
        {
            return Err("Tick changed");
        }
        Ok(Frame {
            tick,
            slot,
            model,
            track,
            gear: values.int(36) + 1,
            rpm,
            throttle,
            pos,
            vel,
            rider,
            lean,
            travel: [front, rear_display(back)],
            rear_raw: back,
            settings,
            identity: chassis,
            bike,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unknown() {
        assert!(!known(b"mx-2026-05-14-1684.exe"))
    }
    #[test]
    fn local_only() {
        let mut flags = [1; 640];
        flags[8..12].fill(0);
        assert_eq!(own(-1, 160, 160, 2, &flags), Ok(2));
        assert!(own(-1, 160, 160, 1, &flags).is_err());
        assert!(own(42, 160, 2, 2, &flags).is_err());
        assert_eq!(own(42, 1, 2, 2, &flags), Ok(2));
        flags[8] = 1;
        assert!(own(42, 1, 2, 2, &flags).is_err());
        assert!(own(-1, 0, 0, 2, &flags).is_err())
    }
}

#[cfg(test)]
mod fixture {
    use super::*;
    fn put<const N: usize>(v: &mut [u8], a: usize, b: [u8; N]) {
        v[a..a + N].copy_from_slice(&b)
    }
    #[test]
    fn process_read_round_trip() {
        // Independent local byte array. No game is launched or altered by this test.
        let mut mem = vec![0u8; 0x34d0000];
        let base = mem.as_ptr() as usize;
        let pid = std::process::id();
        let g = Game {
            base,
            pid,
            h: Handle(unsafe { OpenProcess(PROCESS_VM_READ, 0, pid) }),
        };
        let p = 0x1000usize;
        let c = 0x2000usize;
        let r = 0x3000usize;
        let j = 0x4000usize;
        let k = 0x5000usize;
        let a = 0x6000usize;
        let b = 0x7000usize;
        let entry = G + 0xb240;
        put(&mut mem, 0x21b3b8, (-1i32).to_le_bytes());
        put(&mut mem, CLOCK, 123i32.to_le_bytes());
        assert!(g.sample(123).is_err());
        for (addr, target) in [
            (entry, p),
            (p + 0x120, c),
            (p + 0x150, r),
            (p + 0x170, j),
            (p + 0x178, k),
            (j + 64, a),
            (j + 88, b),
            (k + 64, a),
            (k + 88, c),
        ] {
            put(&mut mem, addr, (base + target).to_le_bytes())
        }
        for body in [c, a, b] {
            for i in [0, 5, 10] {
                put(&mut mem, body + 0x170 + i * 8, 1f64.to_le_bytes())
            }
            put(&mut mem, body + 0x150, 1f64.to_le_bytes())
        }
        for (addr, value) in [
            (c + 0x130, 10f64),
            (c + 0x1d8, 20.),
            (r + 0x130, 11.),
            (a + 0x130, -0.4),
            (j + 0xa0, 1.),
            (k + 0xe0, 1.),
            (k + 0x120, 1.),
            (c + 0x150, 0.1f64.cos()),
            (c + 0x158, 0.1f64.sin()),
        ] {
            put(&mut mem, addr, value.to_le_bytes())
        }
        for (addr, value) in [
            (0x1e67e0 + 0xe0, 1f32),
            (0x1e67e0 + 0x110, 0.5),
            (p + 0x618, 0.75),
            (p + 0x648, 300.),
        ] {
            put(&mut mem, addr, value.to_le_bytes())
        }
        for i in 0..13 {
            put(&mut mem, 0x2198a8 - i * 64, (i as f64 + 1.).to_le_bytes())
        }
        let f = g.sample(123).unwrap();
        assert_eq!(f.pos, [10., 0., 0.]);
        assert_eq!(f.vel, [0., 20., 0.]);
        assert_eq!(f.rider, [1., 0., 0.]);
        assert_eq!(f.throttle, 0.75);
        assert_eq!(f.gear, 1);
        assert!((f.rpm - 2864.789).abs() < 0.001);
        for x in f.travel {
            assert!((x - 0.4).abs() < 1e-8)
        }
        assert_eq!(f.settings, std::array::from_fn(|i| i as f64 + 1.));
        assert!(g.sample(122).is_err());
        assert!(g.reference(&f, 0).is_err());
        put(&mut mem, 0x20304e0, 1i32.to_le_bytes());
        for start in [0x202f4e0, 0x202c4e0] {
            put(&mut mem, start + 4092, 0.4f32.to_le_bytes())
        }
        assert_eq!(g.reference(&f, 0).unwrap(), [0.4f32 as f64; 2]);
        put(&mut mem, CLOCK, 131i32.to_le_bytes());
        put(&mut mem, 0x218268, 8i32.to_le_bytes());
        assert_eq!(g.reference(&f, 0).unwrap(), [0.4f32 as f64; 2]);
        // Simulate a later tick with the write pointer still one sample behind.
        put(&mut mem, 0x218268, 7i32.to_le_bytes());
        assert_eq!(g.reference(&f, 0).unwrap(), [0.4f32 as f64; 2]);
        put(&mut mem, CLOCK, 123i32.to_le_bytes());
        put(&mut mem, c + 0x190, (-0.5_f64).to_le_bytes());
        put(&mut mem, c + 0x198, 0.5_f64.to_le_bytes());
        assert_eq!(g.sample(123).unwrap().lean, -45.);
        for mode in [4i32, 5] {
            put(&mut mem, 0x21b3c4, mode.to_le_bytes());
            assert!(g.sample(123).is_err())
        }
        put(&mut mem, 0x21b3c4, 3i32.to_le_bytes());
        put(&mut mem, 0x34cf884, 1i32.to_le_bytes());
        assert!(g.sample(123).is_err());
    }
}
