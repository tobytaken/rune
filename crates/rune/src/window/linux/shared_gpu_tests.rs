use super::super::cpu_frame::Cpu;
use super::super::handover::{GpuJob, SurfaceMode};
use super::{Making, ONLY_SOFTWARE, Way, searched, takes, way};

fn on_cpu(job: GpuJob) -> SurfaceMode { SurfaceMode::Cpu { cpu: Cpu::fake(false).0, job } }

fn building(tries: u8) -> GpuJob {
    let (latest, pick, since) = (Default::default(), Default::default(), crate::time::now());
    GpuJob::Building { tries, latest, pick, since, slow_logged: false, _making: Making::begin() }
}

#[test]
fn of_windows_whose_gpus_are_due_at_once_one_has_it_made_and_the_others_share_it() {
    assert_eq!(way(false, Making::count()), Way::Make, "the first window");
    let first = on_cpu(building(1));
    assert_eq!(way(false, Making::count()), Way::Wait, "the others wait for the first's");
    assert_eq!(way(true, Making::count()), Way::Share, "it's there");
    drop(first);
    assert_eq!(way(true, Making::count()), Way::Share);
    assert_eq!(way(false, Making::count()), Way::Make, "the first got none, or closed: the next one tries");
}

#[test]
fn every_gpu_being_made_is_waited_for() {
    let (first, second) = (Making::begin(), Making::begin());
    drop(first);
    assert_eq!(Making::count(), 1);
    drop(second);
    assert_eq!(Making::count(), 0);
}

#[test]
fn a_software_gpu_is_shared_only_where_one_is_wanted() {
    for only_software in [false, true] {
        assert!(takes(false, true, only_software) && takes(false, false, only_software), "a hardware one always is");
        assert!(!takes(true, true, only_software), "the CPU renderer draws on");
    }
    assert!(takes(true, false, true));
}

#[test]
fn a_software_gpu_another_window_fell_back_to_is_left_to_it_while_a_hardware_one_may_work() {
    let found = || ONLY_SOFTWARE.with(std::cell::Cell::get);
    assert!(!takes(true, false, found()), "this window's own may well be a hardware one");
    searched(true);
    assert!(takes(true, false, found()), "nothing else works now");
    searched(false);
    assert!(!takes(true, false, found()), "a later window came out on a hardware one");
}

#[test]
fn a_window_switches_to_a_shared_gpu_only_while_it_waits_for_one() {
    let mut mode = on_cpu(GpuJob::Waiting { tries: 1, retry_at: None });
    assert_eq!(mode.switch_to_shared(), Some(2));
    assert!(matches!(mode, SurfaceMode::Handing { tries: 2, .. }));
    assert_eq!(mode.switch_to_shared(), None);
    for job in [GpuJob::Held { until: crate::time::now() }, GpuJob::SoftwareDeferred, GpuJob::Failed] {
        let mut mode = on_cpu(job);
        assert_eq!(mode.switch_to_shared(), None);
        assert!(mode.cpu_draws());
    }
}

#[test]
fn a_frame_that_needs_the_gpu_waits_for_another_windows_and_then_takes_it() {
    let other = on_cpu(building(1));
    let mut mode = on_cpu(GpuJob::Held { until: crate::time::now() });
    assert_eq!(way(false, Making::count()), Way::Wait);
    assert!(!mode.need(&Way::Wait, true));
    assert_eq!(mode.needed(), Some(true), "due at the next idle turn, its first frame out or not");
    assert!(!mode.need(&Way::Share, false) && !mode.need(&Way::Wait, true));
    assert_eq!(mode.needed(), Some(false), "a frame that takes a software one isn't forgotten");
    assert_eq!(Making::count(), 1, "one is made, not two");
    drop(other);
    assert_eq!(mode.switch_to_shared(), Some(1));
}

#[test]
fn a_window_whose_awaited_gpu_came_to_nothing_has_one_made() {
    let mut mode = on_cpu(GpuJob::Waiting { tries: 1, retry_at: Some(crate::time::now()) });
    let starts = |mode: &SurfaceMode| matches!(mode, SurfaceMode::Cpu { job: GpuJob::Waiting { tries: 1, retry_at: None }, .. });
    mode.need(&Way::Wait, false);
    mode.end_need();
    assert_eq!(mode.needed(), None);
    assert!(starts(&mode), "what `start_gpu` starts from");
    // The next frame may come before that idle turn, and take a software one where the first didn't.
    mode.need(&Way::Wait, true);
    assert!(mode.need(&Way::Make, false));
    assert!(starts(&mode), "it's made for this frame, not for the one before");
}

#[test]
fn a_gpu_made_for_a_window_that_lost_its_own_for_good_is_waited_for_no_longer() {
    let mut mode = on_cpu(building(1));
    mode.stop_making();
    assert!(matches!(mode, SurfaceMode::Cpu { job: GpuJob::Failed, .. }));
    assert_eq!(Making::count(), 0);
    let mut mode = on_cpu(GpuJob::SoftwareDeferred);
    assert!(!mode.need(&Way::Wait, false));
    assert_eq!(mode.needed(), None);
}
