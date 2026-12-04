use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-mic-state-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_state_file_sits_next_to_the_config() {
    assert_eq!(
        state_path(Path::new("/home/me/.config/ez-soundboard/config.toml")),
        PathBuf::from("/home/me/.config/ez-soundboard/mic-state.toml")
    );
    assert_eq!(
        state_path(Path::new("/tmp/test/other.toml")),
        PathBuf::from("/tmp/test/mic-state.toml")
    );
}

#[test]
fn a_missing_file_means_nothing_was_changed() {
    let dir = temp_dir("missing");
    assert_eq!(read(&dir.join("mic-state.toml")), Ok(None));
}

#[test]
fn what_is_written_reads_back() {
    let dir = temp_dir("round-trip");
    let path = dir.join("mic-state.toml");
    for state in [
        MicState {
            previous: Some("alsa_input.usb-Blue_Yeti-00.analog-stereo".into()),
            ..MicState::default()
        },
        MicState {
            previous: None,
            ..MicState::default()
        },
        MicState {
            previous: Some("a \"quoted\" \\ name".into()),
            ..MicState::default()
        },
        // Windows: one default per role, by endpoint id.
        MicState {
            previous: Some("{0.0.1.00000000}.{console}".into()),
            multimedia: Some("{0.0.1.00000000}.{multimedia}".into()),
            communications: None,
        },
    ] {
        write(&path, &state).unwrap();
        assert_eq!(read(&path), Ok(Some(state)));
    }
    // Written over in one step: no temp file is left beside it.
    assert!(!dir.join("mic-state.toml.tmp").exists());
}

#[test]
fn a_corrupt_file_is_an_error_not_a_state() {
    let dir = temp_dir("corrupt");
    let path = dir.join("mic-state.toml");
    for text in [
        "",
        "garbage {",
        "previous = \"x\"\n",
        "version = 2\nprevious = \"x\"\n",
    ] {
        std::fs::write(&path, text).unwrap();
        assert!(read(&path).is_err(), "{text:?} read as a state");
    }
}

#[test]
fn removing_takes_the_file_away_and_a_missing_one_is_fine() {
    let dir = temp_dir("remove");
    let path = dir.join("mic-state.toml");
    write(
        &path,
        &MicState {
            previous: None,
            ..MicState::default()
        },
    )
    .unwrap();
    remove(&path).unwrap();
    assert_eq!(read(&path), Ok(None));
    remove(&path).unwrap();
}

#[test]
fn a_crash_mid_write_leaves_the_old_state() {
    let dir = temp_dir("crash");
    let path = dir.join("mic-state.toml");
    let old = MicState {
        previous: Some("old-mic".into()),
        ..MicState::default()
    };
    write(&path, &old).unwrap();
    // A write that got as far as its temp file and no further.
    std::fs::write(dir.join("mic-state.toml.tmp"), "version = 1\nprev").unwrap();
    assert_eq!(read(&path), Ok(Some(old)));
}
