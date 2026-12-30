//! Optional, desktop-only import. No converter process runs until the user chooses Convert.
use crate::{
    dialog::{self, ButtonKind},
    language::{self, tr},
};
use deckcraft_engine::cmd::file::{LoadedFile, read_presentation_file};
use eframe::egui;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    task::Poll,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const LIMIT: u64 = 256 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);
const FAILED: &str = "转换失败。请检查文件能否在 LibreOffice 中打开，或先另存为 PPTX。";
const TOO_LARGE: &str = "演示转换仅支持不超过 256 MB 的文件，请先另存为 PPTX。";

pub(crate) struct SlideImport {
    pub source: PathBuf,
    program: PathBuf,
    job: Option<Job>,
}

struct Job {
    cancel: Option<Sender<()>>,
    worker: JoinHandle<Result<LoadedFile, String>>,
}

fn installed() -> Option<PathBuf> {
    // Do not look for executables beside a document or in the current working directory.
    if let Some(path) = std::env::var_os("WEAVE_SOFFICE") {
        let path = PathBuf::from(path);
        return (path.is_absolute() && path.is_file()).then_some(path);
    }
    #[cfg(target_os = "macos")]
    let candidates = [
        Some(PathBuf::from("/Applications")),
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications")),
    ]
    .into_iter()
    .flatten()
    .map(|dir| dir.join("LibreOffice.app/Contents/MacOS/soffice"));
    #[cfg(windows)]
    let candidates = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .flat_map(|dir| {
            ["soffice.com", "soffice.exe"]
                .map(|name| PathBuf::from(&dir).join("LibreOffice/program").join(name))
        });
    #[cfg(not(any(target_os = "macos", windows)))]
    let candidates = [
        "/usr/bin/soffice",
        "/usr/bin/libreoffice",
        "/usr/local/bin/soffice",
    ]
    .into_iter()
    .map(PathBuf::from);
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
}

fn legacy(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ppt") || ext.eq_ignore_ascii_case("odp"))
}

// Avoid allocating a multi-gigabyte input just to have the native reader reject it.
pub(crate) fn check_size(path: &Path, len: u64) -> Result<(), String> {
    if len > LIMIT && legacy(path) {
        return Err(tr(TOO_LARGE).into());
    }
    Ok(())
}

impl SlideImport {
    /// Try the native reader first, including for renamed PPTX files. Preserve its specific
    /// diagnostics for encrypted files, broken packages, I/O errors and other formats.
    pub fn offer(path: &Path, error: &str) -> Result<Self, String> {
        if !error.ends_with("not a presentation DeckCraft can read") {
            return Err(error.to_owned());
        }
        let source = path.canonicalize().map_err(|_| error.to_owned())?;
        if !legacy(&source) {
            return Err(error.to_owned());
        }
        let program = installed().ok_or_else(|| {
            tr("未找到 LibreOffice。请先用 PowerPoint 或 LibreOffice 另存为 PPTX，或安装 LibreOffice 后重新打开。").to_owned()
        })?;
        Ok(Self::new(source, program))
    }

    pub fn new(source: PathBuf, program: PathBuf) -> Self {
        Self {
            source,
            program,
            job: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Poll<Result<Option<LoadedFile>, String>> {
        let running = self.job.is_some();
        let mut cancel = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut start = false;
        egui::Modal::new(egui::Id::unique("weave-slide-import"))
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                dialog::header(ui, if running { "正在转换演示文稿" } else { "转换为 PPTX 副本？" });
                ui.add(egui::Label::new(self.source.file_name().unwrap_or_default().to_string_lossy()).truncate())
                    .on_hover_text(self.source.display().to_string());
                if running {
                    ui.spinner();
                } else {
                    dialog::body(ui, tr("将用本机 LibreOffice 转换并打开未保存的副本，原文件不变。版式和动画可能有变化。请只转换可信文件。"));
                }
                dialog::footer(ui, |ui| {
                    if !running {
                        start = dialog::button(ui, "转换并打开", ButtonKind::Primary).clicked();
                    }
                    cancel |= dialog::button(ui, "取消", ButtonKind::Secondary).clicked();
                });
            });
        if cancel {
            if let Some(job) = &mut self.job {
                job.cancel.take();
            } else {
                return Poll::Ready(Ok(None));
            }
        } else if start {
            let (send, recv) = mpsc::channel();
            let (source, program, lang) = (
                self.source.clone(),
                self.program.clone(),
                language::current(),
            );
            let worker = thread::Builder::new()
                .name("slide-import".into())
                .spawn(move || {
                    language::set_current(lang);
                    convert(&program, &source, &recv, TIMEOUT).map_err(|e| e.to_string())
                })
                .map_err(|e| e.to_string())?;
            self.job = Some(Job {
                cancel: Some(send),
                worker,
            });
        }
        if let Some(job) = &self.job {
            if job.worker.is_finished() {
                let job = self.job.take().unwrap();
                let result = job
                    .worker
                    .join()
                    .unwrap_or_else(|_| Err(tr(FAILED).to_owned()));
                return Poll::Ready(if job.cancel.is_none() {
                    Ok(None)
                } else {
                    result.map(Some)
                });
            }
            ctx.request_repaint_after(Duration::from_millis(75));
        }
        Poll::Pending
    }
}

impl Drop for SlideImport {
    fn drop(&mut self) {
        // Normal cancellation is asynchronous. On exit, reap this instance before its
        // private profile and the two temporary files are left behind.
        if let Some(job) = self.job.take() {
            drop(job.cancel);
            let _ = job.worker.join();
        }
    }
}

