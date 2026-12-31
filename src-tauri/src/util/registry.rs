//! Helpers de registro (wrapper fino sobre `winreg`), com checagem anti-cheat.

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::*;

use crate::error::{AppError, AppResult};
use crate::safety;

pub(crate) const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
pub(crate) const UNINSTALL_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
/// As bases de "Programas e Recursos": HKLM 64 bits, HKLM 32 bits e HKCU.
pub(crate) const UNINSTALL_BASES: [(Hive, &str); 3] = [
    (Hive::Hklm, UNINSTALL),
    (Hive::Hklm, UNINSTALL_WOW),
    (Hive::Hkcu, UNINSTALL),
];
pub(crate) const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
pub(crate) const RUN_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
pub(crate) const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
pub(crate) const NT_CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
pub(crate) const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
pub(crate) const MACHINE_ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
/// Pacotes Appx/Store instalados do usuário (HKCU; chaves = PackageFullName, valor `DisplayName`).
pub(crate) const APPX_REPO: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// Abre uma chave só para leitura; `None` se não existir ou não puder ser lida.
pub(crate) fn open(hive: Hive, path: &str) -> Option<RegKey> {
    hive.root().open_subkey_with_flags(path, KEY_READ).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hive {
    #[serde(rename = "HKLM")]
    Hklm,
    #[serde(rename = "HKCU")]
    Hkcu,
    #[serde(rename = "HKCR")]
    Hkcr,
}

impl Hive {
    pub fn root(self) -> RegKey {
        RegKey::predef(match self {
            Hive::Hklm => HKEY_LOCAL_MACHINE,
            Hive::Hkcu => HKEY_CURRENT_USER,
            Hive::Hkcr => HKEY_CLASSES_ROOT,
        })
    }

    /// Nome usado por `reg.exe` (ex.: `HKLM`).
    pub fn short(self) -> &'static str {
        match self {
            Hive::Hklm => "HKLM",
            Hive::Hkcu => "HKCU",
            Hive::Hkcr => "HKCR",
        }
    }
}

/// Valor de registro tipado (os tipos que os tweaks usam).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum RegData {
    Dword(u32),
    Qword(u64),
    Sz(String),
    ExpandSz(String),
}

/// Erro de E/S do registro: sem permissão vira `NeedsAdmin`.
pub(crate) fn map_err(e: std::io::Error) -> AppError {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        AppError::NeedsAdmin
    } else {
        AppError::Io(e)
    }
}

/// Valor lido: `Err(tipo)` quando existe, mas num tipo que `RegData` não representa (binário, multi-string...).
type Typed = Result<RegData, RegType>;

fn read_typed(hive: Hive, path: &str, name: &str) -> AppResult<Option<Typed>> {
    let key = match hive.root().open_subkey_with_flags(path, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(map_err(e)),
    };
    let raw = match key.get_raw_value(name) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(map_err(e)),
    };
    let data = match raw.vtype {
        REG_DWORD => RegData::Dword(key.get_value::<u32, _>(name).map_err(map_err)?),
        REG_QWORD => RegData::Qword(key.get_value::<u64, _>(name).map_err(map_err)?),
        REG_SZ => RegData::Sz(key.get_value::<String, _>(name).map_err(map_err)?),
        REG_EXPAND_SZ => RegData::ExpandSz(key.get_value::<String, _>(name).map_err(map_err)?),
        other => return Ok(Some(Err(other))),
    };
    Ok(Some(Ok(data)))
}

/// Lê um valor. `Ok(None)` se a chave ou o valor não existirem — ou se o valor for de um tipo não
/// suportado (só para leitura de estado; antes de gravar por cima use `read_original`).
pub fn read_value(hive: Hive, path: &str, name: &str) -> AppResult<Option<RegData>> {
    Ok(read_typed(hive, path, name)?.and_then(Result::ok))
}

/// Lê o valor original que vai para o backup antes de gravar por cima. Um valor de tipo não suportado
/// é erro: tratá-lo como "não existia" faria o reverter apagá-lo (o original se perderia).
pub fn read_original(hive: Hive, path: &str, name: &str) -> AppResult<Option<RegData>> {
    match read_typed(hive, path, name)? {
        None => Ok(None),
        Some(Ok(v)) => Ok(Some(v)),
        Some(Err(vtype)) => Err(AppError::Msg(
            t!(
                "common.errors.unsupportedRegValue",
                path = format!("{}\\{path}\\{name}", hive.short()),
                kind = format!("{vtype:?}")
            )
            .into_owned(),
        )),
    }
}

