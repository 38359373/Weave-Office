//! Read-only export and print snapshots for the hosted editors.
//!
//! The host owns destination selection and writing. Preparing bytes does not
//! change the editor's path or acknowledge any unsaved changes.

use crate::editor::Editor;
use serde_json::json;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyFormat {
    Pdf,
    Csv,
    Html,
    Png,
    Potx,
    Docx,
    Xlsx,
    Pptx,
    Text,
    Markdown,
    Rtf,
    Odt,
    Ppsx,
    Tsv,
}

impl CopyFormat {
    pub fn from_export_extension(ext: &str) -> Option<Self> {
        Some(match ext {
            "html" | "htm" => Self::Html,
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "pptx" => Self::Pptx,
            "txt" => Self::Text,
            "md" => Self::Markdown,
            "rtf" => Self::Rtf,
            "odt" => Self::Odt,
            "ppsx" => Self::Ppsx,
            "tsv" => Self::Tsv,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Csv => "csv",
            Self::Html => "html",
            Self::Png => "png",
            Self::Potx => "potx",
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Rtf => "rtf",
            Self::Odt => "odt",
            Self::Ppsx => "ppsx",
            Self::Tsv => "tsv",
        }
    }

    pub fn title(self) -> &'static str {
        crate::language::tr(match self {
            Self::Pdf => "导出 PDF 副本",
            Self::Csv => "导出当前表为 CSV",
            Self::Html => "导出当前表为 HTML",
            Self::Png => "导出当前幻灯片为 PNG",
            Self::Potx => "保存为演示模板",
            Self::Docx => "Word (.docx)",
            Self::Xlsx => "Excel (.xlsx)",
            Self::Pptx => "PowerPoint (.pptx)",
            Self::Text => "纯文本 (.txt)",
            Self::Markdown => "Markdown (.md)",
            Self::Rtf => "RTF (.rtf)",
            Self::Odt => "OpenDocument (.odt)",
            Self::Ppsx => "幻灯片放映 (.ppsx)",
            Self::Tsv => "制表符分隔文本 (.tsv)",
        })
    }

    pub fn accepts(self, path: &std::path::Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case(self.extension())
                    || (self == Self::Html && ext.eq_ignore_ascii_case("htm"))
            })
    }
}

