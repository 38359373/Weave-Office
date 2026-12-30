//! Search the design view's rendered text, never the source markup. The layout already
//! maps every displayed character (including collapsed spaces) to its HTML text node.

use crate::dom::NodeId;
use crate::edit::Pos;
use crate::layout::{Item, Page, Target};
use crate::{RichApp, Selection};
use egui::{Key, Modifiers, Ui};
use std::collections::BTreeMap;
use std::ops::Range;

const LIMIT: usize = 100_000;

struct Span {
    node: NodeId,
    bytes: Range<usize>,
    characters: usize,
}

#[derive(Default)]
pub(crate) struct Find {
    pub(crate) open: bool,
    replace: bool,
    focus: bool,
    query: String,
    replacement: String,
    case: bool,
    hits: Vec<Vec<Span>>,
    current: usize,
    notice: String,
    select: bool,
    stale: bool,
}

impl Find {
    fn index(&mut self, page: &Page) {
        self.hits.clear();
        if self.query.is_empty() {
            return;
        }
        for item in &page.items {
            let Item::Text { galley, map, .. } = item else {
                continue;
            };
            if map.is_empty() {
                continue;
            }
            let text = galley.job.text.replace('\u{a0}', " ");
            let mut last_byte = 0;
            let mut last_char = 0;
            for hit in weave_text_editor::edit::find_all(&text, &self.query, self.case, false) {
                let start = last_char + text[last_byte..hit.start].chars().count();
                let end = start + text[hit.clone()].chars().count();
                last_byte = hit.end;
                last_char = end;
                let first = map.partition_point(|seg| seg.chars.end <= start);
                let mut spans = Vec::new();
                for seg in map[first..].iter().take_while(|seg| seg.chars.start < end) {
                    let Target::Text { node, bytes } = &seg.target else {
                        continue;
                    };
                    let a = start.saturating_sub(seg.chars.start);
                    let b = end.min(seg.chars.end) - seg.chars.start;
                    if let (Some(&from), Some(&to)) = (bytes.get(a), bytes.get(b))
                        && from < to
                    {
                        spans.push(Span {
                            node: *node,
                            bytes: from..to,
                            characters: b - a,
                        });
                    }
                }
                if !spans.is_empty() {
                    self.hits.push(spans);
                }
                if self.hits.len() > LIMIT {
                    return;
                }
            }
        }
    }

    fn selection(&self) -> Option<Selection> {
        let hit = self.hits.get(self.current)?;
        let (a, b) = (hit.first()?, hit.last()?);
        Some(Selection {
            anchor: Pos::new(a.node, a.bytes.start),
            focus: Pos::new(b.node, b.bytes.end),
        })
    }

    fn step(&mut self, forward: bool) {
        let count = self.hits.len();
        if count > 0 {
            self.current = (self.current + if forward { 1 } else { count - 1 }) % count;
            self.select = true;
            self.notice.clear();
        }
    }

    fn reset(&mut self) {
        self.current = 0;
        self.notice.clear();
        self.stale = true;
        self.select = true;
    }
}

impl RichApp {
    pub(crate) fn open_find(&mut self, replace: bool) {
        self.sync_document();
        if let (Some(doc), Some(sel)) = (&self.cache.doc, self.cache.selection)
            && !sel.is_empty()
            && (!self.find.open || Some(sel) != self.find.selection())
        {
            let text = crate::edit::range_text(doc, sel.anchor, sel.focus);
            if !text.is_empty() && text.len() <= 1024 && !text.contains(['\n', '\r']) {
                self.find.query = text;
            }
        }
        self.find.open = true;
        self.find.replace = replace;
        self.find.focus = true;
        self.cache.refocus = false;
        self.find.reset();
    }

    pub(crate) fn step_find(&mut self, forward: bool) {
        if !self.find.open {
            self.open_find(false);
        } else {
            self.find.step(forward);
        }
    }

