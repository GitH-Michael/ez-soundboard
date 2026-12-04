//! Windows' virtual mic goes through VB-CABLE: finding "CABLE Input" in the output list,
//! and the feed that plays the mic bus into it with the real mic mixed in. The device
//! lists are fake and the mic bus comes from the offline output, so this runs anywhere.

mod common;

use common::{fixture, offline_engine, peak};
use ezsb_audio::output::BUFFER_FRAMES;
use ezsb_audio::virtual_mic::cable::{
    cable_end, cable_mic, choose_real_mic, find_cable, needs_tidy, real_mic_to_capture,
    remember_mic, remembered_mic, tidy_steps, CableEnd, CableFeed, Endpoint, TidyStep, FEED_NAME,
    MIC_NAME,
};
use ezsb_audio::{MicTap, CHANNELS, MIC_RATE};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| n.to_string()).collect()
}

#[test]
fn finds_cable_input_among_the_outputs() {
    let outputs = names(&[
        "Speakers (Realtek(R) Audio)",
        "CABLE Input (VB-Audio Virtual Cable)",
        "Headphones (USB Audio)",
    ]);
    assert_eq!(
        find_cable(&outputs).as_deref(),
        Some("CABLE Input (VB-Audio Virtual Cable)")
    );
}

#[test]
fn no_cable_when_vb_cable_is_not_installed() {
    let outputs = names(&["Speakers (Realtek(R) Audio)", "Headphones (USB Audio)"]);
    assert_eq!(find_cable(&outputs), None);
    assert_eq!(find_cable(&[]), None);
}

#[test]
fn finds_a_cable_the_user_renamed_by_its_driver_name() {
    // Windows keeps the driver's name in brackets when the user renames the device.
    let outputs = names(&[
        "Speakers (Realtek(R) Audio)",
        "Soundboard (VB-Audio Virtual Cable)",
    ]);
    assert_eq!(
        find_cable(&outputs).as_deref(),
        Some("Soundboard (VB-Audio Virtual Cable)")
    );
}

#[test]
fn prefers_the_plain_cable_input_over_other_vb_audio_outputs() {
    let outputs = names(&[
        "Voicemeeter Input (VB-Audio Voicemeeter VAIO)",
        "CABLE In 16ch (VB-Audio Virtual Cable)",
        "CABLE Input (VB-Audio Virtual Cable)",
    ]);
    assert_eq!(
        find_cable(&outputs).as_deref(),
        Some("CABLE Input (VB-Audio Virtual Cable)")
    );
}

#[test]
fn never_captures_the_cable_itself_as_the_real_mic() {
    assert_eq!(
        real_mic_to_capture(Some("Microphone (USB Audio)".into())).as_deref(),
        Some("Microphone (USB Audio)")
    );
    // The default recording device is the cable's other end: capturing it would loop.
    assert_eq!(
        real_mic_to_capture(Some("CABLE Output (VB-Audio Virtual Cable)".into())),
        None
    );
    assert_eq!(real_mic_to_capture(None), None);
}

const CABLE_OUT: &str = "CABLE Output (VB-Audio Virtual Cable)";
const USB: &str = "Microphone (USB Audio)";
const HEADSET: &str = "Headset Microphone (Arctis 7)";

