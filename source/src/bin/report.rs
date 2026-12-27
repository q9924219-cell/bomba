use mx_tuner::{analysis::*, ride::*};
use std::fmt::Write;
fn main() {
    let root = std::env::args().nth(1).unwrap();
    let mut summary = String::new();
    let mut csv=String::from("ride,track,model,end,first_tick,last_tick,event_ms,samples_at_threshold,peak_pct,capped_source,label\n");
    let mut land = String::from(
        "ride,tick,air_s,impact_ft_s,fork_pct,rear_pct,fork_bounce_pp,rear_bounce_pp\n",
    );
    for i in 1..=4 {
        let ride = Ride::csv(std::path::Path::new(&format!("{root}/MX-ride-{i}.csv"))).unwrap();
        let r = analyze(&ride);
        writeln!(summary,"RIDE {i}   /   TRACK {}   /   BIKE MODEL {}\n{:.2} moving seconds, {} samples, {} estimated landings",ride.track,ride.model,r.seconds,ride.points.len(),r.landings.len()).unwrap();
        for k in 0..2 {
            let side = ["Fork", "Rear"][k];
            let h: Vec<_> = r.hits.iter().filter(|x| x.end == k).collect();
            let counts = [Kind::Landing, Kind::Bump, Kind::Sustained]
                .map(|kind| h.iter().filter(|x| x.kind == kind).count());
            let cap = k == 1 && ride.capped;
            writeln!(summary,"{side}  mean {:.1}% used, {:.1}% remaining, p95 {:.1}%, peak {:.2}%{}\n      {} bottom-outs ({} landing, {} bump, {} sustained), {} packing sequences\n      p95 compression / rebound {:.1} / {:.1} percentage points per second",r.mean[k]*100.,100.-r.mean[k]*100.,r.p95[k]*100.,r.peak[k]*100.,if cap{" (capped)"}else{""},h.len(),counts[0],counts[1],counts[2],r.packing[k],100.*r.compression[k],100.*r.rebound[k]).unwrap();
            for x in h {
                writeln!(
                    csv,
                    "{i},{},{},{side},{},{},{:.4},{},{:.5},{cap},{:?}",
                    ride.track,
                    ride.model,
                    ride.points[x.first].tick,
                    ride.points[x.last].tick,
                    x.ticks as f64 * 1000. / HZ,
                    x.above,
                    x.peak * 100.,
                    x.kind
                )
                .unwrap()
            }
        }
        for x in &r.landings {
            writeln!(
                land,
                "{i},{},{:.4},{:.3},{:.3},{:.3},{:.3},{:.3}",
                ride.points[x.index].tick,
                x.air,
                x.impact,
                x.travel[0] * 100.,
                x.travel[1] * 100.,
                x.bounce[0] * 100.,
                x.bounce[1] * 100.
            )
            .unwrap()
        }
        writeln!(
            summary,
            "Mean fork minus rear {:+.1} pp. {} off-throttle slowing windows, max dive {:.1} pp.\n",
            100. * r.balance,
            r.dive.len(),
            r.dive.iter().copied().fold(0., f64::max) * 100.
        )
        .unwrap();
    }
    println!("{summary}");
    summary.push_str("READING THE DATA\nTravel is percent of the modeled range. Ride height is represented by travel remaining. The rear is normalized swingarm rotation, not shock stroke. Rides 1 to 3 have capped rear data. Peaks in ride 4 use the raw fraction. Peak travel measures excursion, not force. No original suspension settings were embedded in these four CSVs.\n\nMovement requires speed above 3 ft/s. Derivatives use consecutive ticks only. For timing and events a single missed tick stays within the same continuous ride. Stops, restarts and longer gaps break continuity. Each event spans its first to last qualifying tick inclusive, merging successive 97% hits less than 16 ticks apart. Time within that span can dip below 97%.\n\nClassifications are estimates. Both ends below 4.5% for at least 12 ticks followed by a descent of at least 3 ft/s suggests a landing. Impact is downward speed near touchdown. Bounce is secondary compression after at least 10 points of rebound within half a second. Packing flags rising troughs over repeated bumps. Long events and extended periods above 85% without a landing are treated as sustained load. Remaining events are bumps.\n");
    for (name, data) in [
        ("Ride-summaries.txt", summary),
        ("Bottom-outs.csv", csv),
        ("Landings.csv", land),
    ] {
        std::fs::write(format!("{root}/{name}"), data).unwrap()
    }
}
