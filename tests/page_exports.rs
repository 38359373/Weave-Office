//! Exercise the real snapshots, display orientations, encoders, native file policy and re-open.
use pdfcraft_engine::{Edit, Session, export::ImageFormat};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};
use weave_office::{
    editor::Editor,
    host::Host,
    output::CopyFormat,
    page_export::{ColorMode, Mode, Plan, Progress, Snapshot, page_range},
};
use weave_workspace::{DocumentKind, TabId};

fn source(folder: &Path) -> (Host, TabId) {
    let bytes = Session::new().create_blank(220., 320., 3).unwrap();
    let path = folder.join("原始文件.pdf");
    fs::write(&path, bytes.as_ref()).unwrap();
    let mut host = Host::default();
    let id = host.open(&path).unwrap();
    let Editor::Pdf(app) = &mut host.documents.get_mut(&id).unwrap().editor else {
        unreachable!()
    };
    assert!(app.apply_edit(Edit::RotatePages {
        pages: vec![1],
        degrees: 90
    }));
    assert!(app.apply_edit(pdfcraft_ui_egui::fill_sign::typed(
        0,
        [20., 200.],
        "Weave 复核",
        14.,
        0,
        "Test"
    )));
    (host, id)
}

fn plan(mode: Mode, format: ImageFormat, pages: Vec<usize>) -> Plan {
    Plan {
        mode,
        format,
        pages,
        dpi: 72,
        gap: 12,
        color: ColorMode::Color,
    }
}
fn export(host: &Host, doc: &Snapshot, plan: &Plan, dest: &Path, stem: &str) {
    let progress = Progress::default();
    let staged = doc.prepare(plan, dest, stem, &progress).unwrap();
    assert_eq!(progress.completed(), plan.pages.len());
    host.publish_pages(staged).unwrap();
}
#[test]
fn page_selection_handles_punctuation_duplicates_and_bad_ranges() {
    assert_eq!(page_range("3，1-2, 2、5", 5).unwrap(), [0, 1, 2, 4]);
    for bad in [
        "",
        "4-1",
        "1–4,",
        "0",
        "1,6",
        "1-9999999999999999999",
        "2 - -4",
    ] {
        assert!(page_range(bad, 5).is_err(), "{bad}");
    }
}
#[test]
fn mixed_orientation_long_images_include_annotations_and_preserve_every_page() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (mut host, id) = source(d);
    let snap = Snapshot::capture(&mut host.documents.get_mut(&id).unwrap().editor).unwrap();
    assert_eq!(snap.count(), 3);
    for f in [ImageFormat::Png, ImageFormat::Jpeg { quality: 92 }] {
        let plan = plan(Mode::Long, f, vec![0, 1, 2]);
        assert_eq!(snap.dimensions(&plan).unwrap(), (320, 884));
        let path = d.join(format!("长图.{}", plan.extension()));
        export(&host, &snap, &plan, &path, "report");
        let image = image::open(path).unwrap().to_rgb8();
        assert_eq!(image.dimensions(), (320, 884));
        assert!(
            image.rows().take(320).flatten().any(|p| p[0] < 180),
            "missing unsaved annotation"
        );
        assert!(image.rows().skip(321).take(9).flatten().all(|p| p[0] > 245));
    }
    let before = fs::read(host.path(id).unwrap()).unwrap();
    for (mode, fmt) in [
        (Mode::Images, ImageFormat::Png),
        (Mode::Images, ImageFormat::Jpeg { quality: 92 }),
        (Mode::Images, ImageFormat::Tiff),
        (Mode::Pdfs, ImageFormat::Png),
    ] {
        let plan = plan(mode, fmt, vec![0, 2]);
        export(&host, &snap, &plan, d, "选页");
        assert!(!d.join(format!("选页-002.{}", plan.extension())).exists());
        for n in [1, 3] {
            let path = d.join(format!("选页-{n:03}.{}", plan.extension()));
            let bytes = fs::read(path).unwrap();
            if mode == Mode::Pdfs {
                let mut session = Session::new();
                let doc = session.open("test", None, Arc::new(bytes), None).unwrap();
                let doc = session.get(doc).unwrap();
                assert_eq!(doc.info.pages.len(), 1);
                assert_eq!(doc.info.annotations.is_empty(), n != 1);
            } else if fmt == ImageFormat::Tiff {
                assert!(bytes.starts_with(b"II") || bytes.starts_with(b"MM"));
            } else {
                let img = image::load_from_memory(&bytes).unwrap();
                assert_eq!((img.width(), img.height()), (220, 320));
            }
        }
    }
    assert!(host.dirty(id));
    assert_eq!(fs::read(host.path(id).unwrap()).unwrap(), before);
}

