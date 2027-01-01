use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

impl ValidationIssue {
    pub(crate) fn new(
        code: &'static str,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationErrors {
    pub issues: Vec<ValidationIssue>,
}

impl ValidationErrors {
    pub(crate) fn new(issues: Vec<ValidationIssue>) -> Self {
        Self { issues }
    }

    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                formatter.write_str("\n")?;
            }
            write!(
                formatter,
                "{} at {}: {}",
                issue.code, issue.path, issue.message
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

#[derive(Debug)]
pub enum ManifestError {
    InputTooLarge { actual: usize, maximum: usize },
    Yaml(String),
    Invalid(ValidationErrors),
    Canonicalization(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTooLarge { actual, maximum } => {
                write!(
                    formatter,
                    "manifest is {actual} bytes; maximum is {maximum}"
                )
            }
            Self::Yaml(message) => write!(formatter, "invalid YAML manifest: {message}"),
            Self::Invalid(errors) => write!(formatter, "invalid Factory Manifest: {errors}"),
            Self::Canonicalization(message) => {
                write!(
                    formatter,
                    "failed to canonicalize Factory Manifest: {message}"
                )
            }
        }
    }
}

impl std::error::Error for ManifestError {}

impl From<ValidationErrors> for ManifestError {
    fn from(value: ValidationErrors) -> Self {
        Self::Invalid(value)
    }
}
