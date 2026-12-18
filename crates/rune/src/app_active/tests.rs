use super::step;

#[test]
fn each_change_is_delivered_once() {
    let mut last = Some(true);
    assert_eq!(step(&mut last, true), None, "already active at the start");
    assert_eq!(step(&mut last, false), Some(false));
    assert_eq!(step(&mut last, false), None, "resigned once");
    assert_eq!(step(&mut last, true), Some(true));

    let mut unknown = None;
    assert_eq!(step(&mut unknown, false), Some(false), "with nothing to go by, the first is a change");
}