#[test]
fn folder_export_never_clobbers_or_publishes_an_incomplete_set_on_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, id) = source(dir.path());
    let snap = Snapshot::capture(&mut host.documents.get_mut(&id).unwrap().editor).unwrap();
    let plan = plan(Mode::Images, ImageFormat::Png, vec![0, 1]);
    let progress = Progress::default();
    let stage = snap.prepare(&plan, dir.path(), "a", &progress).unwrap();
    let occupied = dir.path().join("a-002.png");
    fs::write(&occupied, "other program").unwrap();
    assert!(host.publish_pages(stage).is_err());
    assert_eq!(fs::read_to_string(&occupied).unwrap(), "other program");
    assert!(!dir.path().join("a-001.png").exists());
    assert!(snap.prepare(&plan, dir.path(), "a", &progress).is_err());
    progress.cancel();
    assert!(snap.prepare(&plan, dir.path(), "b", &progress).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn word_and_slides_long_image_and_individual_files_use_live_edits() {
    let dir = tempfile::tempdir().unwrap();
    for (kind, stem) in [
        (DocumentKind::Text, "报告"),
        (DocumentKind::Presentation, "演示"),
    ] {
        let mut host = Host::default();
        let id = host.new_document(kind).unwrap();
        let editor = &mut host.documents.get_mut(&id).unwrap().editor;
        if kind == DocumentKind::Text {
            editor
                .command("text.insert", json!({"text":"First page"}))
                .unwrap();
            editor
                .command("layout.break", json!({"kind":"page"}))
                .unwrap();
            editor
                .command("text.insert", json!({"text":"Second page"}))
                .unwrap();
        } else {
            editor
                .command(
                    "slide.new",
                    json!({"layout":"titleAndContent","title":"Second page"}),
                )
                .unwrap();
        }
        let snap = Snapshot::capture(editor).unwrap();
        assert_eq!(snap.count(), 2, "{stem}");
        let d = dir.path();
        let image = d.join(format!("{stem}.png"));
        let long = plan(Mode::Long, ImageFormat::Png, vec![0, 1]);
        export(&host, &snap, &long, &image, stem);
        let img = image::open(&image).unwrap();
        assert_eq!((img.width(), img.height()), snap.dimensions(&long).unwrap());
        for mode in [Mode::Images, Mode::Pdfs] {
            export(
                &host,
                &snap,
                &plan(mode, ImageFormat::Png, vec![0, 1]),
                d,
                stem,
            );
        }
        let single = image::open(d.join(format!("{stem}-002.png")))
            .unwrap()
            .to_rgba8();
        assert!(single.pixels().any(|p| p[0] < 140));
        assert_eq!(
            single,
            img.crop_imm(
                0,
                img.height() - single.height(),
                single.width(),
                single.height()
            )
            .to_rgba8()
        );
        let bytes = fs::read(d.join(format!("{stem}-002.pdf"))).unwrap();
        assert_eq!(Snapshot::from_pdf(bytes, 0).unwrap().count(), 1);
        assert!(host.path(id).is_none());
        assert!(host.dirty(id));
        if kind == DocumentKind::Text {
            for f in [
                CopyFormat::Rtf,
                CopyFormat::Html,
                CopyFormat::Markdown,
                CopyFormat::Odt,
                CopyFormat::Text,
            ] {
                let path = d.join(format!("{stem}.{}", f.extension()));
                host.export_as(id, &path, f).unwrap();
                assert!(path.metadata().unwrap().len() > 10);
            }
        }
    }
}

#[test]
fn chinese_watermark_survives_save_export_and_removal_without_replacing_other_pages() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let bytes = Session::new().create_blank(300., 200., 3).unwrap();
    let original = d.join("original.pdf");
    fs::write(&original, bytes.as_slice()).unwrap();
    let mut host = Host::default();
    let id = host.open(&original).unwrap();
    let Editor::Pdf(app) = &mut host.documents.get_mut(&id).unwrap().editor else {
        unreachable!()
    };
    let mark = |text: &str, pages, color, replace| Edit::AddWatermark {
        pages,
        settings: pdfcraft_engine::Watermark {
            text: text.to_owned(),
            rotation: 30.,
            color,
            opacity: 0.6,
            ..Default::default()
        },
        file: None,
        replace,
    };
    assert!(app.apply_edit(mark(
        "内部审阅\nReview 01",
        vec![0, 2],
        [0.8, 0., 0.],
        false
    )));
    assert!(app.apply_edit(mark("复核通过", vec![2], [0., 0., 0.8], true)));
    let saved = d.join("saved.pdf");
    host.save_as(id, &saved).unwrap();
    assert!(fs::metadata(&saved).unwrap().len() < 512_000);
    let mut reopened = Host::default();
    let id = reopened.open(&saved).unwrap();
    let snap = Snapshot::capture(&mut reopened.documents.get_mut(&id).unwrap().editor).unwrap();
    export(
        &reopened,
        &snap,
        &plan(Mode::Images, ImageFormat::Png, vec![0, 1, 2]),
        d,
        "渲染",
    );
    let colors = |file: &str| {
        let im = image::open(d.join(file)).unwrap().to_rgb8();
        let red = im
            .pixels()
            .filter(|p| p[0].saturating_sub(p[2]) > 50)
            .count();
        let blue = im
            .pixels()
            .filter(|p| p[2].saturating_sub(p[0]) > 50)
            .count();
        (red, blue)
    };
    let (red, blue) = colors("渲染-001.png");
    assert!(red > 200 && blue == 0, "{red} {blue}");
    assert_eq!(colors("渲染-002.png"), (0, 0));
    let (red, blue) = colors("渲染-003.png");
    assert!(blue > 200 && red == 0, "{red} {blue}");
    let Editor::Pdf(app) = &mut reopened.documents.get_mut(&id).unwrap().editor else {
        unreachable!()
    };
    assert!(app.apply_edit(Edit::RemoveMarks {
        kind: pdfcraft_engine::MarkKind::Watermark
    }));
    let snap = Snapshot::capture(&mut reopened.documents.get_mut(&id).unwrap().editor).unwrap();
    export(
        &reopened,
        &snap,
        &plan(Mode::Images, ImageFormat::Png, vec![0, 2]),
        d,
        "移除",
    );
    assert_eq!(colors("移除-001.png"), (0, 0));
    assert_eq!(colors("移除-003.png"), (0, 0));
    assert_eq!(fs::read(&original).unwrap(), bytes.as_slice());
}

