//! What the PipeWire thread knows about the graph: node names and the default source, and
//! from them which real mic feeds the virtual mic.

use std::collections::HashMap;

use super::NODE_NAME;

/// The default source's node name from the "default" metadata's JSON value.
pub(super) fn name_in(json: &str) -> Option<String> {
    let rest = json.split("\"name\"").nth(1)?;
    let start = rest.find('"')? + 1;
    let len = rest[start..].find('"')?;
    Some(rest[start..start + len].to_string())
}

/// The "default" metadata's JSON value for the node `name`.
pub(super) fn json_name(name: &str) -> String {
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{{ \"name\": \"{escaped}\" }}")
}

/// What the loop thread knows about the graph, for the status line.
#[derive(Default)]
pub(super) struct Graph {
    /// Node id -> (node.name, the name shown to people).
    pub nodes: HashMap<u32, (String, String)>,
    /// The default source's node name: the one in use (`default.audio.source`).
    pub default_source: Option<String>,
    /// The default source the user chose (`default.configured.audio.source`).
    pub configured: Option<String>,
    /// The default source the virtual mic replaced, while it holds that place.
    pub previous: Option<String>,
    /// The last default source in use that wasn't the virtual mic.
    last_real: Option<String>,
}

impl Graph {
    /// Takes a new default source in use.
    pub fn set_default_source(&mut self, name: Option<String>) {
        if let Some(n) = name.as_ref().filter(|n| *n != NODE_NAME) {
            self.last_real = Some(n.clone());
        }
        self.default_source = name;
    }

    /// The real mic's node name: the default source, or while that is the virtual mic, the
    /// mic it replaced (else the last real default, when the replaced one isn't there).
    fn real_name(&self) -> Option<&String> {
        let name = self.default_source.as_ref()?;
        if name != NODE_NAME {
            return Some(name);
        }
        let present = |n: &&String| self.nodes.values().any(|(name, _)| name == *n);
        let previous = self.previous.as_ref().filter(|n| *n != NODE_NAME);
        previous
            .filter(present)
            .or(self.last_real.as_ref())
            .or(previous)
    }

    /// The real mic's name as the system shows it, if there is one (never the virtual mic).
    pub fn real_mic(&self) -> Option<String> {
        let name = self.real_name()?;
        let shown = self
            .nodes
            .values()
            .find(|(n, _)| n == name)
            .map_or(name, |(_, d)| d);
        Some(shown.clone())
    }

    /// The real mic's node id, once it is known (never the virtual mic's).
    pub fn real_mic_id(&self) -> Option<u32> {
        let name = self.real_name()?;
        self.nodes
            .iter()
            .find(|(_, (n, _))| n == name)
            .map(|(id, _)| *id)
    }
}

#[cfg(test)]
mod tests {
    use super::{json_name, name_in, Graph, NODE_NAME};

    const YETI: &str = "alsa_input.usb-Blue_Yeti-00.analog-stereo";

    /// A graph with the Yeti (id 40) and the virtual mic (id 41), and `default` as the default source.
    fn graph(default: &str) -> Graph {
        let mut g = Graph::default();
        g.nodes
            .insert(40, (YETI.into(), "Yeti Stereo Microphone".into()));
        g.nodes
            .insert(41, (NODE_NAME.into(), "ez-soundboard mic".into()));
        g.default_source = Some(default.into());
        g
    }

    #[test]
    fn the_real_mic_is_the_default_source_by_its_shown_name() {
        let g = graph(YETI);
        assert_eq!(g.real_mic().as_deref(), Some("Yeti Stereo Microphone"));
        assert_eq!(g.real_mic_id(), Some(40));
    }

    #[test]
    fn the_virtual_mic_is_never_the_real_mic() {
        let g = graph(NODE_NAME);
        assert_eq!(g.real_mic(), None);
        assert_eq!(g.real_mic_id(), None);
    }

    #[test]
    fn a_default_not_seen_yet_shows_its_raw_name_and_has_no_id() {
        let g = graph("alsa_input.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(
            g.real_mic().as_deref(),
            Some("alsa_input.pci-0000_00_1f.3.analog-stereo")
        );
        assert_eq!(g.real_mic_id(), None);
    }

    #[test]
    fn a_removed_real_mic_has_no_id() {
        let mut g = graph(YETI);
        g.nodes.remove(&40);
        assert_eq!(g.real_mic_id(), None);
        assert_eq!(g.real_mic().as_deref(), Some(YETI));
    }

    #[test]
    fn no_default_source_means_no_real_mic() {
        let mut g = graph(YETI);
        g.default_source = None;
        assert_eq!(g.real_mic(), None);
        assert_eq!(g.real_mic_id(), None);
    }

    #[test]
    fn while_the_virtual_mic_is_the_default_the_real_mic_is_the_one_it_replaced() {
        let mut g = graph(YETI);
        g.set_default_source(Some(NODE_NAME.into()));
        g.previous = Some(YETI.into());
        assert_eq!(g.real_mic().as_deref(), Some("Yeti Stereo Microphone"));
        assert_eq!(g.real_mic_id(), Some(40));
    }

    #[test]
    fn with_no_usable_record_the_real_mic_is_the_last_default_before_the_virtual_mic() {
        let mut g = Graph::default();
        g.nodes
            .insert(40, (YETI.into(), "Yeti Stereo Microphone".into()));
        g.set_default_source(Some(YETI.into()));
        g.set_default_source(Some(NODE_NAME.into()));
        // No record (the user picked the virtual mic), or one naming a mic that is gone.
        assert_eq!(g.real_mic_id(), Some(40));
        g.previous = Some("unplugged-mic".into());
        assert_eq!(g.real_mic_id(), Some(40));
        // The record never names the virtual mic itself.
        g.previous = Some(NODE_NAME.into());
        assert_eq!(g.real_mic_id(), Some(40));
    }

    #[test]
    fn a_default_the_user_picks_while_ours_is_held_is_the_real_mic() {
        let mut g = graph(NODE_NAME);
        g.previous = Some("unplugged-mic".into());
        g.nodes.insert(42, ("usb-headset".into(), "Headset".into()));
        g.set_default_source(Some("usb-headset".into()));
        assert_eq!(g.real_mic_id(), Some(42));
    }

    #[test]
    fn reads_the_node_name_from_the_default_metadata_value() {
        assert_eq!(
            name_in(r#"{ "name": "alsa_input.usb-Blue_Yeti-00.analog-stereo" }"#).as_deref(),
            Some("alsa_input.usb-Blue_Yeti-00.analog-stereo")
        );
        assert_eq!(name_in("{}"), None);
    }

    #[test]
    fn writes_a_node_name_as_the_default_metadata_value() {
        assert_eq!(json_name(YETI), format!("{{ \"name\": \"{YETI}\" }}"));
        assert_eq!(name_in(&json_name(YETI)).as_deref(), Some(YETI));
        assert_eq!(json_name("a\"b\\c"), r#"{ "name": "a\"b\\c" }"#);
    }
}
