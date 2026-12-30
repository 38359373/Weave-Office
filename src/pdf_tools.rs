//! Personal PDF tools belong to the desktop user, never to a PDF, the workspace
//! recovery data or a shared temp directory. Headless hosts default to memory only.
mod preview;
mod styles;
mod watermark;

use crate::{editor::Editor, host::Document, language::tr};
use pdfcraft_ui_egui::{CustomStamp, PdfCraftApp, QuickTool, fill_sign::SavedSig};
use serde::{Deserialize, Serialize};
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, HashMap},
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use weave_workspace::TabId;

const MAX_LIBRARY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Personal {
    signature: Option<SavedSig>,
    #[serde(default)]
    other_signatures: Vec<SavedSig>,
    initials: Option<SavedSig>,
    stamps: Vec<CustomStamp>,
}
impl Personal {
    fn matches(&self, app: &PdfCraftApp) -> bool {
        self.signature == app.signature
            && self.other_signatures == app.other_signatures
            && self.initials == app.initials
            && self.stamps == app.custom_stamps
    }
    fn install(&self, app: &mut PdfCraftApp) {
        if app.custom_stamps != self.stamps && matches!(app.quick_tool, QuickTool::CustomStamp(_)) {
            // Stamps are indexed. Deleting a stamp must never arm another one in a second tab.
            app.quick_tool = QuickTool::Select;
        }
        if app.signature != self.signature
            || app.other_signatures != self.other_signatures
            || app.initials != self.initials
        {
            app.hosted_cancel_signature_placement();
        }
        app.signature.clone_from(&self.signature);
        app.other_signatures.clone_from(&self.other_signatures);
        app.initials.clone_from(&self.initials);
        app.custom_stamps.clone_from(&self.stamps);
        app.hosted_reset_signature_previews();
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    revision: u64,
    personal: Personal,
    styles: BTreeMap<String, styles::Style>,
}

#[derive(Default)]
struct Store {
    path: Option<PathBuf>,
    data: Data,
    unavailable: Option<String>,
}

fn read_library(path: &Path) -> Result<Data, String> {
    let meta = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Err(tr("请选择普通文件").into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Data::default()),
        Err(e) => return Err(e.to_string()),
    };
    if meta.len() > MAX_LIBRARY_BYTES as u64 {
        return Err(tr("个人素材总大小不能超过 32 MB").into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| {
            f.take((MAX_LIBRARY_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
        })
        .map_err(|e| e.to_string())?;
    let data: Data = serde_json::from_slice(&bytes)
        .map_err(|_| tr("无法读取本机的签章和水印样式，原文件已保留"))?;
    if bytes.len() > MAX_LIBRARY_BYTES
        || data
            .personal
            .stamps
            .iter()
            .any(|s| s.data.len() > pdfcraft_ui_egui::MAX_STAMP_BYTES)
    {
        return Err(tr("无法读取本机的签章和水印样式，原文件已保留").into());
    }
    Ok(data)
}

impl Store {
    fn save(&mut self) -> Result<(), String> {
        if let Some(message) = &self.unavailable {
            return Err(message.clone());
        }
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let dir = path.parent().ok_or(tr("无法访问个人设置目录"))?;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir).map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| tr("其他窗口正在保存个人素材，请稍后重试"))?;
        if read_library(path)?.revision != self.data.revision {
            return Err(tr("其他窗口已更新个人素材，请重启后再保存").into());
        }
        let old = self.data.revision;
        self.data.revision = old.saturating_add(1);
        let write = || -> Result<(), String> {
            let bytes = serde_json::to_vec(&self.data).map_err(|e| e.to_string())?;
            if bytes.len() > MAX_LIBRARY_BYTES {
                return Err(tr("个人素材总大小不能超过 32 MB").into());
            }
            // Same-directory temporary file, 0600 on Unix, then atomic replacement.
            let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
            tmp.write_all(&bytes)
                .and_then(|_| tmp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            tmp.persist(path).map_err(|e| e.error.to_string())?;
            Ok(())
        };
        let result = write();
        if result.is_err() {
            self.data.revision = old;
        }
        result
    }
}

#[derive(Default)]
pub(crate) struct Library {
    location: Option<Result<PathBuf, String>>,
    state: OnceCell<Rc<RefCell<Store>>>,
}

impl Library {
    pub fn desktop() -> Self {
        let home = |key| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        #[cfg(target_os = "macos")]
        let base = home("HOME").map(|p| p.join("Library/Application Support"));
        #[cfg(target_os = "windows")]
        let base = home("LOCALAPPDATA").or_else(|| home("APPDATA"));
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let base = home("XDG_CONFIG_HOME").or_else(|| home("HOME").map(|p| p.join(".config")));
        Self {
            location: Some(
                base.map(|dir| dir.join("Weave Office/pdf-tools.json"))
                    .ok_or_else(|| tr("无法访问个人设置目录").into()),
            ),
            ..Default::default()
        }
    }

    fn state(&self) -> &Rc<RefCell<Store>> {
        self.state.get_or_init(|| {
            let mut store = Store::default();
            match &self.location {
                Some(Ok(path)) => match read_library(path) {
                    Ok(data) => {
                        store.data = data;
                        store.path = Some(path.clone());
                    }
                    Err(error) => store.unavailable = Some(error),
                },
                Some(Err(message)) => store.unavailable = Some(message.clone()),
                None => {}
            }
            Rc::new(RefCell::new(store))
        })
    }

    pub fn attach(&self, app: &mut PdfCraftApp) {
        let state = Rc::clone(self.state());
        state.borrow().data.personal.install(app);
        if let Some(e) = &state.borrow().unavailable {
            app.notify(e.clone());
        }
        let mut controls = watermark::WatermarkDialog::default();
        app.host_watermark_dialog = Some(Box::new(move |ui, draft, doc, current, epoch| {
            controls.show(ui, draft, doc, current, epoch, &mut state.borrow_mut())
        }));
    }

    pub fn sync(&self, documents: &mut HashMap<TabId, Document>) {
        let Some(cell) = self.state.get() else { return };
        let mut store = cell.borrow_mut();
        let Some((origin, app)) =
            documents
                .iter_mut()
                .find_map(|(&id, doc)| match &mut doc.editor {
                    Editor::Pdf(app) if !store.data.personal.matches(app) => Some((id, app)),
                    _ => None,
                })
        else {
            return;
        };
        let previous = std::mem::replace(
            &mut store.data.personal,
            Personal {
                signature: app.signature.clone(),
                other_signatures: app.other_signatures.clone(),
                initials: app.initials.clone(),
                stamps: app.custom_stamps.clone(),
            },
        );
        app.hosted_reset_signature_previews();
        if let Err(e) = store.save() {
            store.data.personal = previous;
            store.data.personal.install(app);
            app.notify(format!("{} · {e}", tr("未能保存个人签章")));
            return;
        }
        for (&id, doc) in documents {
            if id != origin
                && let Editor::Pdf(other) = &mut doc.editor
            {
                store.data.personal.install(other);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use weave_workspace::DocumentKind;

    fn pdf(host: &mut Host, id: TabId) -> &mut PdfCraftApp {
        let Editor::Pdf(app) = &mut host.documents.get_mut(&id).unwrap().editor else {
            panic!("PDF expected")
        };
        app
    }
    fn at(path: &Path) -> Library {
        Library {
            location: Some(Ok(path.to_owned())),
            ..Default::default()
        }
    }

    #[test]
    fn a_personal_library_round_trips_across_tabs_and_restarts_without_dirtying_files() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings/pdf-tools.json");
        let lib = at(&path);
        let mut host = Host::default();
        let mut open = |name: &str| {
            let path = tmp.path().join(name);
            let bytes = pdfcraft_engine::Session::new()
                .create_blank(100., 100., 1)
                .unwrap();
            fs::write(&path, bytes.as_ref()).unwrap();
            host.open(&path).unwrap()
        };
        let a = open("a.pdf");
        let b = open("b.pdf");
        assert!(!host.dirty(a) && !host.dirty(b));
        lib.attach(pdf(&mut host, a));
        lib.attach(pdf(&mut host, b));
        let sample = SavedSig::Typed("样例".into());
        let hand = SavedSig::Drawn(vec![vec![[0., 0.], [0.2, 0.3], [0.5, 0.1]]]);
        let blue = SavedSig::Handwritten {
            strokes: vec![vec![[0., 0.], [0.4, 0.25], [0.7, 0.2]]],
            ink: [19, 65, 157],
            width: pdfcraft_ui_egui::fill_sign::PenWidth::Thick,
        };
        let red = SavedSig::Lettering {
            text: "复核".into(),
            ink: [186, 30, 44],
        };
        let stamp = CustomStamp {
            category: "项目组".into(),
            name: "复核".into(),
            file: "stamp.pdf".into(),
            width_mm: 34,
            design: None,
            page: 0,
            data: pdfcraft_engine::Session::new()
                .create_blank(45., 60., 1)
                .unwrap(),
        };
        let app = pdf(&mut host, a);
        app.signature = Some(sample.clone());
        app.other_signatures = vec![hand.clone(), blue.clone(), red.clone()];
        app.custom_stamps.push(stamp.clone());
        lib.sync(&mut host.documents);
        assert_eq!(pdf(&mut host, b).signature.as_ref(), Some(&sample));
        assert_eq!(pdf(&mut host, b).other_signatures, [hand, blue, red]);
        assert_eq!(pdf(&mut host, b).custom_stamps, [stamp]);
        assert!(!host.dirty(a) && !host.dirty(b));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
        let stale = at(&path);
        let mut copy = PdfCraftApp::new();
        stale.attach(&mut copy);
        assert!(lib.state().borrow().data.personal.matches(&copy));
        for sig in &copy.other_signatures {
            let edit = pdfcraft_ui_egui::fill_sign::SigDraft::from_saved(false, sig);
            assert_eq!(edit.saved().as_ref(), Some(sig));
        }
        pdf(&mut host, b).quick_tool =
            QuickTool::Fill(pdfcraft_ui_egui::fill_sign::FillTool::Signature);
        pdf(&mut host, a).signature = None;
        lib.sync(&mut host.documents);
        assert_eq!(pdf(&mut host, b).quick_tool, QuickTool::Select);
        pdf(&mut host, b).quick_tool = QuickTool::CustomStamp(0);
        pdf(&mut host, a).custom_stamps.clear();
        lib.sync(&mut host.documents);
        assert_eq!(pdf(&mut host, b).quick_tool, QuickTool::Select);
        assert!(read_library(&path).unwrap().personal.stamps.is_empty());
        assert!(stale.state().borrow_mut().save().is_err());
        assert!(read_library(&path).unwrap().personal.stamps.is_empty());
    }

    #[test]
    fn damaged_library_is_retained_and_unsaved_changes_are_not_reported_as_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pdf-tools.json");
        fs::write(&path, b"{preserve").unwrap();
        let lib = at(&path);
        let mut host = Host::default();
        let id = host.new_document(DocumentKind::Pdf).unwrap();
        lib.attach(pdf(&mut host, id));
        pdf(&mut host, id).signature = Some(SavedSig::Typed("New".into()));
        lib.sync(&mut host.documents);
        assert!(pdf(&mut host, id).signature.is_none());
        assert_eq!(fs::read(path).unwrap(), b"{preserve");
    }
}
