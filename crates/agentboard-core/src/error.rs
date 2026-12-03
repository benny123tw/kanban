//! 錯誤型別：只用字串欄位，之後好映射成 UniFFI 的 error enum。

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardError {
    Io(String),
    /// 找不到任務或 session
    NotFound(String),
    /// 輸入不合法
    Invalid(String),
    /// 由 cwd 推不出唯一的 session；附候選清單
    Ambiguous { message: String, candidates: Vec<String> },
}

impl fmt::Display for BoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoardError::Io(m) => write!(f, "檔案錯誤：{m}"),
            BoardError::NotFound(m) => write!(f, "找不到：{m}"),
            BoardError::Invalid(m) => write!(f, "輸入不合法：{m}"),
            BoardError::Ambiguous { message, candidates } => {
                write!(f, "{message}")?;
                for c in candidates {
                    write!(f, "\n  - {c}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for BoardError {}

impl From<std::io::Error> for BoardError {
    fn from(e: std::io::Error) -> Self {
        BoardError::Io(e.to_string())
    }
}
