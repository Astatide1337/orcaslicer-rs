use std::fmt;

/// Errors of the configuration layer (upstream's `ConfigurationError` family).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Configuration(String),
    UnknownOption(String),
    NoDefinition(String),
    BadType(String),
    BadValue(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(m) | Self::BadType(m) | Self::BadValue(m) => f.write_str(m),
            Self::UnknownOption(k) => write!(f, "Unknown option exception: {k}"),
            Self::NoDefinition(k) => write!(f, "No definition exception: {k}"),
        }
    }
}

impl std::error::Error for ConfigError {}
