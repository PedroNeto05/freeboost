use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::{CompleteBlock, Entry, is_protected};
use crate::cleanup::fsutil;
use crate::repair::paths::local_parts;
use crate::{safety, util::expand_env};

mod formats;

pub(super) struct Command {
    pub exe: String,
    pub args: String,
    pub msi: bool,
}

/// O caminho do executável termina onde começam os argumentos, inclusive quando uma pasta tem `.exe` no nome.
pub(crate) fn split(raw: &str) -> Option<(String, &str)> {
    let raw = raw.trim();
    if raw.contains('\0') {
        return None;
    }
    let (exe, tail) = if let Some(quoted) = raw.strip_prefix('"') {
        quoted.split_once('"')?
    } else {
        let lower = raw.to_ascii_lowercase();
        match lower
            .match_indices(".exe")
            .find(|(i, _)| raw[*i + 4..].is_empty() || raw[*i + 4..].starts_with(char::is_whitespace))
        {
            Some((i, _)) => raw.split_at(i + 4),
            None => raw.split_at(raw.find(char::is_whitespace).unwrap_or(raw.len())),
        }
    };
    if exe.is_empty() || exe.contains('"') || (!tail.is_empty() && !tail.starts_with(char::is_whitespace)) {
        return None;
    }
    Some((expand_env(exe).replace('/', "\\"), tail.trim()))
}

fn system_msi() -> Option<String> {
    Some(
        crate::util::system_directory()
            .ok()?
            .join("msiexec.exe")
            .to_string_lossy()
            .into_owned(),
    )
}

fn msi_name(exe: &str) -> bool {
    Path::new(exe)
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("msiexec.exe") || n.eq_ignore_ascii_case("msiexec"))
}

fn msi_product(args: &str) -> Option<&str> {
    let (verb, rest) = args.split_at_checked(2)?;
    if !verb.eq_ignore_ascii_case("/i") && !verb.eq_ignore_ascii_case("/x") {
        return None;
    }
    let rest = rest.trim_start();
    let guid = if let Some(quoted) = rest.strip_prefix('"') {
        let (guid, tail) = quoted.split_once('"')?;
        if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
            return None;
        }
        guid
    } else {
        rest.split_whitespace().next()?
    };
    crate::util::is_braced_guid(guid).then_some(guid)
}

pub(super) fn local_exe(exe: &str) -> bool {
    local_parts(exe).is_some()
        && exe.to_ascii_lowercase().ends_with(".exe")
        && safety::ensure_path_allowed(exe).is_ok()
        && !exe.contains('%')
        && safety::program_block(
            "",
            "",
            Path::new(exe).file_name().and_then(|n| n.to_str()),
            Path::new(exe).parent().and_then(Path::to_str),
        )
        .is_none()
        && fsutil::canonical(Path::new(exe))
            .is_some_and(|real| Path::new(exe).is_file() && real.to_string_lossy().eq_ignore_ascii_case(exe))
}

