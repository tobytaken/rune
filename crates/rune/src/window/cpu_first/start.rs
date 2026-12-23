//! How a window that opens on the CPU renderer starts (`App::cpu_start`).

use std::time::Duration;

/// How a window that opens on the CPU renderer ([`CpuFirst`](crate::CpuFirst)) starts: what else may
/// open there, what its first frame waits for, and when its GPU starts. Set with
/// [`App::cpu_start`](crate::App::cpu_start) or
/// [`WindowSpec::cpu_start`](crate::WindowSpec::cpu_start). Linux only; ignored elsewhere.
///
/// An app whose window is transparent, and which starts another process that needs the GPU just as
/// much, could start like this:
///
/// ```no_run
/// use std::time::Duration;
/// use rune::{App, AppSpec, CpuStart, WindowOptions, el};
///
/// // So that the first frame has little to wait for.
/// rune::text::prewarm_system_fonts();
/// App::new(AppSpec::new("Viewer", (960.0, 640.0), || (), |_, _| el()))
///     .window_options(WindowOptions::default().transparent(true))
///     .cpu_start(
///         CpuStart::default()
///             .transparent(true)
///             .wait_for_fonts(Duration::from_millis(50))
///             .hold_gpu(Duration::from_secs(1)),
///     )
///     .run();
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuStart {
    pub(crate) transparent: bool,
    pub(crate) fonts_wait: Duration,
    pub(crate) gpu_hold: Duration,
}

impl CpuStart {
    /// Lets a transparent window open on the CPU renderer on Wayland, as an opaque one does. By
    /// default it waits for the GPU, which draws its first frame.
    ///
    /// A [`Compositor`](crate::Compositor) that does more in `render` than draw follows the CPU's
    /// frames with [`Compositor::cpu_frame`](crate::Compositor::cpu_frame).
    pub fn transparent(mut self, on: bool) -> Self {
        self.transparent = on;
        self
    }

    /// Has the first frame wait for the system's fonts its text falls back to (emoji, symbols, a
    /// script the app's own fonts lack), up to `max` from when the window is made. By default it
    /// shows placeholders for what those fonts draw, until they're loaded.
    pub fn wait_for_fonts(mut self, max: Duration) -> Self {
        self.fonts_wait = max;
        self
    }

    /// Holds the window's GPU back until the app asks for it
    /// ([`Tx::start_gpu`](crate::Tx::start_gpu)), a frame needs it, or `max` after the window was
    /// made. Meanwhile the CPU draws the window. By default the GPU starts after the first frame,
    /// where it may slow down whatever else needs the GPU then.
    pub fn hold_gpu(mut self, max: Duration) -> Self {
        self.gpu_hold = max;
        self
    }

    /// Whether being `transparent` makes a window wait for the GPU. It doesn't on Wayland, where a
    /// surface takes the CPU's pixels with their alpha, when the app allows it.
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    pub(crate) const fn transparent_waits_for_gpu(self, transparent: bool, wayland: bool) -> bool {
        transparent && !(wayland && self.transparent)
    }
}

#[cfg(test)]
#[path = "start_tests.rs"]
mod tests;
