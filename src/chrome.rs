//! Shared, UI-only file menu and quick access controls for hosted editors.

use crate::icons::{self, Icon};
use crate::language::tr;
use crate::output::CopyFormat;
use eframe::egui;
use serde_json::Value;
use std::path::PathBuf;

pub type Command = (String, Value);

/// Keep the menu and toolbar hints consistent with the platform's command key.
pub(crate) fn shortcut(ctx: &egui::Context, command: &str) -> String {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let render = |modifiers, key| ctx.format_shortcut(&KeyboardShortcut::new(modifiers, key));
    let cmd = Modifiers::COMMAND;
    match command {
        "file.new" => render(cmd, Key::N),
        "file.open" => render(cmd, Key::O),
        "file.save" => render(cmd, Key::S),
        "file.save_as" => format!("{} / F12", render(cmd | Modifiers::SHIFT, Key::S)),
        "file.print" => render(cmd, Key::P),
        "file.close" => format!("{} / {}", render(cmd, Key::W), render(cmd, Key::F4)),
        "file.options" => render(cmd, Key::Comma),
        "app.quit" if ctx.os().is_mac() => render(cmd, Key::Q),
        "app.quit" => render(Modifiers::ALT, Key::F4),
        "edit.undo" => render(cmd, Key::Z),
        "edit.redo" => render(cmd | Modifiers::SHIFT, Key::Z),
        _ => String::new(),
    }
}

pub(crate) fn pane_shortcut(ctx: &egui::Context, key: egui::Key) -> String {
    ctx.format_shortcut(&egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
        key,
    ))
}

/// The host refreshes this before painting the active editor's header prefix. The editor's
/// modal keeps running; these controls must not start a competing document operation.
pub(crate) fn set_host_navigation_blocked(ctx: &egui::Context, blocked: bool) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::unique("weave-host-navigation-blocked"), blocked)
    });
}

/// The host owns history. Editors draw the same menu inside their own UI context.
pub(crate) fn set_recent(ctx: &egui::Context, recent: &[PathBuf]) {
    ctx.data_mut(|data| {
        let paths = data.get_temp_mut_or_default::<Vec<PathBuf>>(egui::Id::unique("weave-recent"));
        if paths != recent {
            paths.clear();
            paths.extend_from_slice(recent);
        }
    });
}

/// Draw the compact controls before an editor's ribbon tabs.
pub fn toolbar(ui: &mut egui::Ui, can_undo: bool, can_redo: bool) -> Vec<Command> {
    draw_toolbar(ui, true, can_undo, can_redo, ExportMenu::default())
}

/// Draw the same controls on the start page, with document actions unavailable.
pub fn toolbar_for_home(ui: &mut egui::Ui) -> Vec<Command> {
    draw_toolbar(ui, false, false, false, ExportMenu::default())
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ExportMenu {
    pub quick: &'static [(CopyFormat, &'static str)],
    pub paged: bool,
    pub formats: &'static [CopyFormat],
}