fn safe_args(args: &str) -> bool {
    // Preserva o comando do fabricante e recusa aspas malformadas e pedidos explícitos de reinício.
    let mut quoted = false;
    let mut slashes = 0;
    for c in args.chars() {
        if c == '"' && slashes % 2 == 0 {
            quoted = !quoted;
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
    }
    !quoted
        && !args.chars().any(|c| c.is_control() && c != '\t')
        && args.split_whitespace().all(|part| {
            let part = part
                .trim_matches('"')
                .trim_start_matches(['/', '-'])
                .to_ascii_lowercase();
            let flag = part.split(['=', ':']).next().unwrap_or_default();
            !matches!(
                flag,
                "forcerestart" | "promptrestart" | "restart" | "reboot" | "forcereboot" | "promptreboot"
            ) || matches!(part.as_str(), "reboot=reallysuppress" | "reboot=suppress")
        })
}

pub(super) fn command(entry: &Entry, sub: &str, blocked: Option<CompleteBlock>) -> Option<Command> {
    if entry.no_remove || is_protected(entry) || blocked.is_some_and(|b| b != CompleteBlock::Unsupported) {
        return None;
    }
    let (exe, args) = split(&entry.uninstall)?;
    safety::ensure_path_allowed(&exe).ok()?;
    let quiet = entry.quiet_uninstall.as_deref().and_then(split);
    let guid = crate::util::is_braced_guid(sub);
    if msi_name(&exe) || entry.windows_installer {
        let system = system_msi()?;
        if !matches!(exe.to_ascii_lowercase().as_str(), "msiexec" | "msiexec.exe") && !exe.eq_ignore_ascii_case(&system)
        {
            return None;
        }
        let product = msi_product(args)?;
        if (guid && !sub.eq_ignore_ascii_case(product)) || (entry.windows_installer && !guid) {
            return None;
        }
        return Some(Command {
            exe: system,
            args: format!("/x {product} /qn /norestart"),
            msi: true,
        });
    }
    if !local_exe(&exe) {
        return None;
    }
    if formats::burn(&exe, sub, args) {
        return Some(Command {
            exe,
            args: formats::BURN.into(),
            msi: false,
        });
    }
    if let Some((quiet_exe, quiet_args)) = quiet
        && !msi_name(&quiet_exe)
        && local_exe(&quiet_exe)
        && safe_args(quiet_args)
        && entry
            .quiet_uninstall
            .as_deref()
            .is_some_and(|raw| safety::ensure_path_allowed(&expand_env(raw)).is_ok())
        && (quiet_exe.eq_ignore_ascii_case(&exe) || same_install_dir(&exe, &quiet_exe, entry))
    {
        return Some(Command {
            exe: quiet_exe,
            args: quiet_args.to_string(),
            msi: false,
        });
    }

    if !safe_args(args) {
        return None;
    }
    if let Some(args) = formats::switches(&exe, args) {
        return Some(Command {
            exe,
            args: args.into(),
            msi: false,
        });
    }
    let switches = if sub.to_ascii_lowercase().ends_with("_is1") && formats::inno_name(Path::new(&exe)) {
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    } else if nsis_args(&exe, args) && has_nsis_header(Path::new(&exe)) {
        "/S"
    } else {
        let (exe, args) = formats::linked(entry, &exe, args)?;
        return Some(Command {
            exe,
            args: args.into(),
            msi: false,
        });
    };
    Some(Command {
        exe,
        // O argumento _?= do NSIS, quando existe, precisa ficar por último.
        args: if args.is_empty() {
            switches.to_string()
        } else {
            format!("{switches} {args}")
        },
        msi: false,
    })
}

fn nsis_args(exe: &str, args: &str) -> bool {
    // _?= muda a pasta em que o NSIS desinstala. Aceita apenas quando aponta para a pasta do executável.
    args.is_empty()
        || args.strip_prefix("_?=").is_some_and(|dir| {
            let dir = expand_env(dir.trim_matches('"')).replace('/', "\\");
            Path::new(exe)
                .parent()
                .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(dir.trim_end_matches('\\')))
        })
}

fn same_install_dir(normal: &str, quiet: &str, entry: &Entry) -> bool {
    let Some(parent) = Path::new(normal).parent() else {
        return false;
    };
    Path::new(quiet)
        .parent()
        .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(parent.as_os_str()))
        && entry.install_location.as_deref().is_some_and(|dir| {
            parent.as_os_str().eq_ignore_ascii_case(dir.trim_end_matches('\\'))
                && parent.file_name().is_some_and(|name| {
                    super::leftovers::product_name_matches(
                        &entry.name,
                        &entry.publisher,
                        entry.version.as_deref(),
                        &name.to_string_lossy(),
                    )
                })
        })
}

/// O firstheader do NSIS fica alinhado a 512 bytes na região de dados anexada ao executável.
/// Confere o valor de identificação e os três campos da assinatura com uma leitura limitada do executável.
fn has_nsis_header(path: &Path) -> bool {
    const SIGNATURE: &[u8] = b"\xef\xbe\xad\xdeNullsoftInst";
    const LIMIT: u64 = 1024 * 1024;
    let Ok(file) = File::open(path) else { return false };
    let Ok(metadata) = file.metadata() else { return false };
    let mut data = Vec::new();
    if file.take(LIMIT).read_to_end(&mut data).is_err() || !data.starts_with(b"MZ") {
        return false;
    }
    let Some(pe_offset) = formats::pe_offset(&data) else {
        return false;
    };
    use formats::dword;
    data.chunks(512).enumerate().skip(1).any(|(block_index, block)| {
        block_index * 512 > pe_offset
            && dword(block, 0).is_some_and(|flags| flags & 1 != 0 && flags & !15 == 0)
            && block.get(4..20) == Some(SIGNATURE)
            && dword(block, 20).is_some_and(|header| header > 0)
            && dword(block, 24)
                .is_some_and(|total| total > 28 && block_index as u64 * 512 + u64::from(total) <= metadata.len())
    })
}

#[cfg(test)]
mod tests;