pub fn copy_bytes(editor: &mut Editor, format: CopyFormat) -> Result<Vec<u8>, String> {
    if format == CopyFormat::Pdf {
        return pdf_bytes(editor, PdfPurpose::Export);
    }
    editor.flush()?;
    match (editor, format) {
        (Editor::Sheet(app), CopyFormat::Csv | CopyFormat::Html | CopyFormat::Tsv) => {
            let active = app.session.active().ok_or("没有打开的表格")?;
            gridcraft_engine::io::save_bytes(&active.wb, &format!("sheet.{}", format.extension()))
                .map_err(|error| error.to_string())
        }
        (Editor::Pdf(app), format) => {
            let (_, id) = app.active_ids().ok_or("没有打开的 PDF")?;
            let doc = app.session.get(id).ok_or("没有打开的 PDF")?;
            weave_pdf_backend::converted_copy(doc, format.extension())
                .map_err(|error| crate::language::tr(&error).to_owned())
        }
        (
            Editor::Word(app),
            CopyFormat::Text
            | CopyFormat::Markdown
            | CopyFormat::Html
            | CopyFormat::Rtf
            | CopyFormat::Odt,
        ) => wordcraft_engine::io::save_bytes(
            &format!("document.{}", format.extension()),
            &app.session.doc,
        ),
        (
            Editor::Rich(app),
            CopyFormat::Docx | CopyFormat::Text | CopyFormat::Markdown | CopyFormat::Rtf,
        ) => {
            let doc = wordcraft_engine::io::import_html(
                app.text(),
                app.path().and_then(std::path::Path::parent),
                &Default::default(),
            );
            wordcraft_engine::io::save_bytes(&format!("document.{}", format.extension()), &doc)
        }
        (Editor::TextFile(app), CopyFormat::Docx | CopyFormat::Html | CopyFormat::Rtf) => {
            let name = if app.kind == weave_text_editor::Kind::Markdown {
                "note.md"
            } else {
                "note.txt"
            };
            let doc = wordcraft_engine::io::open_bytes(name, app.text().as_bytes())?;
            wordcraft_engine::io::save_bytes(&format!("document.{}", format.extension()), &doc)
        }
        (
            Editor::Slides(app),
            CopyFormat::Potx | CopyFormat::Ppsx | CopyFormat::Text | CopyFormat::Rtf,
        ) => {
            let active = app.session.active().ok_or("没有打开的演示文稿")?;
            deckcraft_engine::cmd::file::save_bytes(&active.doc, format.extension())
                .map_err(|error| error.to_string())
        }
        (Editor::Slides(app), CopyFormat::Png) => {
            let active = app.session.active().ok_or("没有打开的演示文稿")?;
            let slide = active.selection.slide;
            if slide >= active.doc.slides.len() {
                return Err(crate::language::tr("请选择要导出的幻灯片").into());
            }
            let (bytes, _, _) =
                deckcraft_engine::cmd::file::render_png(&active.doc, slide, 1.0, false);
            if bytes.is_empty() {
                return Err(crate::language::tr("无法生成幻灯片图片").into());
            }
            Ok(bytes)
        }
        _ => Err(crate::language::tr("此文件不支持所选导出格式").into()),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfPurpose {
    Export,
    Print,
}

pub fn pdf_bytes(editor: &mut Editor, purpose: PdfPurpose) -> Result<Vec<u8>, String> {
    // Flush transient edits first, including the PDF comment composer guard.
    editor.flush()?;
    match editor {
        // Text files print through the document engine: its Markdown and plain-text
        // import lays them out as pages.
        Editor::TextFile(app) => {
            let name = match app.kind {
                weave_text_editor::Kind::Markdown => "document.md",
                weave_text_editor::Kind::PlainText => "document.txt",
            };
            let document = wordcraft_engine::io::open_bytes(name, app.text().as_bytes())?;
            let session = wordcraft_engine::Session::new(document);
            let (bytes, _) = match purpose {
                PdfPurpose::Export => session.print_pdf(&json!({})),
                PdfPurpose::Print => session.print_job_pdf(&json!({})),
            }
            .map_err(|error| error.to_string())?;
            Ok(bytes)
        }
        // Rich text prints through the document engine's HTML import.
        Editor::Rich(app) => {
            let document = wordcraft_engine::io::import_html(
                app.text(),
                app.path().and_then(std::path::Path::parent),
                &Default::default(),
            );
            let session = wordcraft_engine::Session::new(document);
            let (bytes, _) = match purpose {
                PdfPurpose::Export => session.print_pdf(&json!({})),
                PdfPurpose::Print => session.print_job_pdf(&json!({})),
            }
            .map_err(|error| error.to_string())?;
            Ok(bytes)
        }
        Editor::Word(app) => {
            let (bytes, _) = match purpose {
                PdfPurpose::Export => app.session.print_pdf(&json!({})),
                PdfPurpose::Print => app.session.print_job_pdf(&json!({})),
            }
            .map_err(|error| error.to_string())?;
            Ok(bytes)
        }
        Editor::Sheet(app) => {
            let command = match purpose {
                PdfPurpose::Export => "file.exportPdf",
                PdfPurpose::Print => "file.print",
            };
            let result = app
                .session
                .execute(command, json!({}))
                .map_err(|error| error.to_string())?;
            let encoded = result
                .get("base64")
                .and_then(serde_json::Value::as_str)
                .ok_or("表格引擎没有返回 PDF 数据")?;
            gridcraft_engine::io::base64_decode(encoded)
                .ok_or_else(|| "表格引擎返回了无效的 PDF 数据".into())
        }
        Editor::Slides(app) => {
            let active = app.session.active().ok_or("没有打开的演示文稿")?;
            deckcraft_engine::cmd::file::pdf_bytes(&active.doc, &json!({}))
                .map_err(|error| error.to_string())
        }
        Editor::Pdf(app) => {
            let (_, id) = app.active_ids().ok_or("没有打开的 PDF")?;
            match purpose {
                PdfPurpose::Export => {
                    let bytes = app
                        .session
                        .save_bytes(id)
                        .map_err(|error| error.to_string())?;
                    app.session
                        .check_save(id, &bytes)
                        .map_err(|error| error.to_string())?;
                    Ok(bytes.as_ref().clone())
                }
                PdfPurpose::Print => {
                    let count = app
                        .session
                        .get(id)
                        .ok_or("没有打开的 PDF")?
                        .info
                        .pages
                        .len();
                    if count == 0 {
                        return Err("PDF 没有可打印的页面".into());
                    }
                    let settings = pdfcraft_engine::print::Settings {
                        pages: (0..count).collect(),
                        ..Default::default()
                    };
                    app.session
                        .print_pdf(id, &settings)
                        .map_err(|error| error.to_string())
                }
            }
        }
    }
}
