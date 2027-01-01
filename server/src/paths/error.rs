//! Error type returned when a download directory fails validation or cannot be used.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirError {
    /// Not absolute, empty, contains NUL or a `..` component.
    Invalid(String),
    /// Outside the authorized roots (or outside the token allowed dirs).
    NotAllowed,
    /// The directory exists but cannot be created/canonicalized.
    Unavailable(String),
}

impl DirError {
    pub fn code(&self) -> &'static str {
        match self {
            DirError::Invalid(_) => "invalid_dir",
            DirError::NotAllowed => "dir_not_allowed",
            DirError::Unavailable(_) => "dir_unavailable",
        }
    }

    pub fn message(&self) -> String {
        match self {
            DirError::Invalid(reason) => format!("下载目录无效：{reason}"),
            DirError::NotAllowed => {
                "下载目录不在 fnOS 授权目录范围内，或允许的目录不包含它。".to_string()
            }
            DirError::Unavailable(reason) => format!("无法创建或访问下载目录：{reason}"),
        }
    }
}