/// Escreve um valor (cria a chave se necessário).
pub fn write_value(hive: Hive, path: &str, name: &str, data: &RegData) -> AppResult<()> {
    safety::ensure_registry_allowed(path)?;
    let (key, _) = hive.root().create_subkey(path).map_err(map_err)?;
    match data {
        RegData::Dword(v) => key.set_value(name, v),
        RegData::Qword(v) => key.set_value(name, v),
        RegData::Sz(v) => key.set_value(name, v),
        RegData::ExpandSz(v) => {
            let mut raw = key.get_raw_value(name).unwrap_or(winreg::RegValue {
                bytes: Vec::new().into(),
                vtype: REG_EXPAND_SZ,
            });
            let wide: Vec<u8> = v
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(|c| c.to_le_bytes())
                .collect();
            raw.bytes = wide.into();
            raw.vtype = REG_EXPAND_SZ;
            key.set_raw_value(name, &raw)
        }
    }
    .map_err(map_err)
}

/// Apaga um valor. Não falha se ele não existir.
pub fn delete_value(hive: Hive, path: &str, name: &str) -> AppResult<()> {
    safety::ensure_registry_allowed(path)?;
    let key = match hive.root().open_subkey_with_flags(path, KEY_SET_VALUE) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(map_err(e)),
    };
    match key.delete_value(name) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(map_err(e)),
    }
}

/// Apaga uma chave vazia sem apagar valores ou subchaves existentes.
pub fn delete_empty_key(hive: Hive, path: &str) -> AppResult<()> {
    safety::ensure_registry_allowed(path)?;
    let root = hive.root();
    let key = match root.open_subkey_with_flags(path, KEY_READ) {
        Ok(key) => key,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(map_err(err)),
    };
    let info = key.query_info().map_err(map_err)?;
    if info.values != 0 || info.sub_keys != 0 {
        return Ok(());
    }
    match root.delete_subkey(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(map_err(err)),
    }
}

/// Apaga uma chave inteira (com subchaves). Não falha se ela não existir.
pub fn delete_key_tree(hive: Hive, path: &str) -> AppResult<()> {
    safety::ensure_registry_allowed(path)?;
    match hive.root().delete_subkey_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(map_err(e)),
    }
}

/// `true` se a chave existir.
pub fn key_exists(hive: Hive, path: &str) -> bool {
    hive.root().open_subkey_with_flags(path, KEY_READ).is_ok()
}

