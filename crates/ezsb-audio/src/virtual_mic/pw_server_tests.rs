//! Against a real PipeWire (under `scripts/pipewire-session.sh`, which sets `EZSB_PIPEWIRE`).

use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;

use pipewire as pw;
use pw::types::ObjectType;

use super::*;

const MIC: &str = "ezsb-test-mic";

/// Under load PipeWire once didn't send the change event of a default the server took
/// (default_mic test, 2026-11-19: the configured source became the old mic, no client heard
/// it). The app's view then stays behind; setting the value the server already has sends no
/// event either. The server's own value must still count as the answer.
#[test]
fn a_change_the_server_has_counts_even_without_its_event() {
    if std::env::var_os("EZSB_PIPEWIRE").is_none() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let value = json_name(MIC);
    let set = Command::new("pw-metadata")
        .args([
            "-n",
            "default",
            "0",
            CONFIGURED_KEY,
            &value,
            "Spa:String:JSON",
        ])
        .output()
        .expect("pw-metadata runs");
    assert!(set.status.success());

    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).unwrap();
    let context = pw::context::ContextRc::new(&mainloop, None).unwrap();
    let core = context.connect_rc(None).unwrap();
    let registry = core.get_registry_rc().unwrap();
    let graph = Rc::new(RefCell::new(Graph::default()));
    let metadata = Metadata::default();
    let _registry_listener = registry
        .add_listener_local()
        .global({
            let registry = registry.downgrade();
            let graph = graph.clone();
            let metadata = metadata.clone();
            let mainloop = mainloop.clone();
            move |obj| {
                let named = obj.props.and_then(|p| p.get("metadata.name")) == Some("default");
                if obj.type_ != ObjectType::Metadata || !named {
                    return;
                }
                let meta: pw::metadata::Metadata = registry.upgrade().unwrap().bind(obj).unwrap();
                let listener = meta
                    .add_listener_local()
                    .property({
                        let graph = graph.clone();
                        let mainloop = mainloop.clone();
                        move |_, key, _, value| {
                            if key == Some(CONFIGURED_KEY) {
                                graph.borrow_mut().configured = value.and_then(name_in);
                                mainloop.quit();
                            }
                            0
                        }
                    })
                    .register();
                metadata.borrow_mut().push((obj.id, meta, listener));
            }
        })
        .register();
    roundtrip(&mainloop, &core);
    roundtrip(&mainloop, &core);
    assert_eq!(graph.borrow().configured.as_deref(), Some(MIC));

    // The event of a change was missed: the app still thinks another one is chosen.
    graph.borrow_mut().configured = Some("missed".into());
    let mut server = PwServer {
        mainloop: &mainloop,
        core: &core,
        registry: &registry,
        graph: &graph,
        metadata: &metadata,
    };
    // Reading it asks the server.
    assert_eq!(server.configured().as_deref(), Some(MIC));
    // Setting the value the server has is confirmed.
    graph.borrow_mut().configured = Some("missed".into());
    assert!(server.set_configured(Some(MIC)), "not confirmed");
    assert_eq!(graph.borrow().configured.as_deref(), Some(MIC));
}
