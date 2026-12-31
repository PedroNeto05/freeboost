use std::fmt;

use rust_i18n::t;
use serde::{Serialize, Serializer};

/// Erro único da aplicação. Serializado para o frontend como string, no idioma atual
/// (`i18n::set_locale`): o texto é montado com `t!` na hora de virar string, nunca antes.
/// `Msg` carrega um texto já pronto: crie-o com `t!` (ver docs/i18n.md), não com texto fixo.
#[derive(Debug)]
pub enum AppError {
    Msg(String),
    Io(std::io::Error),
    NeedsAdmin,
    AntiCheatProtected(String),
    NotFound(String),
    Cancelled,
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Msg(msg) => f.write_str(msg),
            AppError::Io(e) => f.write_str(&t!("common.errors.io", error = e)),
            AppError::NeedsAdmin => f.write_str(&t!("common.errors.needsAdmin")),
            AppError::AntiCheatProtected(detail) => {
                f.write_str(&t!("common.errors.antiCheatProtected", detail = detail))
            }
            AppError::NotFound(what) => f.write_str(&t!("common.errors.notFound", what = what)),
            AppError::Cancelled => f.write_str(&t!("common.errors.cancelled")),
        }
    }
}

impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AppError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e)
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl From<String> for AppError {
    fn from(s: String) -> Self {
        AppError::Msg(s)
    }
}

impl From<&str> for AppError {
    fn from(s: &str) -> Self {
        AppError::Msg(s.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
