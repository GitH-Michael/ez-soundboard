//! The packaging files the .deb and Flatpak ship stay readable by their tools.

use std::path::Path;

/// The AppStream metainfo is well-formed XML (a missing space between two attributes
/// once broke it unnoticed, #72).
#[test]
fn metainfo_is_well_formed_xml() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("packaging/io.github.ez_soundboard.EzSoundboard.metainfo.xml");
    let file = std::fs::File::open(&path).expect("metainfo file");
    let mut releases = 0;
    for event in xml::reader::EventReader::new(std::io::BufReader::new(file)) {
        match event {
            Ok(xml::reader::XmlEvent::StartElement { name, .. })
                if name.local_name == "release" =>
            {
                releases += 1
            }
            Ok(_) => {}
            Err(e) => panic!("{} is not well-formed XML: {e}", path.display()),
        }
    }
    assert!(releases > 0, "no <release> entry in the metainfo");
}