#[test]
fn grayscale_and_black_white_match_between_long_and_separate_pngs() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, id) = source(dir.path());
    let editor = &mut host.documents.get_mut(&id).unwrap().editor;
    let Editor::Pdf(app) = editor else {
        unreachable!()
    };
    assert!(
        app.apply_edit(pdfcraft_ui_egui::fill_sign::typed_with_color(
            0,
            [20., 110.],
            "Red",
            22.,
            0,
            "Test",
            [1., 0., 0.]
        ))
    );
    let snap = Snapshot::capture(editor).unwrap();
    for color in [ColorMode::Color, ColorMode::Gray, ColorMode::BlackWhite] {
        let stem = format!("{color:?}");
        let mut p = plan(Mode::Images, ImageFormat::Png, vec![0]);
        p.color = color;
        export(&host, &snap, &p, dir.path(), &stem);
        let image = image::open(dir.path().join(format!("{stem}-001.png")))
            .unwrap()
            .to_rgb8();
        p.mode = Mode::Long;
        let path = dir.path().join(format!("{stem}.png"));
        export(&host, &snap, &p, &path, &stem);
        assert_eq!(image, image::open(path).unwrap().to_rgb8());
        let has_color = image
            .pixels()
            .any(|rgb| rgb[0] != rgb[1] || rgb[1] != rgb[2]);
        let has_gray = image.pixels().any(|rgb| rgb[0] != 0 && rgb[0] != 255);
        assert_eq!(has_color, color == ColorMode::Color);
        assert_eq!(has_gray, color != ColorMode::BlackWhite);
        assert!(image.pixels().any(|rgb| rgb[0] < 10));
    }
}

