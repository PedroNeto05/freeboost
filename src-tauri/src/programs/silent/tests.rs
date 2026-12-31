use super::*;
use crate::cleanup::fsutil::tests::TempDir;
use std::fs;

const PRODUCT: &str = "{1D8E6291-B0D5-35EC-8441-6616F567A0F7}";

fn entry(raw: &str) -> Entry {
    Entry {
        name: "Sample Tool".into(),
        uninstall: raw.into(),
        ..Default::default()
    }
}

#[test]
fn msi_uses_only_a_validated_product_and_never_passes_reboot_flags() {
    for raw in [
        format!(r#""MsiExec.exe" /I "{PRODUCT}" /forcerestart"#),
        format!("msiexec /x{PRODUCT}"),
    ] {
        let e = Entry {
            windows_installer: true,
            quiet_uninstall: Some("ignored".into()),
            ..entry(&raw)
        };
        let msi = command(&e, PRODUCT, None).unwrap();
        assert!(msi.msi);
        assert_eq!(msi.exe, system_msi().unwrap());
        assert_eq!(msi.args, format!("/x {PRODUCT} /qn /norestart"));
    }
    for raw in [
        "msiexec.exe /x {fake}".into(),
        format!(r#"msiexec /i "{PRODUCT}"suffix"#),
        format!(r#""msiexec.exe /i {PRODUCT}"#),
        format!("msiexec.exe /x{PRODUCT}suffix"),
        format!("msiexec.exe /package {PRODUCT}"),
        format!(r"C:\Fake\msiexec.exe /x {PRODUCT}"),
        format!("msiexec /I {}", PRODUCT.replace('A', "G")),
        "msiexec.exe /İ".into(),
    ] {
        assert!(command(&entry(&raw), PRODUCT, None).is_none(), "{raw}");
    }
    let e = entry(&format!("msiexec /x {PRODUCT}"));
    assert!(command(&e, "{00000000-0000-0000-0000-000000000000}", None).is_none());
    for code in [3010, 1641] {
        assert!(super::super::msi_restart(code));
    }
    for code in [0, 1602] {
        assert!(!super::super::msi_restart(code));
    }
}

#[test]
fn quiet_uninstall_precedes_inno_and_keeps_quoted_arguments() {
    let tmp = TempDir::new("silent-quiet");
    let normal = tmp.file(r"Sample Tool\unins000.exe", 4);
    let quiet = tmp.file(r"Sample Tool\quiet remove.exe", 4);
    let mut e = entry(&format!("\"{}\"", normal.display()));
    e.install_location = normal.parent().map(|p| p.display().to_string());
    e.quiet_uninstall = Some(format!("\"{}\" /quiet \"Sample Tool\"", quiet.display()));
    let chosen = command(&e, "Sample Tool_is1", None).unwrap();
    assert_eq!(chosen.exe, quiet.display().to_string());
    assert_eq!(chosen.args, r#"/quiet "Sample Tool""#);
    for malformed in [
        format!("\"{}\" /quiet /forcerestart", quiet.display()),
        format!("\"{}\" /quiet REBOOT=Force", quiet.display()),
        format!("\"{}\"/quiet", quiet.display()),
        format!("\"{}\" /quiet \"open", quiet.display()),
        r"cmd.exe /c other.exe".into(),
        format!("\"{}\" /quiet", tmp.file(r"Another Tool\remove.exe", 4).display()),
    ] {
        e.quiet_uninstall = Some(malformed);
        let chosen = command(&e, "Sample Tool_is1", None).unwrap();
        assert_eq!(chosen.exe, normal.display().to_string());
        assert_eq!(chosen.args, "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART");
    }
    e.quiet_uninstall = None;
    assert!(command(&e, "Sample Tool", None).is_none());
    e.uninstall = format!(r#""{}" /LOG"#, normal.display());
    assert_eq!(
        command(&e, "Sample Tool_is1", None).unwrap().args,
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG"
    );
    e.uninstall = format!(r#""{}" /RESTART"#, normal.display());
    assert!(command(&e, "Sample Tool_is1", None).is_none());
}

#[test]
fn nsis_requires_the_aligned_header_within_the_read_limit() {
    let tmp = TempDir::new("silent-nsis");
    let exe = tmp.file(r"Sample Tool\uninstall.exe", 4);
    let e = entry(&exe.display().to_string());
    assert!(command(&e, "Sample Tool", None).is_none());
    let header = |offset: usize, magic: &[u8; 16]| {
        let mut bytes = vec![0; offset + 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c] = 0x80;
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[offset] = 1;
        bytes[offset + 4..offset + 20].copy_from_slice(magic);
        bytes[offset + 20..offset + 24].copy_from_slice(&10_u32.to_le_bytes());
        bytes[offset + 24..offset + 28].copy_from_slice(&100_u32.to_le_bytes());
        bytes
    };
    const MAGIC: &[u8; 16] = b"\xef\xbe\xad\xdeNullsoftInst";
    for bytes in [
        header(513, MAGIC),
        header(1024 * 1024, MAGIC),
        header(512, b"0000NullsoftInst"),
    ] {
        fs::write(&exe, bytes).unwrap();
        assert!(command(&e, "Sample Tool", None).is_none());
    }
    fs::write(&exe, header(512, MAGIC)).unwrap();
    assert_eq!(command(&e, "Sample Tool", None).unwrap().args, "/S");
    let parent = exe.parent().unwrap().display();
    let e = entry(&format!(r#""{}" _?={parent}"#, exe.display()));
    assert_eq!(
        command(&e, "Sample Tool", None).unwrap().args,
        format!("/S _?={parent}")
    );
    let e = entry(&format!(r#""{}" _?=C:\Another Tool"#, exe.display()));
    assert!(command(&e, "Sample Tool", None).is_none());
}

#[test]
fn protected_and_non_removable_entries_never_get_a_silent_command() {
    let raw = format!("msiexec /x {PRODUCT}");
    for name in ["FACEIT AC", "Steam", "Counter-Strike 2"] {
        assert!(
            command(
                &Entry {
                    name: name.into(),
                    ..entry(&raw)
                },
                PRODUCT,
                None
            )
            .is_none()
        );
    }
    for block in [
        CompleteBlock::Driver,
        CompleteBlock::Runtime,
        CompleteBlock::Game,
        CompleteBlock::Security,
        CompleteBlock::Windows,
        CompleteBlock::FreeBoost,
    ] {
        assert!(command(&entry(&raw), PRODUCT, Some(block)).is_none());
    }
    assert!(
        command(
            &Entry {
                no_remove: true,
                ..entry(&raw)
            },
            PRODUCT,
            None
        )
        .is_none()
    );
}
