use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;

#[test]
fn about_screen_credits_soundux_and_says_not_affiliated() {
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), App::default());
    harness.get_by_label("About").click();
    harness.run();

    harness.get_by_label_contains("not affiliated with Soundux");
    for name in ["Soundux", "Curve", "D3SOX", "Weblate translators"] {
        harness.get_by_label(name);
    }
}

#[test]
fn window_starts_on_the_empty_board() {
    let harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), App::default());
    assert!(harness
        .query_by_label_contains("not affiliated with Soundux")
        .is_none());
    harness.get_by_label_contains("No sounds yet");
}
