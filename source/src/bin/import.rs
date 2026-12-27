fn main() {
    let output = std::env::args().nth(1).unwrap();
    for i in 1..=4 {
        let ride = mx_tuner::ride::Ride::csv(std::path::Path::new(&format!(
            "../../outputs/MX-ride-{i}.csv"
        )))
        .unwrap();
        ride.save(std::path::Path::new(&format!("{output}/Imported-{i}.mxr")))
            .unwrap()
    }
}
