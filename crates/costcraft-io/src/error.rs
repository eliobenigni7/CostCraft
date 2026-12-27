use std::fmt;
use std::path::PathBuf;

use costcraft_core::Reject;

#[derive(Debug)]
pub enum Error {
    File {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The file is damaged, or not what it claims to be.
    Format(String),
    /// The file on disk is no longer the one that was opened: saving would lose those changes.
    ChangedOnDisk(PathBuf),
    /// The import needs an answer or a correction. Nothing was imported.
    Import(String),
    /// Rows that could not be read. Nothing was imported.
    Unreadable(Vec<Reject>),
    Core(costcraft_core::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::File { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Format(message) | Error::Import(message) => write!(f, "{message}"),
            Error::ChangedOnDisk(path) => write!(
                f,
                "{} was changed by someone else since it was opened",
                path.display()
            ),
            Error::Unreadable(rows) => {
                write!(f, "{} rows cannot be read", rows.len())?;
                for reject in rows.iter().take(10) {
                    write!(f, "\nrow {}: {}", reject.row, reject.reason)?;
                }
                if rows.len() > 10 {
                    write!(f, "\nand {} more", rows.len() - 10)?;
                }
                Ok(())
            }
            Error::Core(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<costcraft_core::Error> for Error {
    fn from(error: costcraft_core::Error) -> Self {
        Error::Core(error)
    }
}
