use mx_tuner::{
    memory::Frame,
    ride::{Recorder, Ride},
};

#[test]
fn disconnect_restart_and_track_change() {
    let mut f = Frame {
        tick: 123,
        track: 13,
        model: 28,
        vel: [40., 1., 0.],
        ..Default::default()
    };
    let mut ride = Ride::default();
    let mut rec = Recorder::default();
    assert!(rec.push(&mut ride, &f));
    // Same action as the UI's status handler on process loss.
    rec.split();
    f.tick += 1;
    assert!(rec.push(&mut ride, &f));
    f.tick = 1;
    assert!(rec.push(&mut ride, &f));
    assert_eq!(
        ride.points.iter().map(|p| p.epoch).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    f.tick += 1;
    f.track = 27;
    assert!(!rec.push(&mut ride, &f));
    f.track = 13;
    f.model += 1;
    assert!(!rec.push(&mut ride, &f));
    assert_eq!(ride.points.len(), 3);
}
