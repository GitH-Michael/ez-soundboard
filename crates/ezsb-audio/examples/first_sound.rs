//! Listens to a PipeWire node as a call app would and stamps each sound that starts on it,
//! for scripts/measure.sh's click-to-sound check.
//!
//!   cargo run --release -p ezsb-audio --example first_sound -- [node] [latency]
//!
//! Records `node` (default: ez-soundboard-mic) at 48 kHz mono, asking the graph for
//! `latency` (default 1024/48000, PipeWire's default quantum: about 21 ms). Prints `ready`
//! once audio flows, then `onset <ns>` for each sound that starts after at least 200 ms of
//! silence: the wall clock (nanoseconds since 1970, as `date +%s%N`) of its first loud
//! sample. Runs until killed.

#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const RATE: u32 = 48_000;
/// Louder than this is sound (the generated sounds start at a third of full scale).
const LOUD: f32 = 0.01;
/// Silence this long ends a sound, so the next loud sample is a new onset.
const GAP_FRAMES: u64 = RATE as u64 / 5;

/// Finds the starts of sounds in a stream of mono buffers.
#[derive(Default)]
struct Onsets {
    /// Quiet frames since the last loud one (starts as a full gap).
    quiet: Option<u64>,
}

impl Onsets {
    /// The index of the frame in `buffer` where a new sound starts, if one does.
    fn feed(&mut self, buffer: &[f32]) -> Option<usize> {
        let mut quiet = self.quiet.unwrap_or(GAP_FRAMES);
        let mut onset = None;
        for (i, s) in buffer.iter().enumerate() {
            if s.abs() > LOUD {
                if quiet >= GAP_FRAMES && onset.is_none() {
                    onset = Some(i);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        self.quiet = Some(quiet);
        onset
    }
}

fn now_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

#[cfg(target_os = "linux")]
fn main() {
    use pipewire as pw;
    use pw::properties::properties;
    use pw::spa;
    use pw::stream::{StreamFlags, StreamRc, StreamState};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let node = args
        .first()
        .map_or("ez-soundboard-mic", String::as_str)
        .to_owned();
    let latency = args.get(1).map_or("1024/48000", String::as_str).to_owned();

    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).expect("a PipeWire loop");
    let context = pw::context::ContextRc::new(&mainloop, None).expect("a PipeWire context");
    let core = context.connect_rc(None).expect("PipeWire is running");
    let stream = StreamRc::new(
        core,
        "first_sound",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Communication",
            *pw::keys::NODE_LATENCY => latency.as_str(),
            "target.object" => node.as_str(),
        },
    )
    .expect("a capture stream");
    let _listener = stream
        .add_local_listener_with_user_data(Onsets::default())
        .state_changed(|_, _, _, new| {
            if matches!(new, StreamState::Streaming) {
                println!("ready");
                let _ = std::io::stdout().flush();
            }
        })
        .process(|stream, onsets| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let arrived = now_ns();
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let size = data.chunk().size() as usize;
            let Some(bytes) = data.data() else { return };
            let samples: Vec<f32> = bytes[..size.min(bytes.len())]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            if let Some(i) = onsets.feed(&samples) {
                let at = arrived + i as u128 * 1_000_000_000 / u128::from(RATE);
                println!("onset {at}");
                let _ = std::io::stdout().flush();
            }
        })
        .register()
        .expect("a stream listener");

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(1);
    let object = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    let format =
        spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &object)
            .expect("a fixed format serializes")
            .0
            .into_inner();
    stream
        .connect(
            spa::utils::Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut [spa::pod::Pod::from_bytes(&format).expect("a serialized format is a pod")],
        )
        .expect("the capture connects");
    mainloop.run();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("first_sound needs PipeWire (Linux)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_after_silence_is_an_onset_at_its_first_loud_frame() {
        let mut o = Onsets::default();
        assert_eq!(o.feed(&[0.0; 512]), None);
        let mut b = [0.0; 512];
        b[100] = 0.3;
        b[101] = -0.3;
        assert_eq!(o.feed(&b), Some(100));
    }

    #[test]
    fn a_sound_that_goes_on_is_one_onset() {
        let mut o = Onsets::default();
        assert_eq!(o.feed(&[0.3; 512]), Some(0));
        let mut b = [0.0; 512];
        b[400] = 0.3;
        assert_eq!(o.feed(&b), None, "a short dip is not a new sound");
        assert_eq!(o.feed(&[0.3; 64]), None);
    }

    #[test]
    fn a_sound_after_a_long_gap_is_a_new_onset() {
        let mut o = Onsets::default();
        assert_eq!(o.feed(&[0.3; 64]), Some(0));
        assert_eq!(o.feed(&vec![0.0; GAP_FRAMES as usize]), None);
        assert_eq!(o.feed(&[0.0, 0.3]), Some(1));
    }
}
