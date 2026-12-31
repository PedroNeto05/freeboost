use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::core::{HSTRING, PCWSTR};
#[derive(Debug, Clone, Default)]
pub struct VersionInfo {
    pub description: Option<String>,
    pub product: Option<String>,
    pub company: Option<String>,
}

/// Lê um campo `StringFileInfo` do bloco de versão.
fn version_value(block: &[u8], query: &str) -> Option<(*const u16, u32)> {
    let mut ptr = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: `block` veio de GetFileVersionInfoW; `ptr` passa a apontar para dentro dele.
    let ok = unsafe { VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(query), &mut ptr, &mut len) };
    (ok.as_bool() && !ptr.is_null() && len > 0).then_some((ptr as *const u16, len))
}

pub(crate) fn file_version(path: &str) -> VersionInfo {
    let wide = HSTRING::from(path);
    let name = PCWSTR(wide.as_ptr());
    // SAFETY: caminho terminado em zero; só lê o arquivo.
    let size = unsafe { GetFileVersionInfoSizeW(name, None) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return VersionInfo::default();
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: buffer do tamanho informado.
    if unsafe { GetFileVersionInfoW(name, None, size, block.as_mut_ptr().cast()) }.is_err() {
        return VersionInfo::default();
    }
    let mut langs = Vec::new();
    if let Some((ptr, len)) = version_value(&block, r"\VarFileInfo\Translation") {
        // `len` em bytes: pares (idioma, página de código).
        // SAFETY: VerQueryValueW garante `len` bytes em `ptr`.
        let pairs = unsafe { std::slice::from_raw_parts(ptr, len as usize / 2) };
        langs.extend(
            pairs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| format!("{:04x}{:04x}", p[0], p[1])),
        );
    }
    langs.extend(["040904b0".to_string(), "040904e4".to_string()]);
    let field = |key: &str| {
        langs.iter().find_map(|lang| {
            let (ptr, len) = version_value(&block, &format!(r"\StringFileInfo\{lang}\{key}"))?;
            // SAFETY: nas strings, `len` é em caracteres.
            let text = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            let value = crate::util::from_wide_nul(text).trim().to_string();
            (!value.is_empty()).then_some(value)
        })
    };
    VersionInfo {
        description: field("FileDescription"),
        product: field("ProductName"),
        company: field("CompanyName"),
    }
}
