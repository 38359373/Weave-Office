use super::{Dialog, SlideApp, Ui, Value, check, field, json, vec2};
use crate::localization::{enabled, tr};

/// Home › Find / Replace: step through matches (slide text, table cells, notes) or replace them.
pub(super) fn find_dialog(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog) -> bool {
    let replace_mode = d.get("replace", "0") == "1";
    let zh = enabled(ui.ctx());
    // "Find what:" has the keyboard when the dialog opens, so Ctrl+F and typing finds (#951).
    let mut what = d.get("text", "");
    let changed = ui
        .horizontal(|ui| {
            let label = ui.add_sized(vec2(120.0, 20.0), egui::Label::new(tr(ui.ctx(), "Find what:")));
            let r = ui.add(egui::TextEdit::singleline(&mut what).desired_width(180.0)).labelled_by(label.id);
            // Enter finds the next match and leaves the keyboard here, so the search can be changed.
            if !d.fields.contains_key("focused") || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                r.request_focus();
                d.fields.insert("focused".into(), "1".into());
            }
            r.changed()
        })
        .inner;
    d.fields.insert("text".into(), what);
    if replace_mode {
        field(ui, d, "Replace with:", "with", "");
    }
    let prior = (d.get("matchCase", "0") == "1", d.get("wholeWords", "0") == "1");
    let case = check(ui, d, "Match case", "matchCase", false);
    let whole = check(ui, d, "Find whole words only", "wholeWords", false);
    // A previous hit can still share its start offset with the new search.
    // Never use that old location as permission to replace a different word.
    if changed || prior != (case, whole) {
        d.fields.remove("cur");
        d.fields.remove("next");
        d.fields.remove("status");
    }
    let text = d.get("text", "");
    let q = json!({"text": text, "matchCase": case, "wholeWords": whole});
    let mut close = false;
    let mut find_next = false;
    let mut previous = false;
    let mut replaced = false;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let has = !text.is_empty();
        let next = ui.add_enabled(has, egui::Button::new(tr(ui.ctx(), "Find Next"))).on_hover_text(tr(ui.ctx(), "Find previous with Shift+Enter"));
        let enter = has && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if next.clicked() || enter {
            previous = enter && ui.input(|i| i.modifiers.shift);
            find_next = true;
        }
        if replace_mode {
            if ui.add_enabled(has, egui::Button::new(tr(ui.ctx(), "Replace"))).clicked() {
                let cur: Option<Value> = serde_json::from_str(&d.get("cur", "")).ok();
                if let Some(at) = cur {
                    let mut p = q.clone();
                    p["with"] = json!(d.get("with", ""));
                    p["at"] = at;
                    if app.session.execute("text.replace", &p).is_ok() {
                        replaced = true;
                        let n = d.get("next", "1").parse::<usize>().unwrap_or(1);
                        d.fields.insert("next".into(), n.saturating_sub(1).to_string());
                    }
                }
                find_next = true;
            }
            if ui.add_enabled(has, egui::Button::new(tr(ui.ctx(), "Replace All"))).clicked() {
                let mut p = q.clone();
                p["with"] = json!(d.get("with", ""));
                let msg = match app.session.execute("text.replace", &p) {
                    Ok(v) => {
                        let count = v.get("replaced").and_then(Value::as_u64).unwrap_or(0);
                        if zh { format!("已替换 {count} 处。") } else { format!("Replaced {count} occurrence(s).") }
                    }
                    Err(_) => no_match(zh, &text),
                };
                d.fields.insert("status".into(), msg);
                d.fields.remove("cur");
                d.fields.remove("next");
            }
        } else if ui.button(tr(ui.ctx(), "Replace…")).clicked() {
            d.fields.insert("replace".into(), "1".into());
        }
        if ui.button(tr(ui.ctx(), "Close")).clicked() {
            close = true;
        }
    });
    if find_next {
        let status = step(app, d, &q, previous, replaced, zh);
        d.fields.insert("status".into(), status);
    }
    // Keep the action row stationary as the match count changes.
    ui.add_space(4.0);
    ui.add(egui::Label::new(d.fields.get("status").map_or("", String::as_str)).truncate());
    close
}

fn no_match(zh: bool, text: &str) -> String {
    if zh { format!("未找到“{text}”。") } else { format!("DeckCraft can't find “{text}”.") }
}

fn step(app: &mut SlideApp, d: &mut Dialog, q: &Value, previous: bool, replaced: bool, zh: bool) -> String {
    let result = app.session.execute("text.find", q).unwrap_or_default();
    let Some(list) = result.as_array().filter(|list| !list.is_empty()) else {
        d.fields.remove("cur");
        d.fields.remove("next");
        if replaced {
            return if zh { "已替换 1 处，没有其他匹配项。" } else { "Replaced 1 occurrence. No more matches." }.into();
        }
        return no_match(zh, q["text"].as_str().unwrap_or_default());
    };
    let next = d.fields.get("next").and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
    let n = if previous { next.checked_sub(2).unwrap_or(list.len() - 1) } else { next } % list.len();
    let m = &list[n];
    let _ = app.run("slide.go", json!({"index": m.get("slide").cloned().unwrap_or_default()}));
    if let Some(id) = m.get("shape").filter(|v| !v.is_null()) {
        let _ = app.run("edit.select", json!({"ids": [id]}));
    }
    d.fields.insert("cur".into(), m.to_string());
    d.fields.insert("next".into(), (n + 1).to_string());
    let slide = m.get("slide").and_then(Value::as_u64).unwrap_or(0) + 1;
    let notes = m.get("shape").is_some_and(Value::is_null);
    if zh {
        format!("第 {} 处，共 {} 处 · 第 {slide} 张{}", n + 1, list.len(), if notes { "（备注）" } else { "" })
    } else {
        format!("Match {} of {} on slide {slide}{}.", n + 1, list.len(), if notes { " (notes)" } else { "" })
    }
}