#[test]
fn textless_documents_do_not_generate_misleading_empty_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::default();
    let id = host.new_document(DocumentKind::Pdf).unwrap();
    for format in [
        CopyFormat::Text,
        CopyFormat::Xlsx,
        CopyFormat::Markdown,
        CopyFormat::Rtf,
    ] {
        let dest = dir.path().join(format!("scan.{}", format.extension()));
        let message = host.export_as(id, &dest, format).unwrap_err();
        assert!(message.contains("OCR"), "{format:?}: {message}");
        assert!(!dest.exists());
    }
}

#[test]
fn pdf_conversion_panel_and_file_menu_share_output_policy() {
    use weave_office::commands::{HostRequest, classify};
    let mut host = Host::default();
    let id = host.new_document(DocumentKind::Pdf).unwrap();
    let Editor::Pdf(pdf) = &mut host.documents.get_mut(&id).unwrap().editor else {
        panic!("PDF")
    };
    for (command, expected) in [
        ("export.docx", CopyFormat::Docx),
        ("export.xlsx", CopyFormat::Xlsx),
        ("export.pptx", CopyFormat::Pptx),
        ("export.markdown", CopyFormat::Markdown),
        ("export.rtf", CopyFormat::Rtf),
        ("export.html", CopyFormat::Html),
    ] {
        pdf.run_command(command);
        let requests = pdf.take_host_commands();
        let [(actual, params)] = requests.as_slice() else {
            panic!("expected one request for {command}")
        };
        assert!(
            matches!(classify(actual,params),HostRequest::ExportCopy{format,path:None} if format==expected)
        );
        assert!(matches!(
            classify(actual, &json!({"path":"unexpected"})),
            HostRequest::Unsupported { .. }
        ));
    }
    for (command, expected) in [
        ("export.image", Mode::Images),
        ("export.long_image", Mode::Long),
        ("export.page_pdfs", Mode::Pdfs),
    ] {
        pdf.run_command(command);
        let requests = pdf.take_host_commands();
        let [(actual, params)] = requests.as_slice() else {
            panic!("expected one request for {command}")
        };
        assert!(matches!(classify(actual,params),HostRequest::ExportPages(mode) if mode==expected));
    }
}

#[test]
fn expense_sheet_round_trip_keeps_amounts_ids_and_notes_in_their_columns() {
    use gridcraft_engine::{
        core::{CellRef, Value},
        io,
        model::{NumFmt, Orientation, Style, Workbook},
    };
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    let mut book = Workbook::new();
    let price = book.styles.intern(Style {
        num_fmt: NumFmt::new("#,##0.00"),
        ..Default::default()
    });
    let sheet = book.sheet_mut(0).unwrap();
    sheet.default_col_width = 156.;
    sheet.print.orientation = Orientation::Landscape;
    let cell = CellRef::new;
    for (col, label) in ["ID", "Item", "Amount", "Note"].into_iter().enumerate() {
        sheet.set_value(cell(0, col as u32), Value::Text(label.into()));
    }
    for (i, (item, number, note)) in [
        ("Room", 1280., "Reviewed"),
        ("Travel", 360.50, "=A3+B4"),
        ("Refund", -60., "Returned"),
    ]
    .into_iter()
    .enumerate()
    {
        let row = i as u32 + 1;
        sheet.set_value(cell(row, 0), Value::Text(format!("{row:06}").into()));
        sheet.set_value(cell(row, 1), Value::Text(item.into()));
        sheet.set_value(cell(row, 2), Value::Number(number));
        sheet.set_style(cell(row, 2), price);
        sheet.set_value(cell(row, 3), Value::Text(note.into()));
    }
    fs::write(file("in.xlsx"), io::save_bytes(&book, "in.xlsx").unwrap()).unwrap();
    let mut host = Host::default();
    let id = host.open(&file("in.xlsx")).unwrap();
    host.export_as(id, &file("out.pdf"), CopyFormat::Pdf)
        .unwrap();
    let pdf = host.open(&file("out.pdf")).unwrap();
    host.export_as(pdf, &file("out.xlsx"), CopyFormat::Xlsx)
        .unwrap();
    let (converted, _) = io::open_bytes("out.xlsx", &fs::read(file("out.xlsx")).unwrap()).unwrap();
    assert_eq!(converted.sheets.len(), 1);
    let result = converted.sheet(0).unwrap();
    assert_eq!(result.print.orientation, Orientation::Landscape);
    assert_eq!(result.print.fit_to, Some((1, 0)));
    for row in 0..4 {
        for col in 0..4 {
            let at = cell(row, col);
            assert_eq!(
                result.value(at),
                book.sheet(0).unwrap().value(at),
                "{}",
                at.a1()
            );
        }
    }
    assert!(result.cell(cell(2, 3)).unwrap().formula.is_none());
}

