use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::LazyLock;

use super::{Entry, expand_env, local_exe};
use crate::cleanup::fsutil;
use crate::util::{is_braced_guid, version::file_version};

const INNO: &str = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART";
pub(super) const BURN: &str = "/uninstall /quiet /norestart";

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

pub(super) fn dword(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

pub(super) fn pe_offset(bytes: &[u8]) -> Option<usize> {
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let at = dword(bytes, 0x3c)? as usize;
    (bytes.get(at..)?.starts_with(b"PE\0\0")).then_some(at)
}

fn burn_section(bytes: &[u8], guid: &str, len: u64) -> Option<()> {
    let pe = pe_offset(bytes)?;
    let count = usize::from(word(bytes, pe + 6)?);
    let start = pe + 24 + usize::from(word(bytes, pe + 20)?);
    let section = bytes
        .get(start..start + count * 40)?
        .as_chunks::<40>()
        .0
        .iter()
        .find(|section| section.starts_with(b".wixburn"))?;
    let size = dword(section, 16)?;
    let offset = dword(section, 20)?;
    let at = offset as usize;
    let parsed = windows::core::GUID::try_from(guid.trim_matches(['{', '}'])).ok()?;
    let mut id = [0; 16];
    id[..4].copy_from_slice(&parsed.data1.to_le_bytes());
    id[4..6].copy_from_slice(&parsed.data2.to_le_bytes());
    id[6..8].copy_from_slice(&parsed.data3.to_le_bytes());
    id[8..].copy_from_slice(&parsed.data4);
    (size >= 52
        && u64::from(offset) + u64::from(size) <= len
        && dword(bytes, at) == Some(0x00f1_4300)
        && matches!(dword(bytes, at + 4), Some(1 | 2))
        && bytes.get(at + 8..at + 24) == Some(id.as_slice()))
    .then_some(())
}

pub(super) fn burn(exe: &str, sub: &str, args: &str) -> bool {
    let expected = matches!(
        args.to_ascii_lowercase().as_str(),
        "" | "/uninstall" | "-uninstall" | "/modify" | "-modify"
    );
    if !expected || !is_braced_guid(sub) {
        return false;
    }
    let Some(cache) = Path::new(exe)
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(sub)))
        .and_then(Path::parent)
    else {
        return false;
    };
    if ![r"%ProgramData%\Package Cache", r"%LOCALAPPDATA%\Package Cache"]
        .iter()
        .any(|dir| cache.as_os_str().eq_ignore_ascii_case(expand_env(dir)))
    {
        return false;
    }
    let Ok(file) = File::open(exe) else { return false };
    let Ok(meta) = file.metadata() else { return false };
    let mut bytes = Vec::new();
    file.take(1024 * 1024).read_to_end(&mut bytes).is_ok() && burn_section(&bytes, sub, meta.len()).is_some()
}

fn qt_footer(path: &Path, cookie: u64) -> bool {
    let Ok(mut file) = File::open(path) else { return false };
    let Ok(end) = file.seek(SeekFrom::End(-24)) else {
        return false;
    };
    let mut footer = [0; 24];
    if file.read_exact(&mut footer).is_err() {
        return false;
    }
    let [size, marker, found] = footer.as_chunks::<8>().0 else {
        return false;
    };
    let size = u64::from_le_bytes(*size);
    size >= 24 && size <= end + 24 && u64::from_le_bytes(*marker) == 0x1202_3234 && u64::from_le_bytes(*found) == cookie
}

fn qt(exe: &Path, args: &str) -> bool {
    if !matches!(
        args,
        "" | "purge" | "purge --confirm-command" | "--confirm-command purge"
    ) {
        return false;
    }
    let dat = exe.with_extension("dat");
    let alongside = fsutil::canonical(&dat).is_some_and(|path| path == dat);
    if !qt_footer(exe, 0xc263_0a1c_99d6_68f8) && !(alongside && qt_footer(&dat, 0xc263_0a1c_99d6_68f9)) {
        return false;
    }
    // O rodapé também existia antes da CLI do IFW 4. Exige o nome da opção na imagem.
    static CONFIRM: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        let wide = "confirm-command"
            .bytes()
            .map(|byte| format!(r"\x{byte:02x}\x00"))
            .collect::<String>();
        regex::bytes::Regex::new(&format!("confirm-command|{wide}")).expect("fixed Qt option")
    });
    let Ok(file) = File::open(exe) else { return false };
    let mut data = Vec::new();
    file.take(32 * 1024 * 1024).read_to_end(&mut data).is_ok() && pe_offset(&data).is_some() && CONFIRM.is_match(&data)
}