    pub(crate) fn update_find(&mut self, relayout: bool) {
        if !self.find.open {
            return;
        }
        if (relayout || self.find.stale)
            && let Some((_, page)) = &self.cache.page
        {
            self.find.index(page);
            self.find.stale = false;
            if self.find.current >= self.find.hits.len() {
                self.find.current = 0;
            }
        }
        if std::mem::take(&mut self.find.select) {
            if let Some(sel) = self.find.selection() {
                self.cache.selection = Some(sel);
                self.cache.reveal = true;
            } else if let Some(sel) = self.cache.selection {
                self.cache.selection = Some(Selection::caret(sel.focus));
            }
        }
    }

    pub(crate) fn search_selection(&self) -> bool {
        self.find.open
            && self.find.selection().is_some()
            && self.find.selection() == self.cache.selection
    }

    fn replace_found(&mut self, all: bool) {
        if self.find.stale || self.cache.page.is_none() {
            return;
        }
        let Some(sel) = self.find.selection() else {
            return;
        };
        let count = if all { self.find.hits.len() } else { 1 };
        if all && count > LIMIT {
            self.find.notice = self.tr("匹配过多，请缩小查找范围").into();
            return;
        }
        // Keep surrounding tags, attributes and hidden descendants intact. A match can
        // cross several differently styled runs. Keep each run's share of the new text.
        let replacement = &self.find.replacement;
        let size = replacement
            .chars()
            .map(|c| match c {
                '&' => 5,
                '<' | '>' => 4,
                _ => c.len_utf8(),
            })
            .sum::<usize>();
        if size.saturating_mul(count).saturating_add(self.text().len())
            > weave_text_editor::file::MAX_BYTES
        {
            self.find.notice = self.tr("替换后的文档过大").into();
            return;
        }
        // Preserve an unchanged suffix when a replacement spans multiple styles,
        // e.g. <strong>Wed</strong> review -> <strong>Monday</strong> review.
        let suffix = self
            .find
            .query
            .chars()
            .rev()
            .zip(replacement.chars().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let new_len = replacement.chars().count();
        let start = if all { 0 } else { self.find.current };
        let mut edits: BTreeMap<NodeId, Vec<(Range<usize>, &str)>> = BTreeMap::new();
        for hit in &self.find.hits[start..start + count] {
            let mut remaining = replacement.as_str();
            let mut left: usize = hit.iter().map(|s| s.characters).sum();
            let mut written = 0usize;
            for (i, span) in hit.iter().enumerate() {
                left -= span.characters;
                let chars = if left <= suffix {
                    new_len - left
                } else {
                    (written + span.characters).min(new_len - suffix)
                };
                let n = if i + 1 == hit.len() {
                    remaining.len()
                } else {
                    remaining
                        .char_indices()
                        .nth(chars - written)
                        .map_or(remaining.len(), |(n, _)| n)
                };
                written = chars;
                let (part, rest) = remaining.split_at(n);
                edits
                    .entry(span.node)
                    .or_default()
                    .push((span.bytes.clone(), part));
                remaining = rest;
            }
        }
        let Some(doc) = self.cache.doc.as_mut() else {
            return;
        };
        // Construct each node once, so a long paragraph with many matches stays linear.
        let mut changes = Vec::new();
        for (node, mut parts) in edits {
            let Some(text) = doc.text(node) else { return };
            let mut next = String::new();
            let mut end = 0;
            parts.sort_by_key(|(range, _)| range.start);
            for (range, part) in parts {
                let Some(before) = text.get(end..range.start) else {
                    return;
                };
                next.push_str(before);
                next.push_str(part);
                end = range.end;
            }
            let Some(after) = text.get(end..) else { return };
            next.push_str(after);
            changes.push((node, next));
        }
        for (node, next) in changes {
            if let Some(text) = doc.text_mut(node) {
                *text = next;
            }
        }
        let text = doc.serialize();
        self.cache.selection = if all {
            None
        } else {
            Some(Selection::caret(sel.anchor))
        };
        self.commit(text, false);
        self.find.stale = true;
        self.find.select = !all;
        if all {
            self.find.current = 0;
            self.find.notice = self
                .tr("已替换 {count} 处")
                .replace("{count}", &count.to_string());
        } else {
            self.find.current += weave_text_editor::edit::find_all(
                &self.find.replacement,
                &self.find.query,
                self.find.case,
                false,
            )
            .len();
        }
    }
}

pub(crate) fn bar(app: &mut RichApp, ui: &mut Ui) {
    let (cmd, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
    let pressed = |m, k| ui.input_mut(|i| i.consume_key(m, k));
    if pressed(cmd | Modifiers::ALT, Key::F) || (!cfg!(target_os = "macos") && pressed(cmd, Key::H))
    {
        app.open_find(true);
    } else if pressed(cmd, Key::F) {
        app.open_find(false);
    } else if pressed(cmd | shift, Key::G) || pressed(shift, Key::F3) {
        app.step_find(false);
    } else if pressed(cmd, Key::G) || pressed(Modifiers::NONE, Key::F3) {
        app.step_find(true);
    }
    if !app.find.open {
        return;
    }
    let tr = |s| crate::i18n::tr(app.zh, s);
    let mut close = pressed(Modifiers::NONE, Key::Escape);
    let mut replace = None;
    let f = &mut app.find;
    let compact = ui.available_width() < 530.;
    let height = if f.replace { 63. } else { 35. } + if compact { 28. } else { 0. };
    egui::Panel::top("rich-search")
        .exact_size(height)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let width = (ui.available_width() - 300.).clamp(112., 280.);
                let mut query = egui::TextEdit::singleline(&mut f.query)
                    .hint_text(tr("查找"))
                    .desired_width(width)
                    .show(ui);
                let input = &query.response;
                if std::mem::take(&mut f.focus) {
                    input.request_focus();
                    use egui::text::{CCursor, CCursorRange};
                    query.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(f.query.chars().count()),
                    )));
                    query.state.store(ui.ctx(), input.id);
                }
                if input.changed()
                    | ui.toggle_value(&mut f.case, "Aa")
                        .on_hover_text(tr("区分大小写"))
                        .changed()
                {
                    f.reset();
                    ui.ctx().request_repaint();
                }
                let n = f.hits.len();
                if !f.query.is_empty() {
                    ui.weak(if n == 0 {
                        tr("无结果").into()
                    } else if n > LIMIT {
                        format!("{} / {LIMIT}+", f.current + 1)
                    } else {
                        format!("{} / {n}", f.current + 1)
                    });
                }
                let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter {
                    input.request_focus();
                }
                for (forward, text) in [(false, "上一处"), (true, "下一处")] {
                    if ui.add_enabled(n > 0, egui::Button::new(tr(text))).clicked()
                        || (enter && ui.input(|i| i.modifiers.shift) != forward)
                    {
                        f.step(forward);
                    }
                }
                ui.toggle_value(&mut f.replace, tr("替换"));
                if ui.button("×").on_hover_text(tr("关闭")).clicked() {
                    close = true;
                }
            });
            if f.replace {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 300.).clamp(86., 280.);
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut f.replacement)
                            .hint_text(tr("替换为"))
                            .desired_width(width),
                    );
                    let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if enter {
                        input.request_focus();
                    }
                    if enter
                        || ui
                            .add_enabled(!f.hits.is_empty(), egui::Button::new(tr("替换当前")))
                            .clicked()
                    {
                        replace = Some(false);
                    }
                    if ui
                        .add_enabled(!f.hits.is_empty(), egui::Button::new(tr("全部替换")))
                        .clicked()
                    {
                        replace = Some(true);
                    }
                    if !f.notice.is_empty() {
                        ui.weak(&f.notice);
                    }
                });
            }
        });
    if close {
        f.open = false;
        f.hits.clear();
        app.cache.refocus = true;
    } else if let Some(all) = replace {
        app.replace_found(all);
        ui.ctx().request_repaint();
    }
}
