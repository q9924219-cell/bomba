use mx_tuner::tune::*;
fn main() {
    let data = std::fs::read(folder().join("mxtuner_base_1684")).unwrap();
    let values = [
        95., 75., 85., 95., 85., 60., 100., 90., 70., 89., 88., 55., 45.,
    ];
    assert_eq!(render(&data, "rm125", values).unwrap(), data);
    println!("Byte-identical round trip");
}
