//! Lixeira via Shell API (SHQueryRecycleBinW / SHEmptyRecycleBinW).

use windows::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::PCWSTR;

/// (bytes, itens) na Lixeira de todas as unidades.
pub(crate) fn query() -> (u64, u64) {
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    // SAFETY: `info` é válido e cbSize está preenchido; raiz nula = todas as unidades.
    match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) } {
        Ok(()) => (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64),
        Err(_) => (0, 0),
    }
}

/// Esvazia a Lixeira sem confirmação, sem UI de progresso e sem som.
pub(crate) fn empty() -> Result<(), String> {
    if !needs_empty(query()) {
        return Ok(());
    }
    // SAFETY: hwnd nulo e raiz nula (todas as unidades) são aceitos pela API.
    unsafe {
        SHEmptyRecycleBinW(
            None,
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    }
    .map_err(|e| rust_i18n::t!("cleanup.recycleBinFailed", error = e.message()).into_owned())
}

/// Há o que esvaziar? Vale o número de itens: arquivos e pastas vazios ocupam 0 bytes.
fn needs_empty((_bytes, items): (u64, u64)) -> bool {
    items > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bin_with_only_empty_items_is_still_emptied() {
        assert!(needs_empty((0, 3)));
        assert!(needs_empty((10, 1)));
        assert!(!needs_empty((0, 0)));
    }
}
