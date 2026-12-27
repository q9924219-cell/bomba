#[derive(Default, Clone, Copy)]
struct Stats {
    n: usize,
    total: f64,
    max: f64,
}
impl Stats {
    fn add(&mut self, x: f64) {
        self.n += 1;
        self.total += x;
        self.max = self.max.max(x)
    }
    fn report(self) -> String {
        if self.n == 0 {
            "no samples".into()
        } else {
            format!(
                "n={} mean={:.7} max={:.7} pp {}",
                self.n,
                self.total / self.n as f64,
                self.max,
                if self.n < 30 { "SPARSE" } else { "" }
            )
        }
    }
}
fn band(x: f64) -> usize {
    if x < 0. || x > 1. {
        4
    } else {
        ((x * 4.) as usize).min(3)
    }
}
#[test]
fn boundaries() {
    assert_eq!(
        [0., 0.25, 0.5, 0.75, 1., 1.01, -0.1].map(band),
        [0, 1, 2, 3, 3, 4, 4]
    );
    let mut a = Stats::default();
    a.add(0.1);
    a.add(0.3);
    assert_eq!(a.max, 0.3);
    assert_eq!(a.total / 2., 0.2)
}
use mx_tuner::{
    math::dot,
    reader::{start, Event},
};
use std::{
    io::Write,
    time::{Duration, Instant},
};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let seconds = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(8);
    let check = args.iter().any(|s| s == "--compare");
    let mut out = std::io::BufWriter::new(
        std::fs::File::create(if check { "comparison.csv" } else { "probe.csv" }).unwrap(),
    );
    writeln!(
        out,
        "tick,slot,fork,rear,ref_fork,ref_rear,x,y,z,vx,vy,vz,rpm,gear,throttle,model,track,rear_raw,elapsed_s"
    )
    .unwrap();
    let rx = start(check);
    let mut begin = Instant::now();
    let mut waiting = args.iter().any(|s| s == "--wait");
    if waiting {
        println!("Armed. Waiting for local motion with graph enabled.");
    }
    let mut last = None;
    let mut stats = [[Stats::default(); 5]; 2];
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut rlo = lo;
    let mut rhi = hi;
    let mut gaps = 0;
    let mut n = 0;
    let mut matched = 0;
    let mut high = Stats::default();
    let mut bins = vec![0usize; seconds as usize];
    let mut moving = 0;
    let mut sum = [0.; 2];
    let mut peak = [0.0f64; 2];
    while begin.elapsed() < Duration::from_secs(if waiting { 180 } else { seconds }) {
        let Ok(event) = rx.recv_timeout(Duration::from_secs(2)) else {
            continue;
        };
        match event {
            Event::Status(s) => println!("{s}"),
            Event::Rate(r) => {
                if waiting {
                    continue;
                }
                println!("{r} samples/s, {gaps} missed, {moving} moving, {matched} matched");
                out.flush().unwrap()
            }
            Event::Sample(f, reference) => {
                if waiting {
                    if dot(f.vel, f.vel) <= 9. || (check && reference.is_none()) {
                        continue;
                    }
                    waiting = false;
                    begin = Instant::now();
                    println!("Start of ride");
                }
                if n == 0 {
                    println!("{f:?}")
                }
                if let Some(prev) = last {
                    if f.tick > prev {
                        gaps += f.tick - prev - 1
                    }
                }
                last = Some(f.tick);
                n += 1;
                if let Some(count) = bins.get_mut(begin.elapsed().as_secs() as usize) {
                    *count += 1;
                }
                for i in 0..2 {
                    lo[i] = lo[i].min(f.travel[i]);
                    hi[i] = hi[i].max(f.travel[i]);
                }
                let speed = dot(f.vel, f.vel).sqrt();
                if speed > 3. {
                    moving += 1;
                }
                if let Some(r) = reference {
                    if speed > 3. {
                        matched += 1;
                        for i in 0..2 {
                            let e = 100. * (f.travel[i] - r[i]).abs();
                            if i == 0 && r[i] > 0.63 {
                                high.add(e)
                            }
                            if e > 0.01 {
                                println!(
                                    "FAIL tick={} end={} direct={} ref={} error_pp={}",
                                    f.tick, i, f.travel[i], r[i], e
                                );
                            }
                            stats[i][band(r[i])].add(e);
                            rlo[i] = rlo[i].min(r[i]);
                            rhi[i] = rhi[i].max(r[i]);
                            sum[i] += e;
                            peak[i] = peak[i].max(e)
                        }
                    }
                }
                let [a, b] = reference.unwrap_or([f64::NAN; 2]);
                let [x, y, z] = f.pos;
                let [u, v, w] = f.vel;
                writeln!(
                    out,
                    "{},{},{},{},{a},{b},{x},{y},{z},{u},{v},{w},{},{},{},{},{},{},{}",
                    f.tick,
                    f.slot,
                    f.travel[0],
                    f.travel[1],
                    f.rpm,
                    f.gear,
                    f.throttle,
                    f.model,
                    f.track,
                    f.rear_raw,
                    begin.elapsed().as_secs_f64()
                )
                .unwrap()
            }
        }
    }
    println!(
        "samples={n} elapsed={:.3}s gaps={gaps} moving={moving} matched={matched}",
        begin.elapsed().as_secs_f64()
    );
    println!(
        "actual {:.2} samples/s",
        n as f64 / begin.elapsed().as_secs_f64()
    );
    println!("one-second sample counts {bins:?}");
    if high.n == 0 {
        println!("No additional high-travel reference samples this run")
    } else {
        println!("Fork above 63% {}", high.report())
    }
    if n > 0 {
        for i in 0..2 {
            println!(
                "{} direct {:.4}..{:.4}%",
                ["fork", "rear"][i],
                lo[i] * 100.,
                hi[i] * 100.
            );
            if matched > 0 {
                println!(
                    "moving reference {:.4}..{:.4}%",
                    rlo[i] * 100.,
                    rhi[i] * 100.
                );
                for j in 0..5 {
                    println!(
                        "{} {}",
                        ["0-25", "25-50", "50-75", "75-100", "outside"][j],
                        stats[i][j].report()
                    )
                }
            }
        }
    }
    if matched > 0 {
        println!(
            "absolute error in percentage points: mean {:?} max {:?}",
            sum.map(|s| s / matched as f64),
            peak
        )
    }
}
