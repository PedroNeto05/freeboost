//! Salvar a CFG exportada pelo configurador do CS2 onde o usuário escolher.
//!
//! - O diálogo "Salvar como" é aberto aqui: a tela nunca passa um caminho para o backend.
//! - Nunca dentro da Steam/CS2 (`safety::ensure_path_allowed` + as pastas reais da Steam) e nunca por cima
//!   do arquivo importado. Sem exceção nova à regra anti-cheat: quem copia para a pasta `cfg` é o usuário.
//! - O conteúdo da CFG nunca vai para log.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

use rust_i18n::t;
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::core::HSTRING;

use crate::cs2bench::fsio;
use crate::error::{AppError, AppResult};
use crate::safety;

/// O configurador lê até 1 MiB e pode acrescentar o bloco dele.
const MAX_SIZE: usize = 1024 * 1024 + 64 * 1024;

fn refused(key: &str) -> AppError {
    AppError::Msg(t!(key).into_owned())
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_))) {
        return text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
    }
    text.into_owned()
}

fn drive_letter(path: &Path) -> Option<u8> {
    match path.components().next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter),
            _ => None,
        },
        _ => None,
    }
}

fn is_local_disk(letter: u8) -> bool {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    let root = HSTRING::from(format!("{}:\\", char::from(letter)));
    // SAFETY: a raiz da unidade é terminada em NUL e tem a barra final.
    matches!(unsafe { GetDriveTypeW(&root) }, DRIVE_REMOVABLE | DRIVE_FIXED)
}

