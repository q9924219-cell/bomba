use mx_tuner::memory::*;
fn main() {
    let g = Game::attach(find().unwrap()).unwrap();
    for i in [
        0x21b3b8, 0x21b3ac, 0x21b3b0, 0x34cf884, 0x21b3c4, 0x1ead3e0, 0x20304e0, 0x218268,
    ] {
        println!("{i:X} {:?}", g.int(i))
    }
    let v = g.int(0x34cf884).unwrap();
    if (0..160).contains(&v) {
        println!(
            "view control {:?}",
            g.int(0x1ea21c0 + 0xb740 + 4 * v as usize)
        );
    }
    println!(
        "local {:?}",
        (0..160)
            .filter(|i| g.int(0x1ea21c0 + 0xb740 + 4 * i) == Ok(0))
            .take(4)
            .collect::<Vec<_>>()
    );
}