fn inputs(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_real_default_mic_is_the_one_captured() {
    let list = inputs(&[CABLE_OUT, USB, HEADSET]);
    assert_eq!(
        choose_real_mic(Some(HEADSET), &list, Some(USB)).as_deref(),
        Some(HEADSET)
    );
}

#[test]
fn with_the_cable_as_default_the_last_real_mic_is_captured() {
    let list = inputs(&[CABLE_OUT, USB, HEADSET]);
    assert_eq!(
        choose_real_mic(Some(CABLE_OUT), &list, Some(HEADSET)).as_deref(),
        Some(HEADSET)
    );
}

#[test]
fn with_the_cable_as_default_and_no_known_mic_the_first_real_input_is_captured() {
    let list = inputs(&[CABLE_OUT, USB, HEADSET]);
    assert_eq!(
        choose_real_mic(Some(CABLE_OUT), &list, None).as_deref(),
        Some(USB)
    );
    // A remembered mic that is unplugged now doesn't count.
    assert_eq!(
        choose_real_mic(Some(CABLE_OUT), &list, Some("Old Webcam Mic")).as_deref(),
        Some(USB)
    );
}

const TIDY_MIC: &str = "ez-soundboard mic (VB-Audio Virtual Cable)";

#[test]
fn the_tidied_cable_as_default_is_never_the_real_mic() {
    // Once the app makes the renamed cable the default (#62), the real mic stays real.
    let list = inputs(&[TIDY_MIC, USB, HEADSET]);
    assert_eq!(
        choose_real_mic(Some(TIDY_MIC), &list, Some(HEADSET)).as_deref(),
        Some(HEADSET)
    );
    assert_eq!(real_mic_to_capture(Some(TIDY_MIC.into())), None);
    // Shown without the driver's name, too.
    assert_eq!(real_mic_to_capture(Some(MIC_NAME.into())), None);
    let only = inputs(&[MIC_NAME]);
    assert_eq!(choose_real_mic(Some(MIC_NAME), &only, None), None);
}

#[test]
fn finds_the_cables_recording_end_to_make_default() {
    let endpoint = |id: &str, name: &str| Endpoint {
        id: id.into(),
        name: name.into(),
        hidden: false,
    };
    let list = [
        endpoint("speakers", "Speakers (Realtek(R) Audio)"),
        endpoint("feed", "ez-soundboard mic feed (VB-Audio Virtual Cable)"),
        endpoint("wave", "Microphone (Elgato Wave:3)"),
        endpoint("mic", TIDY_MIC),
    ];
    assert_eq!(cable_mic(&list), Some("mic"));
    let untidy = [
        endpoint("wave", "Microphone (Elgato Wave:3)"),
        endpoint("out", CABLE_OUT),
    ];
    assert_eq!(cable_mic(&untidy), Some("out"));
    assert_eq!(cable_mic(&list[..3]), None);
}

#[test]
fn with_only_the_cable_there_is_no_real_mic() {
    let list = inputs(&[CABLE_OUT]);
    assert_eq!(choose_real_mic(Some(CABLE_OUT), &list, Some(USB)), None);
    assert_eq!(choose_real_mic(None, &list, None), None);
}

#[test]
fn the_last_real_mic_is_remembered_across_runs() {
    let path = std::env::temp_dir().join(format!("ezsb-real-mic-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    assert_eq!(remembered_mic(&path), None);
    remember_mic(&path, HEADSET).unwrap();
    assert_eq!(remembered_mic(&path).as_deref(), Some(HEADSET));
}

// Tidying the cable (#63): its two ends get our names, its 16-channel end is hidden.

const CABLE_IN: &str = "CABLE Input (VB-Audio Virtual Cable)";
const CABLE_16: &str = "CABLE In 16ch (VB-Audio Virtual Cable)";
const OUR_MIC: &str = "ez-soundboard mic (VB-Audio Virtual Cable)";
const OUR_FEED: &str = "ez-soundboard mic feed (VB-Audio Virtual Cable)";

#[test]
fn the_ends_are_known_by_their_cable_names_and_by_ours() {
    assert_eq!(cable_end(CABLE_OUT), Some(CableEnd::Recording));
    assert_eq!(cable_end(OUR_MIC), Some(CableEnd::Recording));
    assert_eq!(cable_end(CABLE_IN), Some(CableEnd::Playback));
    assert_eq!(cable_end(OUR_FEED), Some(CableEnd::Playback));
    assert_eq!(cable_end(CABLE_16), Some(CableEnd::Extra));
    assert_eq!(cable_end(USB), None);
    // Our names on another driver's device aren't the cable.
    assert_eq!(cable_end("ez-soundboard mic"), None);
    assert_eq!(cable_end("Soundboard (VB-Audio Virtual Cable)"), None);
}

fn endpoint(id: &str, name: &str, hidden: bool) -> Endpoint {
    Endpoint {
        id: id.into(),
        name: name.into(),
        hidden,
    }
}

#[test]
fn a_fresh_cable_gets_both_ends_renamed_and_the_16ch_end_hidden() {
    let list = [
        endpoint("spk", "Speakers (Realtek(R) Audio)", false),
        endpoint("in", CABLE_IN, false),
        endpoint("16", CABLE_16, false),
        endpoint("out", CABLE_OUT, false),
        endpoint("usb", USB, false),
    ];
    assert_eq!(
        tidy_steps(&list),
        vec![
            TidyStep::Rename {
                id: "in".into(),
                to: FEED_NAME
            },
            TidyStep::Hide { id: "16".into() },
            TidyStep::Rename {
                id: "out".into(),
                to: MIC_NAME
            },
        ]
    );
    assert_eq!(MIC_NAME, "ez-soundboard mic");
    assert_eq!(FEED_NAME, "ez-soundboard mic feed");
}

#[test]
fn a_tidied_cable_needs_nothing() {
    let list = [
        endpoint("in", OUR_FEED, false),
        endpoint("16", CABLE_16, true),
        endpoint("out", OUR_MIC, false),
    ];
    assert_eq!(tidy_steps(&list), vec![]);
    assert_eq!(tidy_steps(&[]), vec![]);
}

#[test]
fn the_app_sees_an_untidy_cable_in_its_device_lists() {
    // The app's lists hold only active devices: a hidden 16ch end isn't in them.
    assert!(needs_tidy(&names(&[CABLE_IN, CABLE_16, CABLE_OUT, USB])));
    assert!(needs_tidy(&names(&[OUR_FEED, CABLE_16, OUR_MIC])));
    assert!(needs_tidy(&names(&[OUR_FEED, CABLE_OUT])));
    assert!(!needs_tidy(&names(&[OUR_FEED, OUR_MIC, USB])));
    assert!(!needs_tidy(&names(&[USB])));
}

#[test]
fn finds_the_tidied_cable_before_a_16ch_end_still_there() {
    let outputs = names(&["Speakers (Realtek(R) Audio)", CABLE_16, OUR_FEED]);
    assert_eq!(find_cable(&outputs).as_deref(), Some(OUR_FEED));
}

#[test]
fn never_captures_the_tidied_cable_as_the_real_mic() {
    assert_eq!(real_mic_to_capture(Some(OUR_MIC.into())), None);
    let list = inputs(&[OUR_MIC, USB]);
    assert_eq!(
        choose_real_mic(Some(OUR_MIC), &list, None).as_deref(),
        Some(USB)
    );
}

#[test]
fn the_cable_gets_the_mic_bus_with_the_real_mic_mixed_in() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    let rendered = out.render(BUFFER_FRAMES);
    assert!(peak(&rendered.mic) > 0.1);

    let mut feed = CableFeed::new(tap, MIC_RATE);
    // A mono real mic at the mic rate, a steady 0.25.
    feed.real_mic(MIC_RATE, 1).push(&vec![0.25; BUFFER_FRAMES]);
    let mut cable = vec![0.0; BUFFER_FRAMES * CHANNELS];
    feed.fill(&mut cable);
    for (c, m) in cable.iter().zip(&rendered.mic) {
        assert!((c - (m + 0.25)).abs() < 1e-6, "{c} != {m} + 0.25");
    }
}

#[test]
fn the_real_mic_alone_reaches_the_cable_when_no_sound_plays() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    out.render(BUFFER_FRAMES);
    let mut feed = CableFeed::new(tap, MIC_RATE);
    // Stereo at 44.1 kHz: converted to the mic rate on the way.
    let frames = 44_100 / 10;
    let real: Vec<f32> = (0..frames).flat_map(|_| [0.5, -0.5]).collect();
    feed.real_mic(44_100, 2).push(&real);
    let mut cable = vec![0.0; BUFFER_FRAMES * CHANNELS];
    feed.fill(&mut cable);
    let tail = &cable[cable.len() / 2..];
    assert!(
        tail.as_chunks::<2>()
            .0
            .iter()
            .all(|f| (f[0] - 0.5).abs() < 0.05 && (f[1] + 0.5).abs() < 0.05),
        "the voice comes through, left and right kept"
    );
}

#[test]
fn a_cable_at_another_rate_gets_the_mic_bus_converted() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    out.render(4 * BUFFER_FRAMES);
    let mut feed = CableFeed::new(tap, 44_100);
    let mut cable = vec![0.0; BUFFER_FRAMES * CHANNELS];
    feed.fill(&mut cable);
    assert!(peak(&cable) > 0.1, "the sound comes through");
    assert!(cable.iter().all(|s| s.abs() <= 1.0), "and stays in range");
}

#[test]
fn the_real_mic_is_muted_while_a_sound_plays_with_the_option_on() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.set_mute_voice(true);
    engine.play(&fixture("tone.wav")).unwrap();
    let rendered = out.render(BUFFER_FRAMES);
    let mut feed = CableFeed::new(tap, MIC_RATE);
    feed.real_mic(MIC_RATE, 1).push(&vec![0.25; BUFFER_FRAMES]);
    let mut cable = vec![0.0; BUFFER_FRAMES * CHANNELS];
    feed.fill(&mut cable);
    // After the 10 ms fade, only the sound is left.
    let ramp = (MIC_RATE / 100) as usize * CHANNELS;
    for (c, m) in cable[ramp..].iter().zip(&rendered.mic[ramp..]) {
        assert!((c - m).abs() < 1e-6, "{c} != {m}");
    }
}
