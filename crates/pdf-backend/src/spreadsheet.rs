//! Convert a PDF's text and detected table cells into an actual workbook.
//! Each source page keeps its own sheet. Never treat PDF content as a formula.
use gridcraft_engine::{
    core::{CellRef, MAX_COLS, MAX_ROWS, Value},
    model::{NumFmt, Orientation, Sheet, Style, Workbook},
};
use std::sync::Arc;

/// Recognize unambiguous amounts while keeping identifiers and expressions literal.
fn amount(text: &str) -> Option<(f64, Option<NumFmt>)> {
    let text = text.trim();
    let parens = text.strip_prefix('(').and_then(|v| v.strip_suffix(')'));
    let mut negative = parens.is_some() || text.starts_with('-');
    let mut value = parens
        .or_else(|| text.strip_prefix('-'))
        .unwrap_or(text)
        .trim();
    let currency = value
        .chars()
        .next()
        .filter(|c| matches!(c, '¥' | '￥' | '$' | '€' | '£'));
    if let Some(c) = currency {
        value = value.strip_prefix(c)?.trim_start();
        if !negative && let Some(rest) = value.strip_prefix('-') {
            negative = true;
            value = rest;
        }
    }
    let percent = value.ends_with(['%', '％']);
    if percent {
        if currency.is_some() {
            return None;
        }
        value = value.strip_suffix(['%', '％'])?.trim_end();
    }
    if value.is_empty()
        || value.ends_with('.')
        || (value.starts_with('0') && value.len() > 1 && !value.starts_with("0."))
        || !value
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b','))
        || value.bytes().filter(u8::is_ascii_digit).count() > 15
    {
        return None;
    }
    // Reuse the sheet parser for valid thousands grouping and decimal syntax.
    let mut n = gridcraft_engine::core::parse::number_stored_as_text(value)?;
    if negative {
        n = -n;
    }
    if percent {
        n /= 100.;
    }
    let mut format = currency.map_or_else(String::new, |c| format!("\"{c}\""));
    format.push_str(if value.contains(',') { "#,##0" } else { "0" });
    if let Some((_, decimals)) = value.split_once('.') {
        format.push('.');
        format.push_str(&"0".repeat(decimals.len()));
    }
    if percent {
        format.push('%');
    }
    if parens.is_some() {
        format = format!("{format};({format})");
    }
    Some((n, (format != "0").then(|| NumFmt::new(&format))))
}

/// A text-only page still exports its readable lines. An image-only PDF needs OCR first.
pub(super) fn spreadsheet(doc: &pdfcraft_engine::Document) -> Result<Vec<u8>, String> {
    type Row = Vec<(usize, String)>;
    let (pages, truncated) = doc.export_pages_checked(false, 0);
    if !truncated.is_empty() {
        return Err("部分页面无法完整读取，请先拆分文档后重试".into());
    }
    let mut book = Workbook::new();
    book.sheets.clear();
    let mut nonempty = false;
    for (index, page) in pages.into_iter().enumerate() {
        let mut sheet = Sheet::new(format!("Page {}", index + 1));
        sheet.default_col_width = 156.;
        // Keep the PDF's page orientation and print all the columns together. Let
        // tall sheets continue vertically instead of shrinking the type to fit.
        if page.width > page.height {
            sheet.print.orientation = Orientation::Landscape;
        }
        sheet.print.fit_to = Some((1, 0));
        let (tables, consumed) = page.detected_tables();
        let mut sections: Vec<(f64, Vec<Row>)> = Vec::new();
        for table in tables {
            let rows = table
                .rows
                .into_iter()
                .map(|row| {
                    let mut column = 0;
                    row.into_iter()
                        .map(|cell| {
                            let at = column;
                            column += cell.span.max(1);
                            (at, cell.text)
                        })
                        .collect()
                })
                .collect();
            sections.push((table.rect[3], rows));
        }
        let mut blocks = page.remaining_lines(&consumed);
        blocks.sort_by(|a, b| b.rect[3].total_cmp(&a.rect[3]));
        // Nearby fragments on a baseline (including short rows outside a ruled table)
        // become adjacent cells in reading order.
        let mut slice = blocks.as_mut_slice();
        while let Some(first) = slice.first() {
            let y = first.rect[3];
            let tolerance = (first.size * 0.35).clamp(1.0, 6.0);
            let len = slice
                .iter()
                .take_while(|b| (y - b.rect[3]).abs() <= tolerance)
                .count()
                .max(1);
            let (line, rest) = slice.split_at_mut(len);
            line.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
            let cells = line
                .iter_mut()
                .enumerate()
                .map(|(i, b)| (i, std::mem::take(&mut b.text)))
                .collect();
            sections.push((y, vec![cells]));
            slice = rest;
        }
        sections.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (row, cells) in sections.into_iter().flat_map(|(_, rows)| rows).enumerate() {
            for (col, text) in cells {
                if text.trim().is_empty() {
                    continue;
                }
                if row >= MAX_ROWS as usize
                    || col >= MAX_COLS as usize
                    || text.encode_utf16().count() > 32767
                {
                    return Err("文字超出工作表容量，请改用文本或 Word 格式".into());
                }
                nonempty = true;
                let cell = CellRef::new(row as u32, col as u32);
                if let Some((number, format)) = amount(&text) {
                    sheet.set_value(cell, Value::Number(number));
                    if let Some(num_fmt) = format {
                        let style = book.styles.intern(Style {
                            num_fmt,
                            ..Style::default()
                        });
                        sheet.set_style(cell, style);
                    }
                } else {
                    sheet.set_value(cell, Value::Text(Arc::from(text)));
                }
            }
        }
        book.sheets.push(Arc::new(sheet));
    }
    if !nonempty {
        return Err("未检测到可提取的文字，请先运行 OCR 识别扫描件".into());
    }
    gridcraft_engine::io::save_bytes(&book, "export.xlsx").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reimbursement_amounts_stay_summable_and_identifiers_stay_literal() {
        for (text, value, code) in [
            ("¥1,280.00", 1280., "\"¥\"#,##0.00"),
            ("￥360.50", 360.5, "\"￥\"0.00"),
            ("-¥100.00", -100., "\"¥\"0.00"),
            ("(60.00)", -60., "0.00;(0.00)"),
            ("7.5%", 0.075, "0.0%"),
            ("0.25％", 0.0025, "0.00%"),
        ] {
            assert_eq!(
                amount(text),
                Some((value, Some(NumFmt::new(code)))),
                "{text}"
            );
        }
        for text in [
            "000135",
            "=A3+B4",
            "+123",
            "001.0",
            "1.2.3",
            "12,34",
            "5E12",
            "0000000000000123",
            "1234567890123456",
            "(-1)",
            "$5%",
        ] {
            assert_eq!(amount(text), None, "{text}");
        }
    }
}
