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
        "文字水印" => "Text",
        "图片或 PDF" => "Image or PDF",
        "使用第" => "Page",
        " 页" => "",
        "相对页面大小" => "Scale to page",
        "相对单格大小" => "Scale to tile",
        "平铺水印" => "Tile watermark",
        "适合单格" => "Fit to tile",
        "输入水印文字" => "Enter watermark text",
        "适合页面" => "Fit to page",
        "颜色" => "Color",
        "旋转" => "Rotation",
        "不透明度" => "Opacity",
        "位置" => "Position",
        "正文上方" => "Over content",
        "正文下方" => "Behind content",
        "水平偏移" => "Horizontal",
        "垂直偏移" => "Vertical",
        "应用范围" => "Apply to",
        "全部页面" => "All pages",
        "当前页" => "Current page",
        "指定范围" => "Range",
        "至" => "to",
        "全部" => "All",
        "仅奇数页" => "Odd pages only",
        "仅偶数页" => "Even pages only",
        "替换所选页面上的已有水印" => "Replace existing watermarks on selected pages",
        "水印" => "Watermark",
        "预览" => "Preview",
        "所选范围内没有页面" => "The selected range contains no pages.",
        "当前字体无法显示" => "The current font cannot display",
        "上一页" => "Previous page",
        "下一页" => "Next page",
        "移除此文档中由编辑器添加的所有水印？" => {
            "Remove all watermarks added by this editor?"
        }
        "确认移除" => "Remove",
        "移除全部水印" => "Remove all watermarks",
        "应用到 {n} 页" => "Apply to {n} pages",
        "请先选择水印文件" => "Choose a file for the watermark first.",
        "保存样式时水印文件不能超过 4 MB" => {
            "Choose a file up to 4 MB to save it in a style."
        }
        "请先填写可显示的水印文字" => {
            "Enter watermark text in a supported script first."
        }
        "无法读取此水印的图片或 PDF" => "Could not read the image or PDF in this style.",
        "我的样式" => "My styles",
        "样式名称" => "Style name",
        "保存样式" => "Save style",
        "删除样式" => "Delete style",
        "确认删除样式" => "Delete style",
        "确认替换样式" => "Replace style",
        "确认" => "Confirm",
        "样式已删除" => "Style deleted",
        "样式已保存到本机" => "Style saved on this computer",
        "样式保存在本机，PDF 只保留所选页。素材上限为 4 MB。" => {
            "Styles stay on this computer. Only the selected PDF page is kept. Source limit 4 MB."
        }
        "个人素材总大小不能超过 32 MB" => "The personal library is limited to 32 MB.",
        "无法读取本机的签章和水印样式，原文件已保留" => {
            "Could not read local signatures, stamps or watermarks. The original file is untouched."
        }
        "无法访问个人设置目录" => "Cannot access the personal settings folder.",
        "其他窗口正在保存个人素材，请稍后重试" => {
            "Another window is saving your library. Try again shortly."
        }
        "其他窗口已更新个人素材，请重启后再保存" => {
            "Another window changed your library. Reopen the app before saving."
        }
        "未能保存个人签章" => "Could not save your signatures and stamps",
        "长图尺寸过大，请降低分辨率、缩小页码范围或改用逐页导出。" => {
            "This image is too large. Lower the resolution, select fewer pages or export separate files."
        }
        "已取消导出" => "Export cancelled",
        "没有打开的 PDF" => "No PDF is open",
        "没有打开的演示文稿" => "No presentation is open",
        "没有可导出的页面" => "No pages to export",
        "页码范围无效，单次最多导出 10000 页" => {
            "Invalid page range. Export up to 10,000 pages at a time."
        }
        "此 PDF 不允许提取页面" => "This PDF does not allow extracting pages.",
        "此 PDF 不允许复制内容" => "This PDF does not allow copying.",
        "图片参数无效" => "Invalid image settings",
        "请输入有效页码，例如 1-3, 5" => "Enter valid pages such as 1-3, 5.",
        "请选择有效的导出文件夹和文件名" => "Choose a valid folder and file name.",
        "文件已存在，请修改前缀或更换文件夹" => {
            "File exists. Change the prefix or folder."
        }
        "页面渲染尺寸不一致，请降低分辨率后重试" => {
            "Inconsistent render dimensions. Lower the resolution and retry."
        }
        "标签不存在" => "The tab is no longer open",
        "导出长图" => "Export as a single image",
        "长图" => "Single image",
        "无法完成导出，请重试" => "Export failed. Try again.",
        "逐页图片" => "Image per page",
        "逐页 PDF" => "PDF per page",
        "指定页码" => "Page range",
        "图片格式" => "Image format",
        "图片质量" => "Image quality",
        "分辨率" => "Resolution",
        "页间距" => "Page spacing",
        "文件名前缀" => "File name prefix",
        "导出完成" => "Export complete",
        "已生成 {n} 个文件" => "Created {n} files",
        "完成" => "Done",
        "复制路径" => "Copy path",
        "文件名" => "File name",
        "选择页码后可预览" => "Select pages to preview",
        "导出页面" => "Export pages",
        "预览不可用" => "Preview unavailable",
        "逐页输出" => "One image per page",
        "合成长图" => "Combine vertically",
        "第 {n} 页" => "Page {n}",
        "重试" => "Retry",
        "输出预览" => "Preview",
        "输出颜色" => "Color mode",
        "导出图片" => "Export images",
        "黑白" => "Black and white",
        "灰度" => "Grayscale",
        "彩色" => "Color",
        "导出长图或逐页文件" => "Export as one image or separate pages",
        "共 {n} 页" => "{n} pages",
        "正在取消…" => "Cancelling…",
        "保存长图…" => "Save image…",
        "选择文件夹…" => "Choose folder…",
        "纯文本 (.txt)" => "Plain text (.txt)",
        "幻灯片放映 (.ppsx)" => "PowerPoint show (.ppsx)",
        "制表符分隔文本 (.tsv)" => "Tab-separated values (.tsv)",
        "没有打开的表格" => "No spreadsheet is open",
        "未检测到可提取的文字，请先运行 OCR 识别扫描件" => {
            "No text could be extracted. Run OCR on scanned pages first."
        }
        "部分页面无法完整读取，请先拆分文档后重试" => {
            "Some pages could not be read completely. Split the document before retrying."
        }
        "表格引擎没有返回 PDF 数据" => "The spreadsheet editor returned no PDF data.",
        "表格引擎返回了无效的 PDF 数据" => {
            "The spreadsheet editor returned invalid PDF data."
        }
        "PDF 没有可打印的页面" => "This PDF has no printable pages.",
        "导出长图…" => "Export as a single image…",
        "逐页导出…" => "Export separate pages…",
        "导出为其他格式" => "Export as",
        _ => text,
    }
}
