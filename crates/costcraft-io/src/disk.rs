//! Reading with a limit, and writing beside the target before replacing it.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::Error;

pub(crate) fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let path = PathBuf::from(path);
    move |source| Error::File { path, source }
}

pub(crate) fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    let file = File::open(path).map_err(file_error(path))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(file_error(path))?;
    if bytes.len() as u64 > limit {
        return Err(Error::Format(format!(
            "{} is larger than {} MiB",
            path.display(),
            limit >> 20
        )));
    }
    Ok(bytes)
}

/// A complete, synced file in the folder of `path`, for [`commit`] to put in place.
pub(crate) fn stage<T>(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<T, Error>,
) -> Result<(NamedTempFile, T), Error> {
    let folder = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let temp = tempfile::Builder::new()
        .prefix(".costcraft-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(file_error(path))?;
    let mut out = BufWriter::with_capacity(1 << 18, temp.reopen().map_err(file_error(path))?);
    let value = write(&mut out)?;
    out.flush()
        .and_then(|()| out.get_ref().sync_all())
        .map_err(file_error(path))?;
    Ok((temp, value))
}

/// Replaces `path`. The old file stays as it was if this fails.
pub(crate) fn commit(temp: NamedTempFile, path: &Path) -> Result<(), Error> {
    temp.persist(path)
        .map(drop)
        .map_err(|e| file_error(path)(e.error))
}

/// Like [`commit`], and fails when `path` exists.
pub(crate) fn commit_new(temp: NamedTempFile, path: &Path) -> Result<(), Error> {
    temp.persist_noclobber(path)
        .map(drop)
        .map_err(|e| file_error(path)(e.error))
}
