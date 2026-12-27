use std::fmt;

/// Why a change or a calculation was refused. Nothing is applied when one is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The resulting state would break these rules.
    Invalid(Vec<String>),
    /// The document moved on since the caller last read it.
    Conflict {
        expected: u64,
        actual: u64,
    },
    /// Peer allocations form a loop; the path starts and ends on the same object.
    Loop(Vec<String>),
    /// No exchange rate for these currencies in the version and period.
    MissingRate(Vec<String>),
    NotFound(String),
    /// A run would break cost into more parts than memory can be expected to hold.
    TooDetailed {
        rule: String,
    },
    /// An amount left the range the engine can hold.
    Overflow,
}

impl Error {
    pub fn invalid(message: impl Into<String>) -> Self {
        Error::Invalid(vec![message.into()])
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(problems) => write!(f, "{}", problems.join("\n")),
            Error::Conflict { expected, actual } => write!(
                f,
                "the document changed: expected revision {expected}, found {actual}"
            ),
            Error::Loop(path) => {
                write!(f, "peer allocations form a loop: {}", path.join(" → "))
            }
            Error::MissingRate(list) => {
                write!(f, "missing exchange rate for {}", list.join(", "))
            }
            Error::NotFound(what) => write!(f, "{what} does not exist"),
            Error::TooDetailed { rule } => write!(
                f,
                "allocation rule \"{rule}\" would break cost into too many parts; match or follow \
                 a dimension with fewer values, or group the targets"
            ),
            Error::Overflow => write!(f, "an amount is too large to calculate exactly"),
        }
    }
}

impl std::error::Error for Error {}
