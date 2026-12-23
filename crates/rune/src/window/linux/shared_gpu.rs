//! The GPU device of an app with several windows that start on the CPU renderer: one window makes it
//! (`Host::start_gpu`), and the others wait for that and draw with it too, as a window that opens on
//! the GPU takes the device of those there. Were each to have one made, they'd take each other's from
//! the warm slot, where one device waits at a time, or make one on this thread.

use std::cell::Cell;
use std::sync::Arc;

use super::handover::{GpuJob, SurfaceMode};
use crate::render::Gpu;
use crate::window::host::Host;

thread_local! {
    /// How many windows have a GPU being made.
    static MAKING: Cell<usize> = const { Cell::new(0) };
    /// The last search for a GPU found no hardware one that works (`searched`).
    static ONLY_SOFTWARE: Cell<bool> = const { Cell::new(false) };
}

/// A window looked for a GPU, and what it came to is a hardware one, or `only_software` works now:
/// windows may share that. Without such a search a window that draws with one may have come to it by
/// losing its hardware one too often, which says nothing for the others.
pub(super) fn searched(only_software: bool) { ONLY_SOFTWARE.with(|only| only.set(only_software)); }

/// A window's GPU is being made (`GpuJob::Building`), for as long as this lives.
pub(in crate::window) struct Making(());

impl Making {
    pub(super) fn begin() -> Self {
        MAKING.with(|n| n.set(n.get() + 1));
        Making(())
    }

    /// How many windows'.
    pub(super) fn count() -> usize { MAKING.with(Cell::get) }
}

impl Drop for Making {
    fn drop(&mut self) { MAKING.with(|n| n.set(n.get() - 1)); }
}

/// How a window on the CPU whose GPU is due gets one.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// It draws with the device another window has.
    Share,
    /// Another window's is being made. The event that ends that wakes the loop, and this window looks
    /// again.
    Wait,
    /// It has one made.
    Make,
}

/// `there`: whether another window has a device for this one. `making`: how many windows' are being
/// made.
pub(super) const fn way(there: bool, making: usize) -> Way {
    match (there, making) {
        (true, _) => Way::Share,
        (false, 0) => Way::Make,
        (false, _) => Way::Wait,
    }
}

/// Whether a window takes another's device, if that's a `software` one or not. `defer`: a software
/// GPU is left alone (`defers_software`). `only_software`: the last search found no other (`searched`).
pub(super) const fn takes(software: bool, defer: bool, only_software: bool) -> bool { !software || (only_software && !defer) }

impl SurfaceMode {
    /// `switch` for a window that takes another's device, so none was being made for it.
    pub(super) fn switch_to_shared(&mut self) -> Option<u8> {
        let SurfaceMode::Cpu { job: GpuJob::Waiting { tries, .. } | GpuJob::Needed { tries, .. }, .. } = self else { return None };
        let tries = *tries + 1;
        self.retire_cpu(tries);
        Some(tries)
    }

    /// A frame needs a GPU: whether it's to be made now. Where another window's is there or being made,
    /// the next idle turn sees to it, whether the first frame is out or not. A software one is left alone
    /// only while no frame wants it.
    pub(super) fn need(&mut self, way: &Way, defer: bool) -> bool {
        if *way == Way::Make {
            self.end_need();
            return true;
        }
        let SurfaceMode::Cpu { job, .. } = self else { return false };
        *job = match *job {
            GpuJob::Held { .. } => GpuJob::Needed { tries: 0, defer },
            GpuJob::Waiting { tries, .. } => GpuJob::Needed { tries, defer },
            GpuJob::Needed { tries, defer: before } => GpuJob::Needed { tries, defer: before && defer },
            GpuJob::Building { .. } | GpuJob::SoftwareDeferred | GpuJob::Failed => return false,
        };
        false
    }

    /// Whether a frame needs a GPU that isn't being made for this window, and if so whether a software
    /// one is left alone.
    pub(super) fn needed(&self) -> Option<bool> {
        let SurfaceMode::Cpu { job: GpuJob::Needed { defer, .. }, .. } = self else { return None };
        Some(*defer)
    }

    /// The one it needs is to be made for it after all.
    fn end_need(&mut self) {
        let SurfaceMode::Cpu { job, .. } = self else { return };
        if let GpuJob::Needed { tries, .. } = *job { *job = GpuJob::Waiting { tries, retry_at: None }; }
    }

    /// The GPU being made for this window won't be used: no other window waits for it.
    pub(super) fn stop_making(&mut self) {
        let SurfaceMode::Cpu { job, .. } = self else { return };
        if matches!(job, GpuJob::Building { .. }) { *job = GpuJob::Failed; }
    }
}

impl Host {
    /// The device another window draws with, if one does that this window would take. `defer`: not a
    /// software one.
    pub(in crate::window) fn others_gpu(&self, defer: bool) -> Option<Arc<Gpu>> {
        let gpu = self.gpu_pool.borrow().upgrade().filter(|gpu| !gpu.is_lost()).or_else(crate::render::live_surface_gpu)?;
        let software = crate::gpu::pick::is_software_info(&gpu.adapter.get_info());
        takes(software, defer, ONLY_SOFTWARE.with(Cell::get)).then_some(gpu)
    }

    /// A frame needs the GPU: it's made now, or the next idle turn shares another window's, there or on
    /// its way. A window can't change sides within a frame.
    pub(super) fn need_gpu(&mut self, defer: bool) {
        let way = way(self.others_gpu(defer).is_some(), Making::count());
        if self.win.as_mut().is_some_and(|w| w.native.mode.need(&way, defer)) { self.start_gpu(defer); }
    }

    /// This window's GPU is due: it shares another window's, or has one made.
    pub(super) fn seek_gpu(&mut self) {
        let needed = self.win.as_ref().and_then(|w| w.native.mode.needed());
        let defer = needed.unwrap_or_else(|| self.idle_defers_software());
        match way(self.others_gpu(defer).is_some(), Making::count()) {
            Way::Share => {
                let Some(tries) = self.win.as_mut().and_then(|w| w.native.mode.switch_to_shared()) else { return };
                crate::marks::mark("gpu.window.shared");
                self.take_over(tries);
            }
            Way::Wait => {}
            Way::Make => {
                if let Some(w) = self.win.as_mut() { w.native.mode.end_need(); }
                self.start_gpu(defer);
            }
        }
    }
}

#[cfg(test)]
#[path = "shared_gpu_tests.rs"]
mod tests;
