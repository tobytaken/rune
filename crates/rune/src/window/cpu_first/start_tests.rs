use crate::{App, AppSpec, WindowSpec};

#[test]
fn how_a_window_starts_on_the_cpu_is_kept_from_the_app_and_from_its_own_spec() {
    let spec = || AppSpec::new("plan", (640.0, 480.0), || (), |_, _| crate::el());
    let start = crate::CpuStart::default().transparent(true).hold_gpu(std::time::Duration::from_secs(1));
    assert_eq!(App::new(spec()).cpu_start, crate::CpuStart::default());
    assert_eq!(WindowSpec::from_app("plan", App::new(spec()).cpu_start(start)).app.cpu_start, start);
    assert_eq!(WindowSpec::new("plan", spec()).cpu_start(start).app.cpu_start, start);
}

#[test]
fn a_transparent_window_starts_on_the_cpu_only_with_the_apps_leave_and_on_wayland() {
    let leave = crate::CpuStart::default().transparent(true);
    assert!(!leave.transparent_waits_for_gpu(true, true));
    assert!(leave.transparent_waits_for_gpu(true, false), "X11");
    assert!(crate::CpuStart::default().transparent_waits_for_gpu(true, true), "the app gave no leave");
    assert!(!crate::CpuStart::default().transparent_waits_for_gpu(false, true), "an opaque window never waits for it");
}
