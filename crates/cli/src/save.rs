//! Stage document writes beside the destination. Keep the suffix for format selection
//! and the directory for relative links, then publish in one rename.

use std::fs;
use std::path::{Path, PathBuf};

use crate::engines::Doc;
use crate::error::CliError;

fn destination(path: &Path) -> Result<PathBuf, CliError> {
    match path.symlink_metadata() {
        Ok(info) if info.is_symlink() => {
            // Follow an existing link, never replace it or create its missing target.
            let target = path.canonicalize()?;
            let suffix = |p: &Path| p.extension().map(|s| s.to_ascii_lowercase());
            if suffix(&target) != suffix(path) {
                return Err(CliError::new(
                    "invalid_path",
                    "the link and target have different file extensions",
                ));
            }
            if !target.is_file() {
                return Err(CliError::new(
                    "io",
                    format!("{}: not a regular file", path.display()),
                ));
            }
            Ok(target)
        }
        Ok(info) if !info.is_file() => Err(CliError::new(
            "io",
            format!("{}: not a regular file", path.display()),
        )),
        Ok(_) => Ok(path.to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
                && !parent.is_dir()
            {
                return Err(CliError::new(
                    "not_found",
                    format!(
                        "{}: folder {} does not exist",
                        path.display(),
                        parent.display()
                    ),
                ));
            }
            Ok(path.to_owned())
        }
        Err(e) => Err(e.into()),
    }
}

/// Export and --out promise a separate copy. Resolve aliases before calling any writer.
pub fn check_copy(source: &Path, target: &Path) -> Result<(), CliError> {
    let target = destination(target)?;
    if !target.try_exists()? {
        return Ok(());
    }
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        let (a, b) = (source.metadata()?, target.metadata()?);
        a.dev() == b.dev() && a.ino() == b.ino()
    };
    #[cfg(not(unix))]
    let same = source.canonicalize()? == target.canonicalize()?;
    if same {
        return Err(
            CliError::new("invalid_path", "the output points to the input file")
                .suggest("choose a different destination"),
        );
    }
    Ok(())
}

fn atomic(
    path: &Path,
    overwrite: bool,
    write: impl FnOnce(&Path) -> Result<(), CliError>,
) -> Result<(), CliError> {
    let requested = path;
    let path = destination(requested)?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut builder = tempfile::Builder::new();
    builder.prefix(".weave-").suffix(&ext);
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        match path.metadata() {
            Ok(info) => Some(fs::Permissions::from_mode(
                info.permissions().mode() & 0o777,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                builder.permissions(fs::Permissions::from_mode(0o666));
                None
            }
            Err(e) => return Err(e.into()),
        }
    };
    let temp = builder.tempfile_in(dir)?.into_temp_path();
    write(&temp).map_err(|mut error| {
        // Some engines quote the full path, others only the basename. The temporary
        // file vanishes on failure, so name the output the caller can actually fix.
        let temporary = temp.to_string_lossy();
        if error.message.contains(temporary.as_ref()) {
            error.message = error
                .message
                .replace(temporary.as_ref(), &requested.to_string_lossy());
        } else if let Some(name) = temp.file_name().and_then(|name| name.to_str()) {
            error.message = error.message.replace(name, &requested.to_string_lossy());
        }
        error
    })?;
    // Some engines themselves use a rename. Sync the final file at this name.
    let file = fs::OpenOptions::new().write(true).open(&temp)?;
    #[cfg(unix)]
    if let Some(mode) = permissions {
        file.set_permissions(mode)?;
    }
    file.sync_all()?;
    drop(file);
    let result = if overwrite {
        temp.persist(&path)
    } else {
        temp.persist_noclobber(&path)
    };
    result.map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            CliError::new("exists", format!("{} already exists", path.display()))
                .suggest("pass --force to replace it")
        } else {
            e.error.into()
        }
    })
}

pub fn create_doc(doc: &mut Doc, path: &Path, force: bool) -> Result<(), CliError> {
    atomic(path, force, |temp| doc.write(temp))
}

pub fn save_doc(doc: &mut Doc, path: &Path) -> Result<(), CliError> {
    atomic(path, true, |temp| doc.write(temp))
}

pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    atomic(path, true, |temp| Ok(fs::write(temp, bytes)?))
}
