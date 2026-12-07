use std::fmt;

#[derive(Debug, Eq, PartialEq)]
pub enum LlmError {
    Configuration(String),
    Connection { provider: &'static str },
    Timeout { provider: &'static str },
    HttpStatus { provider: &'static str, status: u16 },
    InvalidResponse { provider: &'static str },
    Cancelled,
}

impl fmt::Display for LlmError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(message) => formatter.write_str(message),
            Self::Connection { provider } => {
                write!(formatter, "could not connect to the {provider} endpoint")
            }
            Self::Timeout { provider } => {
                write!(formatter, "request to the {provider} endpoint timed out")
            }
            Self::HttpStatus { provider, status } => {
                write!(formatter, "{provider} returned HTTP status {status}")
            }
            Self::InvalidResponse { provider } => {
                write!(formatter, "{provider} returned an invalid response")
            }
            Self::Cancelled => formatter.write_str("generation was cancelled"),
        }
    }
}

impl std::error::Error for LlmError {}