/// `DisplayName` dos programas instalados (chaves Uninstall de HKLM, WOW6432Node e HKCU), em minúsculas,
/// ordenados e sem repetição. Somente leitura.
pub fn installed_program_names() -> Vec<String> {
    let mut out = Vec::new();
    for (hive, path) in UNINSTALL_BASES {
        let Some(key) = open(hive, path) else {
            continue;
        };
        for name in key.enum_keys().filter_map(Result::ok) {
            if let Ok(sub) = key.open_subkey_with_flags(&name, KEY_READ)
                && let Ok(dn) = sub.get_value::<String, _>("DisplayName")
                && !dn.trim().is_empty()
            {
                out.push(dn.to_lowercase());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Exporta uma chave para um arquivo .reg (backup) usando `reg.exe export`.
///
/// O `reg.exe` monta o arquivo num `%TEMP%\REGxxxx.tmp` de nome curto, que outra exportação simultânea
/// (de qualquer processo) pode reutilizar: uma falha ao gravar, ou sai com o conteúdo da outra chave.
/// Por isso cada chamada ganha um `TEMP` só dela, ao lado do destino.
pub fn export_key(hive: Hive, path: &str, file: &std::path::Path) -> AppResult<()> {
    let full = format!("{}\\{}", hive.short(), path);
    let file_s = file.to_string_lossy().to_string();
    let temp = PrivateTemp::beside(file)?;
    crate::util::run_cmd_env(
        "reg.exe",
        &["export", &full, &file_s, "/y"],
        &[("TEMP", temp.0.as_os_str()), ("TMP", temp.0.as_os_str())],
    )
    .map(|_| ())
}

/// Pasta nova ao lado de um arquivo, apagada no Drop.
struct PrivateTemp(std::path::PathBuf);

impl PrivateTemp {
    fn beside(file: &std::path::Path) -> std::io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = file.with_file_name(format!(".reg-tmp-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for PrivateTemp {
    fn drop(&mut self) {
        // Só a pasta que esta chamada criou.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Valor bruto do registro preservando qualquer `dwType` de 32 bits (inclusive acima de `REG_QWORD`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawRegValue {
    pub vtype: u32,
    pub bytes: Vec<u8>,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegQueryValueExW(
        hkey: *mut std::ffi::c_void,
        lpvaluename: *const u16,
        lpreserved: *mut u32,
        lptype: *mut u32,
        lpdata: *mut u8,
        lpcbdata: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: *mut std::ffi::c_void,
        lpvaluename: *const u16,
        reserved: u32,
        dwtype: u32,
        lpdata: *const u8,
        cbdata: u32,
    ) -> i32;
}

pub(crate) fn read_raw_value(key: &RegKey, name: &str) -> std::io::Result<RawRegValue> {
    const ERROR_MORE_DATA: i32 = 234;
    if name.contains('\0') {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut vtype = 0u32;
    let mut len = 0u32;
    // SAFETY: handle aberto de `RegKey`, nome terminado em zero e ponteiros locais válidos.
    let rc = unsafe {
        RegQueryValueExW(
            key.raw_handle(),
            wide.as_ptr(),
            std::ptr::null_mut(),
            &mut vtype,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc));
    }
    loop {
        let mut bytes = vec![0u8; len as usize];
        // SAFETY: `bytes.as_mut_ptr()` é não nulo (mesmo com `len == 0`) e tem `len` bytes graváveis.
        let rc = unsafe {
            RegQueryValueExW(
                key.raw_handle(),
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut vtype,
                bytes.as_mut_ptr(),
                &mut len,
            )
        };
        match rc {
            0 => {
                bytes.truncate(len as usize);
                return Ok(RawRegValue { vtype, bytes });
            }
            ERROR_MORE_DATA => continue,
            _ => return Err(std::io::Error::from_raw_os_error(rc)),
        }
    }
}

pub(crate) fn write_raw_value(key: &RegKey, name: &str, value: &RawRegValue) -> std::io::Result<()> {
    if name.contains('\0') {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let Ok(len) = u32::try_from(value.bytes.len()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let ptr = if value.bytes.is_empty() {
        std::ptr::null()
    } else {
        value.bytes.as_ptr()
    };
    // SAFETY: handle aberto de `RegKey`, nome terminado em zero e `ptr` válido para `len` bytes.
    let rc = unsafe { RegSetValueExW(key.raw_handle(), wide.as_ptr(), 0, value.vtype, ptr, len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(rc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::TempDir;

    /// Chaves próprias do teste em `HKCU\Software\FreeBoostTest`, apagadas no Drop.
    struct Keys(String);

    impl Drop for Keys {
        fn drop(&mut self) {
            let root = Hive::Hkcu.root();
            let _ = root.delete_subkey_all(&self.0);
            let _ = root.delete_subkey(r"Software\FreeBoostTest");
        }
    }

    /// Regressão: exportações simultâneas disputavam o mesmo `REGxxxx.tmp` no `%TEMP%` e falhavam
    /// ("não é possível gravar no arquivo") ou gravavam o conteúdo de outra chave.
    #[test]
    fn concurrent_exports_do_not_mix_up() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let keys = Keys(format!(r"Software\FreeBoostTest\export-{}-{nanos}", std::process::id()));
        let dir = TempDir::new("reg-export");
        std::thread::scope(|scope| {
            for worker in 0..32 {
                let (keys, dir) = (&keys, &dir);
                scope.spawn(move || {
                    let path = format!(r"{}\w{worker}", keys.0);
                    let marker = format!("worker{worker}-{}", "x".repeat(40 * (worker + 1)));
                    let (key, _) = Hive::Hkcu.root().create_subkey(&path).unwrap();
                    key.set_value("Marker", &marker).unwrap();
                    for round in 0..10 {
                        let file = dir.0.join(format!("w{worker}-{round}.reg"));
                        export_key(Hive::Hkcu, &path, &file).unwrap();
                        let bytes = std::fs::read(&file).unwrap();
                        let wide: Vec<u16> = bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_le_bytes(*c))
                            .collect();
                        let text = String::from_utf16_lossy(&wide);
                        assert!(
                            text.contains(&format!(r"\w{worker}]")) && text.contains(&marker),
                            "{text}"
                        );
                    }
                });
            }
        });
        // Só os .reg: as pastas temporárias de cada exportação saíram.
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 32 * 10);
    }
}