fn inside(path: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| display_path(p).to_lowercase().replace('/', "\\");
    let folder = lower(folder);
    let folder = folder.trim_end_matches('\\');
    lower(path)
        .strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Caminho real onde dá para gravar: `.cfg` em disco local, fora da Steam/CS2 (mesmo por junção).
fn check_target(path: &Path, steam: &[PathBuf]) -> AppResult<PathBuf> {
    check_target_with(path, steam, |dir| std::fs::canonicalize(dir))
}

fn check_target_with(
    path: &Path,
    steam: &[PathBuf],
    canonicalize: impl FnOnce(&Path) -> io::Result<PathBuf>,
) -> AppResult<PathBuf> {
    let plain = drive_letter(path).is_some()
        && path.is_absolute()
        && path
            .components()
            .skip(1)
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    let name = path.file_name().and_then(|n| n.to_str());
    let (Some(name), Some(dir), true) = (name, path.parent(), plain) else {
        return Err(refused("games.cfgExport.invalidName"));
    };
    // `:` seria um fluxo alternativo (ADS) de outro arquivo.
    if name.len() <= 4 || name.contains(':') || !name.to_ascii_lowercase().ends_with(".cfg") {
        return Err(refused("games.cfgExport.invalidName"));
    }

    let protected =
        |p: &Path| safety::ensure_path_allowed(&p.to_string_lossy()).is_err() || steam.iter().any(|s| inside(p, s));
    if protected(path) {
        return Err(refused("games.cfgExport.protectedFolder"));
    }
    let real_dir = canonicalize(dir)?;
    if !drive_letter(&real_dir).is_some_and(is_local_disk) || !real_dir.is_absolute() {
        return Err(refused("games.cfgExport.invalidName"));
    }
    let real = real_dir.join(name);
    if protected(&real)
        || steam
            .iter()
            .any(|s| std::fs::canonicalize(s).is_ok_and(|root| inside(&real, &root)))
    {
        return Err(refused("games.cfgExport.protectedFolder"));
    }
    Ok(real)
}

fn check_original(target: &Path, contents: &[u8], original: Option<&[u8]>) -> AppResult<bool> {
    // Um link no lugar do arquivo poderia apontar para qualquer lugar.
    let existing = match std::fs::symlink_metadata(target) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Err(refused("games.cfgExport.invalidName")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    // O arquivo escolhido é o que foi importado (mesmo conteúdo) e mudaria: fica como está.
    if let Some(original) = original
        && existing.len() == original.len() as u64
        && contents != original
        && std::fs::read(target)? == original
    {
        return Err(refused("games.cfgExport.sameAsOriginal"));
    }
    Ok(true)
}

fn save_to(path: &Path, contents: &[u8], original: Option<&[u8]>, steam: &[PathBuf]) -> AppResult<PathBuf> {
    if contents.len() > MAX_SIZE {
        return Err(refused("games.cfgExport.tooLarge"));
    }
    let target = check_target(path, steam)?;
    let existing = check_original(&target, contents, original)?;
    let recheck = || {
        if check_target(path, steam)? != target {
            return Err(refused("games.cfgExport.invalidName"));
        }
        check_original(&target, contents, original)?;
        Ok(())
    };
    let write = if existing {
        fsio::atomic_replace
    } else {
        fsio::atomic_create
    };
    write(&target, contents, recheck).map_err(|e| match e {
        AppError::Io(e) => AppError::Msg(t!("games.cfgExport.writeFailed", error = e).into_owned()),
        other => other,
    })?;
    Ok(target)
}

fn save_with_steam(
    path: &Path,
    contents: &[u8],
    original: Option<&[u8]>,
    steam: Option<&steamlocate::SteamDir>,
) -> AppResult<PathBuf> {
    let folders = steam.map_or_else(Vec::new, |steam| {
        let mut folders = steam.library_paths().unwrap_or_default();
        folders.push(steam.path().to_path_buf());
        folders
    });
    save_to(path, contents, original, &folders)
}

/// Abre o "Salvar como" e grava. `None` = o usuário cancelou.
#[tauri::command]
pub async fn cs2_cfg_save(
    app: AppHandle,
    window: WebviewWindow,
    suggested_name: String,
    contents: Vec<u8>,
    original: Option<Vec<u8>>,
) -> AppResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        // Só o nome: nada de pasta vinda da tela.
        let name = suggested_name.rsplit(['\\', '/']).next().unwrap_or_default();
        let Some(picked) = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_file_name(name)
            .add_filter("CFG", &["cfg"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|_| refused("games.cfgExport.invalidName"))?;
        let steam = steamlocate::SteamDir::locate().ok();
        let saved = save_with_steam(&path, &contents, original.as_deref(), steam.as_ref())?;
        Ok(Some(display_path(&saved)))
    })
    .await
    .map_err(|e| AppError::Msg(t!("games.cfgExport.writeFailed", error = e).into_owned()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::tests::{make_junction, real_temp_dir};

    #[test]
    fn refuses_a_drive_path_that_resolves_to_unc() {
        let err = check_target_with(Path::new(r"Z:\player.cfg"), &[], |_| {
            Ok(PathBuf::from(r"\\?\UNC\server\share"))
        })
        .unwrap_err();
        assert_eq!(err.to_string(), refused("games.cfgExport.invalidName").to_string());
    }

    #[test]
    fn refuses_the_root_of_a_secondary_steam_library() {
        let dir = real_temp_dir("cfg-export-secondary");
        let steam = dir.join("cliente");
        let library = dir.join("jogos");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(library.join("steamapps")).unwrap();
        let manifest = steam.join(r"steamapps\libraryfolders.vdf");
        std::fs::write(
            &manifest,
            format!(
                r#""libraryfolders" {{ "0" {{ "path" "{}" }} }}"#,
                library.display().to_string().replace('\\', r"\\")
            ),
        )
        .unwrap();
        let steam = steamlocate::SteamDir::from_dir(&steam).unwrap();
        assert_eq!(steam.library_paths().unwrap(), std::slice::from_ref(&library));

        let target = library.join("player.cfg");
        let result = save_with_steam(&target, b"new", None, Some(&steam));
        let created = target.exists();
        let alias = dir.join("atalho");
        make_junction(&alias, &library);
        assert!(save_with_steam(&alias.join("aliased.cfg"), b"new", None, Some(&steam)).is_err());
        assert!(!library.join("aliased.cfg").exists());
        std::fs::remove_dir(&alias).unwrap();
        std::fs::remove_file(manifest).unwrap();
        assert!(save_with_steam(&steam.path().join("other.cfg"), b"new", None, Some(&steam)).is_err());
        assert!(save_with_steam(&library.join(r"steamapps\other.cfg"), b"new", None, Some(&steam)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            refused("games.cfgExport.protectedFolder").to_string()
        );
        assert!(!created);
    }

    #[test]
    fn saves_without_overwriting_a_preexisting_temporary_file() {
        let dir = real_temp_dir("cfg-export-temp-collision");
        let target = dir.join("player.cfg");
        let tmp = target.with_extension(format!("cfg.freeboost-{}.tmp", std::process::id()));
        std::fs::write(&target, b"original").unwrap();
        std::fs::write(&tmp, b"preexistente").unwrap();
        let permissions = std::fs::metadata(&tmp).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        std::fs::set_permissions(&tmp, readonly).unwrap();
        let result = save_to(&target, b"novo", None, &[]);
        let left = std::fs::read(&tmp);
        let saved = std::fs::read(&target).unwrap();
        std::fs::set_permissions(&tmp, permissions).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        result.unwrap();
        assert_eq!(left.unwrap(), b"preexistente");
        assert_eq!(saved, b"novo");
    }

    #[test]
    fn refuses_an_export_name_with_no_stem() {
        let dir = real_temp_dir("cfg-export-empty-stem");
        let result = save_to(&dir.join(".CFG"), b"x", None, &[]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            refused("games.cfgExport.invalidName").to_string()
        );
    }

    #[test]
    fn saves_a_new_file_and_leaves_no_temp() {
        let dir = real_temp_dir("cfg-export");
        let target = dir.join("minhacfg-freeboost.cfg");
        let saved = save_to(&target, b"a \"1\"\r\n\xE7", Some(b"a \"0\"\r\n"), &[]).unwrap();
        assert_eq!(display_path(&saved), target.to_string_lossy());
        assert_eq!(std::fs::read(&target).unwrap(), b"a \"1\"\r\n\xE7");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // Um export anterior (outro conteúdo) pode ser substituído: o diálogo do Windows já perguntou.
        save_to(&target, b"novo", Some(b"a \"0\"\r\n"), &[]).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"novo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn never_replaces_the_imported_file() {
        let dir = real_temp_dir("cfg-export-original");
        let original = dir.join("minhacfg.cfg");
        std::fs::write(&original, b"antigo").unwrap();
        assert!(save_to(&original, b"mudado", Some(b"antigo"), &[]).is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"antigo");
        // Sem mudança nenhuma, gravar o mesmo conteúdo não perde nada.
        save_to(&original, b"antigo", Some(b"antigo"), &[]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_steam_cs2_and_odd_paths() {
        let dir = real_temp_dir("cfg-export-refused");
        // Steam instalada numa pasta sem "steam" no nome.
        let steam = dir.join("jogos");
        std::fs::create_dir_all(steam.join("userdata")).unwrap();
        let library = dir.join(r"steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg");
        std::fs::create_dir_all(&library).unwrap();
        for path in [
            steam.join(r"userdata\x.cfg"),
            steam.join("x.cfg"),
            library.join("x.cfg"),
            library.join("autoexec.cfg"),
        ] {
            assert!(
                save_to(&path, b"x", None, std::slice::from_ref(&steam)).is_err(),
                "{}",
                path.display()
            );
            assert!(!path.exists());
        }
        // Junção que leva para dentro da pasta protegida.
        let link = dir.join("atalho");
        make_junction(&link, &library);
        assert!(save_to(&link.join("x.cfg"), b"x", None, &[]).is_err());
        assert!(!library.join("x.cfg").exists());

        for bad in [
            dir.join("x.txt"),
            dir.join("x.cfg:stream.cfg"),
            dir.join(r"..\x.cfg"),
            PathBuf::from(r"\\localhost\c$\x.cfg"),
            PathBuf::from("x.cfg"),
        ] {
            assert!(save_to(&bad, b"x", None, &[]).is_err(), "{}", bad.display());
        }
        assert!(save_to(&dir.join("big.cfg"), &vec![b'x'; MAX_SIZE + 1], None, &[]).is_err());
        // A pasta vizinha com o mesmo começo de nome não é a Steam.
        save_to(&dir.join("jogos-x.cfg"), b"x", None, &[steam]).unwrap();
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
