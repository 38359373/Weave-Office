//! Home › Find (Ctrl+F): "Find what:" has the keyboard as soon as the dialog opens (#951).

use deckcraft_engine::Session;
use egui_kittest::Harness;
use serde_json::json;

use crate::{Services, SlideApp};

fn find_harness(text: &str, hosted: bool) -> Harness<'static, SlideApp> {
    let mut s = Session::with_new();
    s.execute("slide.new", &json!({"layout": "blank"})).unwrap();
    s.execute("insert.textBox", &json!({"rect": [40, 40, 400, 80], "text": text})).unwrap();
    s.execute("text.exit", &json!({})).unwrap();
    s.doc_mut().unwrap().selection.shapes.clear();
    let mut app = SlideApp::new(s, Services::default());
    if hosted {
        app.enable_hosted();
        app.set_hosted_language("zh-CN");
    }
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_step_dt(1.0 / 60.0).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    h
}

#[test]
fn ctrl_f_puts_the_caret_in_find_what() {
    let mut h = find_harness("Hello there", false);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.run_steps(3);
    assert_eq!(h.state().dialog.as_ref().map(|d| d.id.as_str()), Some("find"));
    // Typing right away goes into the field, without clicking it first.
    h.event(egui::Event::Text("there".into()));
    h.run_steps(3);
    let typed = h.state().dialog.as_ref().and_then(|d| d.fields.get("text").cloned());
    assert_eq!(typed.as_deref(), Some("there"));
    // Enter finds it.
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let status = h.state().dialog.as_ref().and_then(|d| d.fields.get("status").cloned());
    assert!(status.as_deref().is_some_and(|m| m.starts_with("Match 1 of 1")), "Enter didn't find the text: {status:?}");
    // The keyboard stays in the field afterwards: more typing adds to it.
    h.event(egui::Event::Text("!".into()));
    h.run_steps(3);
    let typed = h.state().dialog.as_ref().and_then(|d| d.fields.get("text").cloned());
    assert_eq!(typed.as_deref(), Some("there!"));
    assert!(!h.state().dialog.as_ref().unwrap().fields.contains_key("cur"));
}

#[test]
fn hosted_search_wraps_backwards_and_edits_invalidate_the_replace_target() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness("Offer Offer Offer", true);
    h.state_mut().run("app.replace", json!({})).unwrap();
    h.run_steps(4);
    h.event(egui::Event::Text("Off".into()));
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.as_ref().unwrap().fields["status"].starts_with("第 3 处，共 3 处"));
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.as_ref().unwrap().fields["status"].starts_with("第 1 处，共 3 处"));
    h.event(egui::Event::Text("er".into()));
    h.run_steps(2);
    let fields = &h.state().dialog.as_ref().unwrap().fields;
    assert_eq!(fields["text"], "Offer");
    assert!(!fields.contains_key("cur") && !fields.contains_key("next") && !fields.contains_key("status"));
    h.get_by_role_and_label(Role::TextInput, "替换为").click();
    h.run_steps(2);
    h.event(egui::Event::Text("Quote".into()));
    h.run_steps(3);
    // The first click on a new query only locates it, even at the same offset.
    for remaining in [3, 2] {
        h.query_all_by_role_and_label(Role::Button, "替换").last().unwrap().click();
        h.run_steps(3);
        let hits = h.state_mut().session.execute("text.find", &json!({"text":"Offer"})).unwrap();
        assert_eq!(hits.as_array().unwrap().len(), remaining);
    }
    h.get_by_role_and_label(Role::Button, "全部替换").click();
    h.run_steps(3);
    assert_eq!(h.state().dialog.as_ref().unwrap().fields["status"], "已替换 2 处。");
    let hits = h.state_mut().session.execute("text.find", &json!({"text":"Quote"})).unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 3);
}
