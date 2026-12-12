use std::fmt;

#[derive(Debug, Eq, PartialEq)]
pub enum LlmError {
    Configuration(String),
    Connection { provider: &'static str },
    Timeout { provider: &'static str },
    HttpStatus { provider: &'static str, status: u16 },
    InvalidResponse { provider: &'static str },
    InvalidModel,
    UnsupportedChatTemplate,
    NativeUnavailable,
    NativeBusy,
    NativeOutOfMemory,
    NativeDecode,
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
            Self::InvalidModel => formatter.write_str("could not load the GGUF model; check the file, model architecture, and available memory"),
            Self::UnsupportedChatTemplate => formatter.write_str("the selected model does not support this chat template or thinking mode"),
            Self::NativeUnavailable => formatter.write_str("native inference worker is unavailable"),
            Self::NativeBusy => formatter.write_str("native inference is busy; try again after the current request"),
            Self::NativeOutOfMemory => formatter.write_str("insufficient memory for this native model or context"),
            Self::NativeDecode => formatter.write_str("native inference could not decode the current token batch"),
        }
    }
}

impl std::error::Error for LlmError {}