pub(super) fn switches(exe: &str, args: &str) -> Option<&'static str> {
    let path = Path::new(exe);
    let name = path.file_name()?;
    let normalized = args.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.eq_ignore_ascii_case("Update.exe")
        && matches!(
            normalized.as_str(),
            "--uninstall" | "--uninstall -s" | "--uninstall --silent"
        )
    {
        // Formato exato da entrada publicada pelo Squirrel.Windows, não um Update.exe genérico.
        return Some("--uninstall -s");
    }
    match normalized.to_ascii_lowercase().as_str() {
        // O marcador // é expandido pelo bootstrapper Advanced Installer para o MSI embutido.
        "/x //" | "/exenoui /x //" => return Some("/exenoui /x // /qn /norestart"),
        // Sintaxe de desinstalação do Setup.exe Express. Não se aplica a /uninst (InstallScript).
        "/v/x" if name.eq_ignore_ascii_case("Setup.exe") => return Some(r#"/s /v"/x /qn /norestart""#),
        _ => {}
    }
    qt(path, &normalized).then_some("purge --confirm-command")
}

pub(super) fn inno_name(path: &Path) -> bool {
    path.file_stem().and_then(|n| n.to_str()).is_some_and(|stem| {
        stem.to_ascii_lowercase()
            .strip_prefix("unins")
            .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_digit()))
    })
}

pub(super) fn inno_log(path: &Path) -> bool {
    let log = path.with_extension("dat");
    if fsutil::canonical(&log).is_none_or(|real| real != log) {
        return false;
    }
    let mut prefix = [0u8; 64];
    File::open(log).and_then(|mut f| f.read_exact(&mut prefix)).is_ok()
        && [
            b"Inno Setup Uninstall Log (b)\0".as_slice(),
            b"Inno Setup Uninstall Log (b) 64-bit\0".as_slice(),
        ]
        .iter()
        .any(|magic| prefix.starts_with(magic))
}

