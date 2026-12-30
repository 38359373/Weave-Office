//! Host-owned interface language. Editors receive a projection, never a preference of their own.
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    #[serde(rename = "en")]
    En,
    #[default]
    #[serde(rename = "zh-hans", other)]
    ZhHans,
}
impl UiLanguage {
    pub const ALL: [Self; 2] = [Self::ZhHans, Self::En];
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhHans => "zh-hans",
            Self::En => "en",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::ZhHans => "简体中文",
            Self::En => "English",
        }
    }
    /// Only aliases for the shared languages; do not silently map Traditional Chinese to Simplified.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "zh" | "zh-hans" | "zh-cn" | "zh-sg" => Some(Self::ZhHans),
            "en" | "en-us" | "en-gb" => Some(Self::En),
            _ => None,
        }
    }
}
// A render-thread projection for callbacks that do not receive the app (toolbars/native menus).
// Only the shared shell publishes it; it is never persisted or restored with a document's Memory.
thread_local! { static CURRENT: Cell<UiLanguage> = const { Cell::new(UiLanguage::ZhHans) }; }
pub fn set_current(language: UiLanguage) {
    CURRENT.set(language);
}
pub fn current() -> UiLanguage {
    CURRENT.get()
}
pub fn tr(text: &str) -> &str {
    if current() == UiLanguage::ZhHans {
        return text;
    }
    match text {
        "文件" => "File",
        "新建" => "New",
        "打开" => "Open",
        "保存" => "Save",
        "另存为" => "Save As",
        "导出 PDF" => "Export PDF",
        "打印" => "Print",
        "关闭" => "Close",
        "设置" => "Settings",
        "关于" => "About",
        "退出" => "Quit",
        "撤销" => "Undo",
        "重做" => "Redo",
        "退出 Weave Office" => "Quit Weave Office",
        "剪切" => "Cut",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "全选" => "Select All",
        "编辑" => "Edit",
        "最小化窗口" => "Minimize window",
        "还原窗口" => "Restore window",
        "最大化窗口" => "Maximize window",
        "关闭窗口" => "Close window",
        "导出当前表为 CSV" => "Export active sheet as CSV",
        "导出当前表为 HTML" => "Export active sheet as HTML",
        "导出当前幻灯片为 PNG" => "Export current slide as PNG",
        "保存为演示模板" => "Save as presentation template",
        "请选择要导出的幻灯片" => "Select a slide to export",
        "无法生成幻灯片图片" => "Could not render the slide",
        "此文件不支持所选导出格式" => "This file cannot be exported in that format",
        "请使用 .{extension} 格式导出" => "Choose a .{extension} file for export",
        "导出 PDF 副本" => "Export PDF Copy",
        "选择文件" => "Choose File",
        "请选择普通文件" => "Select a regular file",
        "读取期间文件已变更，请重新打开" => {
            "The file changed while being read. Open it again."
        }
        "磁盘上的文件已变更，请另存为" => "File changed on disk. Save a copy.",
        "-副本" => "-Copy",
        "保存文件" => "Save File",
        "选择文件夹" => "Choose Folder",
        "打开文件" => "Open File",
        "无法打开文件" => "Could not open file",
        "请为副本选择新的文件名" => "Choose a new name for this copy",
        "转换为 PPTX 副本？" => "Convert a copy to PPTX?",
        "正在转换演示文稿" => "Converting presentation",
        "转换并打开" => "Convert and open",
        "将用本机 LibreOffice 转换并打开未保存的副本，原文件不变。版式和动画可能有变化。请只转换可信文件。" => {
            "LibreOffice on this computer will convert the file and open an unsaved copy. The original stays unchanged. Layout and animations may differ. Only convert files you trust."
        }
        "未找到 LibreOffice。请先用 PowerPoint 或 LibreOffice 另存为 PPTX，或安装 LibreOffice 后重新打开。" => {
            "LibreOffice was not found. Save a PPTX copy in PowerPoint or LibreOffice, or install LibreOffice and reopen this file."
        }
        "无法启动 LibreOffice。请检查安装后重试。" => {
            "Could not start LibreOffice. Check the installation and try again."
        }
        "转换超时。请用 LibreOffice 另存为 PPTX 后打开。" => {
            "Conversion timed out. Save a PPTX copy in LibreOffice and open it here."
        }
        "转换失败。请检查文件能否在 LibreOffice 中打开，或先另存为 PPTX。" => {
            "Conversion failed. Check that LibreOffice can open the file or save it as PPTX first."
        }
        "演示转换仅支持不超过 256 MB 的文件，请先另存为 PPTX。" => {
            "The presentation exceeds the 256 MB conversion limit. Save a PPTX copy first."
        }
        "办公文件" => "Office files",
        "关闭其他标签" => "Close Other Tabs",
        "关闭标签" => "Close Tab",
        "新建文件" => "New File",
        "清空记录" => "Clear History",
        "仅清空最近文件记录，保留磁盘文件" => {
            "Clear the list and keep all files on disk"
        }
        "复制文件路径" => "Copy File Path",
        "从最近文件中移除" => "Remove from Recent Files",
        "最近文件" => "Recent Files",
        "打开或新建文件，开始办公" => "Open or create a file to get started",
        "外观" => "Appearance",
        "浅色" => "Light",
        "深色" => "Dark",
        "跟随系统" => "System",
        "界面缩放" => "Interface scale",
        "关于 Weave Office" => "About Weave Office",
        "文字 · 表格 · 演示 · PDF" => "Documents · Spreadsheets · Presentations · PDF",
        "编辑引擎基于 WordCraft、GridCraft、DeckCraft 和 PdfCraft。" => {
            "Powered by WordCraft, GridCraft, DeckCraft and PdfCraft."
        }
        "操作未完成" => "Action could not be completed",
        "确定" => "OK",
        "保存更改？" => "Save changes?",
        "自动恢复不可用，请及时保存文件" => {
            "Automatic recovery is unavailable. Save your work regularly."
        }
        "恢复副本写入失败，请手动保存" => {
            "Recovery copy failed. Save your changes manually."
        }
        "恢复未保存的文档？" => "Recover unsaved documents?",
        "Weave Office 上次没有正常退出。以下文档有自动保存的副本：" => {
            "Weave Office did not quit normally last time. These documents have automatically saved copies:"
        }
        "恢复" => "Recover",
        "不恢复" => "Don’t Recover",
        "无法恢复 {title}：{error}" => "Could not recover {title}: {error}",
        "不保存" => "Don’t Save",
        "取消" => "Cancel",
        "文字文档" => "Document",
        "文字" => "Document",
        "Office 文档" => "Office documents",
        "电子表格" => "Spreadsheet",
        "演示文稿" => "Presentation",
        "文档" => "Document",
        "表格" => "Spreadsheet",
        "演示" => "Presentation",
        "正在读取打印机…" => "Finding printers…",
        "暂无可用打印机" => "No printers available",
        "份数" => "Copies",
        "双面打印（长边翻转）" => "Print on both sides (long edge)",
        "正在提交打印任务…" => "Submitting print job…",
        "已提交到打印队列" => "Sent to print queue",
        "常规" => "General",
        "语言" => "Language",
        "界面语言" => "Interface language",
        "应用于所有文档窗口，不改变文档校对语言。" => {
            "Applies to all document windows. Document proofing languages stay unchanged."
        }
        "校对语言" => "Proofing language",
        "无法读取系统打印机" => "Could not read system printers",
        "打印任务未返回结果" => "The print job did not return a result",
        "“{title}”有未保存的修改。" => "“{title}” has unsaved changes.",
        "关闭 {title}" => "Close {title}",
        "{kind}图标" => "{kind} icon",
        "未命名{kind}{number}" => "Untitled {kind} {number}",
        "再次选择…" => "Choose Again…",
        "选择导出文件夹" => "Choose Export Folder",
        "导出演示" => "Export Presentation",
        "选择图片" => "Choose Image",
        "图片" => "Images",
        "{extension} 文件" => "{extension} files",
        "{stem}-导出.{ext}" => "{stem}-export.{ext}",
        "笔记" => "Note",
        "文本" => "Text",
        "文本与网页" => "Text & web",
        "代码与数据" => "Code & data",
        "纯文本" => "Plain Text",
        "富文本" => "Rich Text",
        "分屏" => "Split",
        "左右分屏" => "Split Left/Right",
        "上下分屏" => "Split Top/Bottom",
        "关闭窗格" => "Close Pane",
        "在右侧打开" => "Open to the Right",
        "在下方打开" => "Open Below",
        "选择文档" => "Choose a Document",
        "此窗格没有文档" => "This pane has no document",
        "在此显示 {title}" => "Show {title} here",
        "在当前窗口拆分查看" => "View documents side by side in this window",
        _ => text,
    }
}
