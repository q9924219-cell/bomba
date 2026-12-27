use mx_tuner::{
    analysis::analyze,
    ride::Ride,
    tune::{evaluate, Class, Guide, Profile, NAMES},
};
#[test]
fn joined_track_13() {
    let Some(dir) = std::env::var_os("MX_TEST_DATA") else {
        return;
    };
    let read =
        |i| Ride::csv(&std::path::PathBuf::from(&dir).join(format!("MX-ride-{i}.csv"))).unwrap();
    let mut a = read(1);
    for i in 2..=3 {
        let mut b = read(i);
        assert!(a.compatible(&b) && a.capped && b.capped);
        let offset = a.points.last().unwrap().epoch + 1;
        for x in &mut b.points {
            x.epoch += offset
        }
        a.points.extend(b.points);
    }
    a.settings = Some([
        90., 63., 75., 70., 70., 35., 80., 90., 60., 90., 70., 75., 35.,
    ]);
    let m = analyze(&a);
    // Track 27 contributes only the cross-track bottoming warning.
    let path = std::env::temp_dir().join(format!(
        "mx-warning-{}-{}.mxr",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    read(4).save(&path).unwrap();
    let p = evaluate(
        &a,
        &m,
        std::slice::from_ref(&path),
        None,
        Profile(Guide::MX, Class::C250),
    );
    std::fs::remove_file(path).unwrap();
    assert!(p.notices.iter().any(|v| v.contains("Fork bottomed")));
    assert_eq!(p.verdict, "No comparable previous ride");
    assert_eq!(
        p.changes
            .iter()
            .map(|c| (c.index, c.new))
            .collect::<Vec<_>>(),
        vec![(8, 65.)]
    );
    assert!(m.seconds > 110. && m.seconds < 111.);
    println!("Joined rides 1-3, track {}, model {}. {:.3} s, {} landings, {} hard. Peak {:?}, rear capped. Packing {:?}, dives >=35pp {}",a.track,a.model,m.seconds,m.landings.len(),m.landings.iter().filter(|x|x.impact>=25.).count(),m.peak,m.packing,m.dive.iter().filter(|&&x|x>=0.35).count());
    for h in &m.hits {
        println!(
            "{:?} {} {:.3} {} {}",
            h.kind, h.end, h.peak, h.above, h.ticks
        )
    }
    for c in &p.changes {
        println!(
            "{} {} -> {} {} {}",
            NAMES[c.index], c.old, c.new, c.confidence, c.reason
        )
    }
    println!("{:?} {}", p.notices, p.verdict);
}
