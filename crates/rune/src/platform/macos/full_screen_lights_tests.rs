use super::stand_in_frames;

#[test]
fn the_stand_ins_sit_at_the_spot_from_the_top_left() {
    let (group, buttons) = stand_in_frames((16.0, 17.0), 20.0, (14.0, 16.0), (1512.0, 982.0), false, false);
    // Unflipped: the group's origin is its bottom-left, 17 points down from the top.
    assert_eq!(group, [16.0, 982.0 - 17.0 - 16.0, 54.0, 16.0]);
    assert_eq!(buttons, [(0.0, 0.0), (20.0, 0.0), (40.0, 0.0)]);

    let (group, _) = stand_in_frames((16.0, 17.0), 20.0, (14.0, 16.0), (1512.0, 982.0), true, false);
    assert_eq!(group[1], 17.0, "a flipped view counts from the top");
}

#[test]
fn a_right_to_left_apps_sit_in_from_the_right_close_outermost() {
    let (group, buttons) = stand_in_frames((16.0, 17.0), 20.0, (14.0, 16.0), (1000.0, 800.0), true, true);
    assert_eq!(group[0] + group[2], 1000.0 - 16.0);
    assert_eq!(buttons[0].0, 40.0, "Close at the group's right end");
    assert_eq!(buttons[2].0, 0.0);
}