pub(crate) fn draw_toolbar(
    ui: &mut egui::Ui,
    has_document: bool,
    can_undo: bool,
    can_redo: bool,
    exports: ExportMenu,
) -> Vec<Command> {
    let navigation_enabled = !ui.ctx().data(|data| {
        data.get_temp::<bool>(egui::Id::unique("weave-host-navigation-blocked"))
            .unwrap_or(false)
    });
    ui.visuals_mut().button_frame = false;
    let mut commands = Vec::new();
    ui.menu_button(tr("文件"), |ui| {
        menu_item(ui, &mut commands, "新建", "file.new", true);
        menu_item(ui, &mut commands, "打开", "file.open", true);
        let recent = ui
            .ctx()
            .data(|data| data.get_temp::<Vec<PathBuf>>(egui::Id::unique("weave-recent")))
            .unwrap_or_default();
        if !recent.is_empty() {
            ui.add_enabled_ui(navigation_enabled, |ui| {
                ui.menu_button(tr("最近文件"), |ui| {
                    ui.set_max_width(360.0);
                    egui::ScrollArea::vertical()
                        .max_height(ui.ctx().content_rect().height() * 0.6)
                        .show(ui, |ui| {
                            for path in &recent {
                                let name = path.file_name().unwrap_or_default().to_string_lossy();
                                let label = if recent
                                    .iter()
                                    .any(|p| p != path && p.file_name() == path.file_name())
                                {
                                    format!(
                                        "{}  ·  {}",
                                        name,
                                        path.parent().unwrap_or(path).display()
                                    )
                                } else {
                                    name.into_owned()
                                };
                                if ui
                                    .add(egui::Button::new(label).truncate())
                                    .on_hover_text(path.display().to_string())
                                    .clicked()
                                {
                                    commands.push((
                                        "file.open_recent".into(),
                                        serde_json::json!({"path": path}),
                                    ));
                                    ui.close();
                                }
                            }
                        });
                });
            });
        }
        ui.separator();
        menu_item(ui, &mut commands, "保存", "file.save", has_document);
        menu_item(ui, &mut commands, "另存为", "file.save_as", has_document);
        menu_item(
            ui,
            &mut commands,
            "导出 PDF",
            "file.exportPdf",
            has_document,
        );
        if exports.paged {
            menu_item(
                ui,
                &mut commands,
                "导出长图…",
                "weave.export_long",
                has_document,
            );
            menu_item(
                ui,
                &mut commands,
                "逐页导出…",
                "weave.export_pages",
                has_document,
            );
        }
        if !exports.formats.is_empty() {
            ui.menu_button(tr("导出为其他格式"), |ui| {
                for format in exports.formats {
                    if ui
                        .button(if *format == CopyFormat::Html {
                            "HTML (.html)"
                        } else {
                            format.title()
                        })
                        .clicked()
                    {
                        commands.push((
                            "weave.export_format".into(),
                            serde_json::json!({"format":format.extension()}),
                        ));
                        ui.close();
                    }
                }
            });
        }
        for (format, command) in exports.quick {
            menu_item(ui, &mut commands, format.title(), command, has_document);
        }
        menu_item(ui, &mut commands, "打印", "file.print", has_document);
        ui.separator();
        menu_item(ui, &mut commands, "关闭", "file.close", has_document);
        menu_item(ui, &mut commands, "设置", "file.options", true);
        menu_item(ui, &mut commands, "关于", "app.about", true);
        ui.separator();
        menu_item(ui, &mut commands, "退出", "app.quit", true);
    });

    for (icon, label, command, enabled) in [
        (Icon::OpenFolder, "打开", "file.open", true),
        (Icon::Save, "保存", "file.save", has_document),
        (Icon::Print, "打印", "file.print", has_document),
        (Icon::Undo, "撤销", "edit.undo", has_document && can_undo),
        (Icon::Redo, "重做", "edit.redo", has_document && can_redo),
    ] {
        if ui
            .add_enabled_ui(enabled && navigation_enabled, |ui| {
                let hint = format!("{} ({})", tr(label), shortcut(ui.ctx(), command));
                icons::icon_button(ui, icon, &hint, 28.0)
            })
            .inner
            .clicked()
        {
            commands.push((command.into(), Value::Null));
        }
    }
    commands
}

fn menu_item(
    ui: &mut egui::Ui,
    commands: &mut Vec<Command>,
    label: &str,
    command: &str,
    enabled: bool,
) {
    let navigation_enabled = command == "app.quit"
        || !ui.ctx().data(|data| {
            data.get_temp::<bool>(egui::Id::unique("weave-host-navigation-blocked"))
                .unwrap_or(false)
        });
    let label = tr(label);
    let icon = match command {
        "file.new" => Icon::New,
        "file.open" => Icon::OpenFolder,
        "file.save" => Icon::Save,
        "file.save_as" | "file.saveTemplate" | "file.exportCsv" | "file.exportHtml"
        | "file.exportPng" => Icon::SaveAs,
        "file.exportPdf" => Icon::ExportPdf,
        "file.print" => Icon::Print,
        "file.close" | "app.quit" => Icon::Close,
        "file.options" => Icon::Settings,
        _ => Icon::More,
    };
    let clicked = ui
        .add_enabled_ui(enabled && navigation_enabled, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(220.0, 28.0), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
            });
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, 3, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            let color = ui.style().interact(&response).fg_stroke.color;
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 16.0, rect.center().y),
                    egui::vec2(18.0, 18.0),
                ),
                icon,
                color,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 34.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.0),
                color,
            );
            ui.painter().text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                shortcut(ui.ctx(), command),
                egui::FontId::proportional(11.0),
                ui.visuals().weak_text_color(),
            );
            response.clicked()
        })
        .inner;
    if clicked {
        commands.push((command.into(), Value::Null));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_hints_match_control_and_alt_shortcuts() {
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Windows);
        assert_eq!(shortcut(&ctx, "file.save"), "Ctrl+S");
        assert_eq!(shortcut(&ctx, "file.close"), "Ctrl+W / Ctrl+F4");
        assert_eq!(shortcut(&ctx, "app.quit"), "Alt+F4");
        let split = pane_shortcut(&ctx, egui::Key::ArrowDown);
        assert!(split.contains("Ctrl") && split.contains("Alt"));
        assert!(!split.contains('⌘'));
    }
}