/// Um desinstalador vizinho só vale quando o registro, a pasta e os dois recursos de versão
/// concordam sobre o produto e o editor. Nomes genéricos apenas delimitam a busca.
pub(super) fn linked(entry: &Entry, exe: &str, args: &str) -> Option<(String, &'static str)> {
    if !args.eq_ignore_ascii_case("/uninstall") || entry.publisher.trim().is_empty() {
        return None;
    }
    let path = Path::new(exe);
    let dir = path.parent()?;
    let location = expand_env(entry.install_location.as_deref()?);
    if !dir.as_os_str().eq_ignore_ascii_case(location.trim_end_matches('\\'))
        || !entry
            .display_icon
            .as_deref()
            .and_then(super::super::icon_exe)
            .is_some_and(|icon| icon.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
    {
        return None;
    }
    let version = file_version(exe);
    let product = version.product?;
    let publisher = version.company?;
    if !publisher.eq_ignore_ascii_case(&entry.publisher)
        || !super::super::leftovers::product_name_matches(
            &entry.name,
            &entry.publisher,
            entry.version.as_deref(),
            &product,
        )
    {
        return None;
    }
    let mut matched = None;
    for (index, file) in dir.read_dir().ok()?.enumerate() {
        if index >= 128 {
            return None;
        }
        let candidate = file.ok()?.path();
        let candidate_exe = candidate.to_str()?;
        if !candidate.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) || candidate == path {
            continue;
        }
        let generic_nsis = ["uninstall.exe", "uninst.exe", "uninstaller.exe"]
            .iter()
            .any(|name| candidate.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)));
        if !(generic_nsis || inno_name(&candidate)) || !local_exe(candidate_exe) {
            continue;
        }
        let args = if generic_nsis && super::has_nsis_header(&candidate) {
            "/S"
        } else if inno_name(&candidate) && inno_log(&candidate) {
            INNO
        } else {
            continue;
        };
        let version = file_version(candidate_exe);
        if version.product.is_some_and(|p| p.eq_ignore_ascii_case(&product))
            && version.company.is_some_and(|p| p.eq_ignore_ascii_case(&publisher))
            && matched.replace((candidate_exe.to_owned(), args)).is_some()
        {
            return None;
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::TempDir;
    use std::fs;

    #[test]
    fn burn_validates_a_named_pe_section_and_its_bundle_guid() {
        let mut pe = vec![0; 1024];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x86] = 1;
        pe[0x98..0xa0].copy_from_slice(b".wixburn");
        pe[0xa8..0xac].copy_from_slice(&512_u32.to_le_bytes());
        pe[0xac..0xb0].copy_from_slice(&512_u32.to_le_bytes());
        pe[512..516].copy_from_slice(&0x00f1_4300_u32.to_le_bytes());
        pe[516..520].copy_from_slice(&2_u32.to_le_bytes());
        pe[520..536].copy_from_slice(&[0x11; 16]);
        let guid = "{11111111-1111-1111-1111-111111111111}";
        assert!(burn_section(&pe, guid, 1024).is_some());
        assert!(burn_section(&pe, guid, 1023).is_none());
        assert!(burn_section(&pe, "{11111111-1111-1111-1111-111111111112}", 1024).is_none());
        pe[512] = 1;
        assert!(burn_section(&pe, guid, 1024).is_none());
    }

    #[test]
    fn only_documented_uninstall_command_shapes_are_rewritten() {
        for (exe, args, result) in [
            ("Update.exe", "--uninstall", Some("--uninstall -s")),
            ("Update.exe", "--uninstall --silent", Some("--uninstall -s")),
            ("Other.exe", "--uninstall", None),
            ("Update.exe", "--uninstall --install something", None),
            ("Setup.exe", "/x //", Some("/exenoui /x // /qn /norestart")),
            ("Setup.exe", "/v/x", Some(r#"/s /v"/x /qn /norestart""#)),
            ("Setup.exe", "/x", None),
            ("Setup.exe", "/uninst", None),
            ("Setup.exe", "/s /f1maybe.iss", None),
            ("maintenancetool.exe", "", None),
        ] {
            let exe = format!(r"C:\Apps\Example\{exe}");
            assert_eq!(switches(&exe, args), result, "{exe} {args}");
        }
    }

    #[test]
    fn qt_requires_a_maintenance_footer_and_a_cli_option() {
        let dir = TempDir::new("silent-qt");
        let exe = dir.file("maintenance.exe", 0);
        let mut pe = vec![0; 512];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        let footer = [24_u64, 0x1202_3234, 0xc263_0a1c_99d6_68f8];
        pe.extend(footer.into_iter().flat_map(u64::to_le_bytes));
        fs::write(&exe, &pe).unwrap();
        assert!(!qt(&exe, ""));
        pe[160..175].copy_from_slice(b"confirm-command");
        fs::write(&exe, &pe).unwrap();
        assert!(qt(&exe, ""));
        assert!(!qt(&exe, "install"));
        pe[520] = 0x33;
        fs::write(&exe, &pe).unwrap();
        assert!(!qt(&exe, ""));
        fs::write(
            exe.with_extension("dat"),
            [24_u64, 0x1202_3234, 0xc263_0a1c_99d6_68f9]
                .into_iter()
                .flat_map(u64::to_le_bytes)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(qt(&exe, ""));
    }

    #[test]
    fn a_wrapper_and_an_uninstaller_in_the_same_folder_do_not_prove_ownership() {
        let dir = TempDir::new("silent-wrapper");
        let exe = dir.file("Example.exe", 0);
        let sibling = dir.file("unins000.exe", 0);
        let mut log = b"Inno Setup Uninstall Log (b)\0".to_vec();
        log.resize(64, 0);
        fs::write(sibling.with_extension("dat"), log).unwrap();
        assert!(inno_log(&sibling));
        let entry = Entry {
            name: "Example".into(),
            publisher: "Acme".into(),
            install_location: exe.parent().map(|parent| parent.display().to_string()),
            display_icon: Some(format!("\"{}\",0", exe.display())),
            ..Entry::default()
        };
        assert!(linked(&entry, exe.to_str().unwrap(), "/Uninstall").is_none());
    }
}