// A fresh profile keeps conversion separate from an already running LibreOffice session.
// Do not inherit the user's trusted macro locations.
const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry">
 <item oor:path="/org.openoffice.Office.Common/Security/Scripting">
  <prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop>
  <prop oor:name="BlockUntrustedRefererLinks" oor:op="fuse"><value>true</value></prop>
 </item>
</oor:items>"#;

fn convert(
    program: &Path,
    source: &Path,
    cancel: &Receiver<()>,
    timeout: Duration,
) -> io::Result<LoadedFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("weave-slides-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let dir = builder.tempdir()?;
    let profile = dir.path().join("profile");
    fs::create_dir_all(profile.join("user"))?;
    fs::write(profile.join("user/registrymodifications.xcu"), SETTINGS)?;
    let profile =
        url::Url::from_directory_path(&profile).map_err(|_| io::Error::other(tr(FAILED)))?;
    let name = if source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ppt"))
    {
        "source.ppt"
    } else {
        "source.odp"
    };
    // The child only receives simple, fixed names inside a private directory.
    let before = fs::symlink_metadata(source)?;
    if !before.is_file() {
        return Err(io::Error::other(tr("请选择普通文件")));
    }
    if before.len() > LIMIT {
        return Err(io::Error::other(tr(TOO_LARGE)));
    }
    let input = fs::File::open(source)?;
    let mut copy = fs::File::create(dir.path().join(name))?;
    let copied = io::copy(&mut input.take(LIMIT + 1), &mut copy)?;
    drop(copy);
    let after = fs::symlink_metadata(source)?;
    if copied != before.len() || copied != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::other(tr("读取期间文件已变更，请重新打开")));
    }
    if !matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut command = Command::new(program);
    command
        .current_dir(dir.path())
        .arg(format!("-env:UserInstallation={profile}"))
        .args([
            "--headless",
            "--nologo",
            "--nodefault",
            "--norestore",
            "--convert-to",
            "pptx",
            "--outdir",
            ".",
            name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = command.spawn().map_err(|e| {
        io::Error::other(format!(
            "{}\n{e}",
            tr("无法启动 LibreOffice。请检查安装后重试。")
        ))
    })?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(io::Error::other(tr(FAILED))),
            Err(e) => {
                terminate(&mut child);
                return Err(e);
            }
            Ok(None) => {}
        }
        if started.elapsed() >= timeout {
            terminate(&mut child);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                tr("转换超时。请用 LibreOffice 另存为 PPTX 后打开。"),
            ));
        }
        if !matches!(
            cancel.recv_timeout(Duration::from_millis(80)),
            Err(RecvTimeoutError::Timeout)
        ) {
            terminate(&mut child);
            return Err(io::ErrorKind::Interrupted.into());
        }
    }
    // LibreOffice can exit successfully without producing a file.
    let output = dir.path().join("source.pptx");
    let meta = fs::symlink_metadata(&output).map_err(|_| io::Error::other(tr(FAILED)))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(io::Error::other(tr(FAILED)));
    }
    if meta.len() > LIMIT {
        return Err(io::Error::other(tr(TOO_LARGE)));
    }
    let file = read_presentation_file(
        output
            .to_str()
            .ok_or_else(|| io::Error::other(tr(FAILED)))?,
    )
    .map_err(|_| io::Error::other(tr(FAILED)))?;
    if !file.native || !file.damaged.is_empty() || file.doc.slides.is_empty() {
        return Err(io::Error::other(tr(FAILED)));
    }
    Ok(file)
}

fn terminate(child: &mut Child) {
    // The launcher can have a soffice.bin child. Only terminate our own process tree.
    #[cfg(unix)]
    {
        // SAFETY: process_group(0) gave this unreaped child a fresh group with its PID.
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        use std::os::windows::process::CommandExt;
        let _ = Command::new(PathBuf::from(root).join("System32/taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x08000000)
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_input_is_refused_before_starting_the_converter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.ppt");
        fs::File::create(&path).unwrap().set_len(LIMIT + 1).unwrap();
        assert_eq!(
            crate::host::Host::default().open(&path).unwrap_err(),
            tr(TOO_LARGE)
        );
        let (_tx, rx) = mpsc::channel();
        let err = convert(&dir.path().join("missing"), &path, &rx, TIMEOUT).unwrap_err();
        assert_eq!(err.to_string(), tr(TOO_LARGE));
    }

    #[cfg(unix)]
    #[test]
    fn conversion_rejects_empty_and_invalid_results_and_terminates_its_own_process() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slides.ppt");
        fs::write(&path, "slides").unwrap();
        let program = dir.path().join("soffice");
        let (tx, rx) = mpsc::channel();
        for script in [
            "exit 0",
            "touch source.pptx",
            "echo invalid > source.pptx",
            "exit 1",
        ] {
            fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
            let err = convert(&program, &path, &rx, TIMEOUT).unwrap_err();
            assert_eq!(err.to_string(), tr(FAILED));
        }
        fs::write(
            &program,
            "#!/bin/sh\necho \"$PWD\" > \"$0.cwd\"\nsleep 30\n",
        )
        .unwrap();
        let err = convert(&program, &path, &rx, Duration::from_millis(200)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        let marker = program.with_extension("cwd");
        let temp = fs::read_to_string(&marker).unwrap();
        assert!(!Path::new(temp.trim()).exists());
        fs::remove_file(&marker).unwrap();
        let start = Instant::now();
        let cancellation = thread::spawn(move || {
            while !marker.exists() && start.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(10));
            }
            assert!(marker.exists());
            drop(tx);
        });
        let err = convert(&program, &path, &rx, TIMEOUT).unwrap_err();
        cancellation.join().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(fs::read(path).unwrap(), b"slides");
    }
}
