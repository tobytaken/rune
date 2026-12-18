//! Whether the app is the active one, the app the system sends keys to, and the watcher behind
//! [`App::on_app_active`](crate::App::on_app_active).
//!
//! macOS reports it with `NSApplicationDidBecomeActiveNotification` and
//! `NSApplicationDidResignActiveNotification`, from the default notification center, on the main
//! thread. Each window's own key status still comes through [`App::on_focus`](crate::App::on_focus):
//! a panel of the app's own taking key status (an open panel, an alert) moves the windows' focus
//! and leaves the app active.

#[cfg(target_os = "macos")]
#[path = "active_app/macos.rs"]
mod macos;

pub(crate) type OnAppActive<S> = fn(&mut S, bool, &mut crate::Tx);

/// What the app was last reported as: delivers `active` only when it differs, so each change
/// reaches the hooks once however many notifications say so.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) fn step(last: &mut Option<bool>, active: bool) -> Option<bool> {
    if *last == Some(active) {
        return None;
    }
    *last = Some(active);
    Some(active)
}

/// Event-loop subsystem owning the platform's app-activation watcher.
///
/// Starts lazily when at least one live host registers
/// [`App::on_app_active`](crate::App::on_app_active), and tears down when none does any more or
/// the event loop exits.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct AppActiveWatch {
    started: bool,
    #[cfg(target_os = "macos")]
    platform: Option<macos::MacAppActiveWatch>,
}

#[cfg(not(target_arch = "wasm32"))]
impl AppActiveWatch {
    /// Starts the platform watcher once any live host has `App::on_app_active`, or tears it down
    /// if none is left.
    pub(crate) fn sync(
        &mut self,
        hosts: &[Option<Box<dyn crate::window::AnyHost>>],
        proxy: &winit::event_loop::EventLoopProxy<crate::window::WakeEvent>,
    ) {
        let needed = hosts.iter().flatten().any(|h| !h.finished() && h.has_app_active_hook());
        if !needed {
            self.shutdown();
            return;
        }
        if self.started {
            return;
        }
        self.started = true;
        #[cfg(target_os = "macos")]
        {
            let proxy = proxy.clone();
            self.platform = macos::MacAppActiveWatch::new(move |active| {
                proxy.send_event(crate::window::WakeEvent::AppActive(active)).ok();
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = proxy;
    }

    /// Tears down the platform watcher.
    pub(crate) fn shutdown(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.platform = None;
        }
        self.started = false;
    }
}

#[cfg(test)]
#[path = "active_app/tests.rs"]
mod tests;