#[test]
fn signed_pdf_office_exports_keep_transparent_marks_and_can_be_reopened() {
    use pdfcraft_ui_egui::fill_sign::typed_signature_at;
    let dir = tempfile::tempdir().unwrap();
    let (mut host, id) = source(dir.path());
    let Editor::Pdf(app) = &mut host.documents.get_mut(&id).unwrap().editor else {
        unreachable!()
    };
    assert!(app.apply_edit(typed_signature_at(1, [106., 92.], "Review", 16., 90, "Test").unwrap()));
    assert!(app.apply_edit(Edit::AddWatermark {
        pages: vec![2],
        settings: pdfcraft_engine::Watermark {
            text: "Internal".into(),
            tiled: true,
            opacity: 0.35,
            rotation: 32.,
            behind: true,
            ..Default::default()
        },
        file: None,
        replace: false,
    }));
    let doc = app.session.get(app.active_ids().unwrap().1).unwrap();
    let (pages, truncated) = doc.export_pages_checked(true, 4 << 20);
    assert!(truncated.is_empty());
    for page in &pages[..2] {
        assert_eq!(page.images.len(), 1);
        let im = image::load_from_memory(&page.images[0].bytes)
            .unwrap()
            .to_rgba8();
        assert!(im.pixels().any(|p| p[3] == 0));
        assert!(im.pixels().any(|p| p[3] > 160));
    }
    assert_eq!(doc.export_pages_checked(true, 0).1, [0, 1, 2]);
    assert!(pages[2].blocks.is_empty());
    assert_eq!(pages[2].images.len(), 1);
    let (cells, truncated) = doc.export_pages_checked(false, 0);
    assert!(truncated.is_empty());
    assert!(cells[2].blocks.is_empty() && cells[2].images.is_empty());
    let mut plain =
        pdfcraft_engine::export::Exporter::from_source(doc.text_export_source().unwrap());
    assert!(plain.text(2).unwrap().trim().is_empty());
    let html = dir.path().join("signed.html");
    host.export_as(id, &html, CopyFormat::Html).unwrap();
    let html = fs::read_to_string(html).unwrap();
    assert_eq!(html.matches("data:image/png;base64,").count(), 3);
    assert!(!html.contains("Internal"));
    for (f, prefix) in [(CopyFormat::Docx, "word"), (CopyFormat::Pptx, "ppt")] {
        let file = dir.path().join(format!("signed.{}", f.extension()));
        host.export_as(id, &file, f).unwrap();
        let data = fs::read(&file).unwrap();
        for n in 1..=3 {
            let part = format!("{prefix}/media/image{n}.png");
            assert!(
                data.windows(part.len()).any(|name| name == part.as_bytes()),
                "{part}"
            );
        }
        let mut back = Host::default();
        let tab = back.open(&file).unwrap();
        let snap = Snapshot::capture(&mut back.documents.get_mut(&tab).unwrap().editor).unwrap();
        assert_eq!(snap.count(), 3);
        export(
            &back,
            &snap,
            &plan(Mode::Images, ImageFormat::Png, vec![0, 1, 2]),
            dir.path(),
            prefix,
        );
        for n in 1..=3 {
            let path = dir.path().join(format!("{prefix}-{n:03}.png"));
            assert!(
                image::open(&path)
                    .unwrap()
                    .to_rgb8()
                    .pixels()
                    .any(|p| p[0] < 230),
                "missing content on {path:?}"
            );
        }
    }
    assert!(host.dirty(id));
}
