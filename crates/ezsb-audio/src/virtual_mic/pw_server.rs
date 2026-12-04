//! The [`Server`] the default-source rules work on, over the PipeWire loop thread: the
//! "default" metadata, and waiting (with the loop running) for the server's answers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;

use super::default_source::Server;
use super::graph::{json_name, name_in, Graph};
use super::NODE_NAME;

/// The key of the default source the user chose.
pub(super) const CONFIGURED_KEY: &str = "default.configured.audio.source";
/// The longest wait for an answer from the server. The session manager answers in
/// milliseconds, but on a machine busy with other work it took over 2 s (tests under load,
/// 2026-11-19). The loop keeps running meanwhile. One give-back may wait up to three times
/// (the fresh read, the set, its fallback read): 15 s on a server that doesn't answer, past
/// the 10 s grace of a quit on a signal; `signals.rs` then joins the quit thread rather
/// than ending the process, so the give-back still finishes.
const WAIT: Duration = Duration::from_secs(5);

/// The bound "default" metadata objects and their listeners.
pub(super) type Metadata =
    Rc<RefCell<Vec<(u32, pw::metadata::Metadata, pw::metadata::MetadataListener)>>>;

/// Runs the loop until `done` holds, or [`WAIT`] passes (false). Whatever answers `done`
/// must quit the loop, so the check runs again.
pub(super) fn wait_for(mainloop: &pw::main_loop::MainLoopRc, done: impl Fn() -> bool) -> bool {
    let timed_out = Rc::new(Cell::new(false));
    let timer = mainloop.loop_().add_timer({
        let timed_out = timed_out.clone();
        let mainloop = mainloop.clone();
        move |_| {
            timed_out.set(true);
            mainloop.quit();
        }
    });
    let _ = timer.update_timer(Some(WAIT), None);
    while !done() {
        if timed_out.get() {
            return false;
        }
        mainloop.run();
    }
    true
}

/// Waits until the server has handled everything sent so far (and sent its events back).
pub(super) fn roundtrip(mainloop: &pw::main_loop::MainLoopRc, core: &pw::core::CoreRc) -> bool {
    let Ok(pending) = core.sync(0) else {
        return false;
    };
    let reached = Rc::new(Cell::new(false));
    let _listener = core
        .add_listener_local()
        .done({
            let reached = reached.clone();
            let mainloop = mainloop.clone();
            move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    reached.set(true);
                    mainloop.quit();
                }
            }
        })
        .register();
    wait_for(mainloop, || reached.get())
}

/// The configured default source as the loop thread sees it.
pub(super) struct PwServer<'a> {
    pub mainloop: &'a pw::main_loop::MainLoopRc,
    pub core: &'a pw::core::CoreRc,
    pub registry: &'a pw::registry::RegistryRc,
    pub graph: &'a RefCell<Graph>,
    pub metadata: &'a Metadata,
}

impl PwServer<'_> {
    /// The configured default source as the server has it now, read through a new binding
    /// of the "default" metadata (a bind sends every value). `None`: no answer.
    fn fresh_configured(&self) -> Option<Option<String>> {
        let id = self.metadata.borrow().first()?.0;
        let object = pw::registry::GlobalObject {
            id,
            permissions: pw::permissions::PermissionFlags::empty(),
            type_: pw::types::ObjectType::Metadata,
            version: 3,
            props: None::<&pw::spa::utils::dict::DictRef>,
        };
        let meta: pw::metadata::Metadata = self.registry.bind(&object).ok()?;
        let value = Rc::new(RefCell::new(None));
        let _listener = meta
            .add_listener_local()
            .property({
                let value = value.clone();
                move |_, key, _, v| {
                    if key == Some(CONFIGURED_KEY) {
                        *value.borrow_mut() = v.and_then(name_in);
                    }
                    0
                }
            })
            .register();
        if !roundtrip(self.mainloop, self.core) {
            return None;
        }
        let fresh = value.borrow().clone();
        Some(fresh)
    }
}

impl Server for PwServer<'_> {
    fn configured(&self) -> Option<String> {
        // A change the server already sent may still wait unread (the loop doesn't run
        // between a quit and the give-back): read it first, or a mic the user chose just
        // before would be overwritten with the old one. Its event may also be lost (see
        // `set_configured`): the value comes from the server itself.
        if let Some(fresh) = self.fresh_configured() {
            self.graph.borrow_mut().configured = fresh;
        }
        self.graph.borrow().configured.clone()
    }

    fn set_configured(&mut self, name: Option<&str>) -> bool {
        {
            let metadata = self.metadata.borrow();
            let Some((_, meta, _)) = metadata.first() else {
                return false;
            };
            let value = name.map(json_name);
            let type_ = value.as_ref().map(|_| "Spa:String:JSON");
            meta.set_property(
                pw::core::PW_ID_CORE,
                CONFIGURED_KEY,
                type_,
                value.as_deref(),
            );
        }
        // The session manager keeps the metadata: its change event is the answer.
        if wait_for(self.mainloop, || {
            self.graph.borrow().configured.as_deref() == name
        }) {
            return true;
        }
        // Under load the event of a change can go missing (2026-11-19: the server had the
        // old mic back, no client heard it), and setting the value the server already has
        // sends none: ask the server for its value instead of trusting the view.
        let Some(fresh) = self.fresh_configured() else {
            return false;
        };
        let confirmed = fresh.as_deref() == name;
        self.graph.borrow_mut().configured = fresh;
        confirmed
    }

    fn ours_present(&self) -> bool {
        self.graph
            .borrow()
            .nodes
            .values()
            .any(|(name, _)| name == NODE_NAME)
    }
}

#[cfg(test)]
#[path = "pw_server_tests.rs"]
mod tests;
