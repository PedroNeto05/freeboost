//! Escrita atômica dos arquivos do jogo: grava um temporário na mesma pasta e troca com
//! `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`. O arquivo nunca fica pela
//! metade (queda de energia, app fechado no meio). Imediatamente antes da troca, `recheck` confere
//! de novo o caminho (sem link/junção) e o conteúdo, para encurtar a janela de TOCTOU.

use std::io::{self, Write};
use std::path::Path;

use rust_i18n::t;

use windows::Win32::Storage::FileSystem::{
    MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::HSTRING;

use crate::error::{AppError, AppResult};

/// Substitui `path` por `contents`. `recheck` roda depois de gravar o temporário e antes da troca;
/// se falhar, nada muda (o temporário é apagado).
pub fn atomic_replace(path: &Path, contents: &[u8], recheck: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    swap_in(
        path,
        contents,
        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        recheck,
    )
}

/// Como `atomic_replace`, para um arquivo que não existe: se ele aparecer no meio, não é sobrescrito.
pub fn atomic_create(path: &Path, contents: &[u8], recheck: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    swap_in(path, contents, MOVEFILE_WRITE_THROUGH, recheck)
}

fn swap_in(
    path: &Path,
    contents: &[u8],
    flags: MOVE_FILE_FLAGS,
    recheck: impl FnOnce() -> AppResult<()>,
) -> AppResult<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(AppError::Msg(t!("cs2bench.write.invalidPath").into_owned()));
    };
    let (tmp, mut file) = (0..=999)
        .find_map(|attempt| {
            let mut temp_name = name.to_os_string();
            temp_name.push(format!(".freeboost-{}", std::process::id()));
            if attempt > 0 {
                temp_name.push(format!("-{attempt}"));
            }
            temp_name.push(".tmp");
            let tmp = dir.join(temp_name);
            // Não abrimos nem apagamos um nome que já existe, mesmo que pareça um temporário nosso.
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(file) => Some(Ok((tmp, file))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        })
        .unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))?;
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    let result = written.map_err(AppError::from).and_then(|()| recheck()).and_then(|()| {
        // SAFETY: dois caminhos válidos terminados em NUL (HSTRING).
        unsafe { MoveFileExW(&HSTRING::from(tmp.as_os_str()), &HSTRING::from(path.as_os_str()), flags) }.map_err(|e| {
            // Caminho completo só no log; a tela mostra só o nome do arquivo (sem o SteamID).
            eprintln!("cs2bench: falha ao gravar {}: {e}", path.display());
            AppError::Msg(t!("cs2bench.write.failed", file = name.to_string_lossy(), error = e).into_owned())
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::TempDir;

    fn temp_dir(tag: &str) -> TempDir {
        TempDir::new(&format!("fsio-{tag}"))
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn replaces_the_whole_file_and_leaves_no_temp() {
        let dir = temp_dir("ok");
        let f = dir.join("cs2_video.txt");
        std::fs::write(&f, "antigo antigo antigo\n").unwrap();
        atomic_replace(&f, b"novo\n", || Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "novo\n");
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn failed_recheck_changes_nothing() {
        let dir = temp_dir("recheck");
        let f = dir.join("cs2_video.txt");
        std::fs::write(&f, "original\n").unwrap();
        let err = atomic_replace(&f, b"novo\n", || Err(AppError::Msg("mudou".into()))).unwrap_err();
        assert!(err.to_string().contains("mudou"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "original\n");
        assert!(leftovers(&dir).is_empty());
    }
}
