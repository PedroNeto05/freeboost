//! Read-only diagnostics for the persisted Windows PATH values.

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;

use rust_i18n::t;
use serde::Serialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW, QueryDosDeviceW};
use windows::Win32::System::Environment::ExpandEnvironmentStringsForUserW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, Owned};

use crate::error::{AppError, AppResult};
use crate::safety::{ensure_path_allowed, ensure_registry_allowed};
use crate::util::registry::{Hive, MACHINE_ENV, RegData, read_original};

const USER_ENV: &str = "Environment";
// GetDriveTypeW's DRIVE_FIXED (defined in a separate windows crate feature).
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum PathScope {
    User,
    System,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum PathIssue {
    Missing,
    NotDirectory,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PathEntry {
    scope: PathScope,
    path: String,
    expanded_path: String,
    issue: PathIssue,
}

#[derive(Serialize)]
pub struct PathScanResult {
    entries: Vec<PathEntry>,
}

#[tauri::command]
pub async fn repair_scan_paths() -> AppResult<PathScanResult> {
    tauri::async_runtime::spawn_blocking(scan_paths)
        .await
        .map_err(|e| AppError::Msg(t!("repair-paths.internalError", error = e).into_owned()))?
}

fn scan_paths() -> AppResult<PathScanResult> {
    let mut entries = Vec::new();
    for (hive, key, scope) in [
        (Hive::Hkcu, USER_ENV, PathScope::User),
        (Hive::Hklm, MACHINE_ENV, PathScope::System),
    ] {
        ensure_registry_allowed(key)?;
        let (value, expandable) = match read_original(hive, key, "Path")? {
            Some(RegData::Sz(value)) => (value, false),
            Some(RegData::ExpandSz(value)) => (value, true),
            None => continue,
            _ => return Err(AppError::Msg(t!("repair-paths.invalidPathValue").into_owned())),
        };
        for raw in path_entries(&value) {
            if let Some(expanded_path) = expand_entry(raw, scope, expandable)
                && let Some(issue) = path_issue(&expanded_path)
            {
                entries.push(PathEntry {
                    scope,
                    path: raw.to_owned(),
                    expanded_path,
                    issue,
                });
            }
        }
    }
    Ok(PathScanResult { entries })
}

fn path_entries(value: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    value
        .split(move |c| {
            if c == '"' {
                quoted = !quoted;
            }
            c == ';' && !quoted
        })
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
}

fn expand_entry(raw: &str, scope: PathScope, expandable: bool) -> Option<String> {
    let quoted = raw.strip_prefix('"').and_then(|raw| raw.strip_suffix('"'));
    let path = quoted.unwrap_or(raw);
    if path.contains(['"', '\0']) {
        return None;
    }
    if !path.contains('%') {
        return Some(path.to_owned());
    }
    // Avoid expanding an entry into Windows' combined PATH or probing an unresolved expression.
    if !expandable
        || path
            .split('%')
            .skip(1)
            .step_by(2)
            .any(|name| name.eq_ignore_ascii_case("path"))
    {
        return None;
    }
    let expanded = expand_for_scope(path, scope)?;
    (!expanded.contains(['%', '"']) && (quoted.is_some() || !expanded.contains(';'))).then_some(expanded)
}

fn expand_for_scope(path: &str, scope: PathScope) -> Option<String> {
    let mut token = HANDLE::default();
    let token = match scope {
        PathScope::System => None,
        PathScope::User => {
            // SAFETY: Acquires a read-only token handle for our process, stored in the live output slot.
            unsafe {
                OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
                    &mut token,
                )
            }
            .ok()?;
            // SAFETY: the handle opened above is owned (and closed) only here.
            Some(unsafe { Owned::new(token) })
        }
    };
    let source = HSTRING::from(path);
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: The optional token is live, the input is NUL-terminated, and the output buffer is writable.
    let result = unsafe { ExpandEnvironmentStringsForUserW(token.as_deref().copied(), &source, &mut buffer) };
    result.ok()?;
    let end = buffer.iter().position(|&c| c == 0)?;
    String::from_utf16(&buffer[..end]).ok()
}

pub(crate) fn local_parts(path: &str) -> Option<(&str, impl Iterator<Item = &str> + Clone)> {
    let [drive, b':', b'\\', ..] = path.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    // A short-name alias can obscure a protected target. Skip ambiguous Win32 paths before I/O.
    let rest = &path[3..];
    let parts = rest.split('\\').filter(|part| !part.is_empty());
    if parts.clone().any(|part| {
        part.ends_with([' ', '.'])
            || part.contains(['<', '>', ':', '"', '|', '?', '*', '~'])
            || part.chars().any(char::is_control)
    }) {
        return None;
    }
    Some((&path[..3], parts))
}

pub(crate) fn is_fixed_drive(root: &str) -> bool {
    let letter = HSTRING::from(&root[..2]);
    let mut mappings = [0u16; 1024];
    // SAFETY: The DOS name is NUL-terminated and the output buffer is writable.
    if unsafe { QueryDosDeviceW(&letter, Some(&mut mappings)) } == 0 {
        return false;
    }
    let Some(end) = mappings.iter().position(|&c| c == 0) else {
        return false;
    };
    let mapping = String::from_utf16_lossy(&mappings[..end]);
    let volume = mapping.strip_prefix(r"\Device\HarddiskVolume");
    if !volume.is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())) {
        return false;
    }
    // SAFETY: The drive root has a trailing separator and is NUL-terminated.
    unsafe { GetDriveTypeW(&HSTRING::from(root)) == DRIVE_FIXED }
}

fn path_issue(path: &str) -> Option<PathIssue> {
    let path = path.replace('/', "\\");
    let (root, parts) = local_parts(&path)?;
    let normalized = format!("{root}{}\\", parts.clone().collect::<Vec<_>>().join("\\"));
    ensure_path_allowed(&normalized).ok()?;
    if !is_fixed_drive(root) {
        return None;
    }
    // Probe from the root down, stopping before going through junctions or symbolic links.
    // The verbatim prefix also prevents Win32 from interpreting a component such as NUL as a device.
    let mut current = PathBuf::from(format!(r"\\?\{root}"));
    for part in parts {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => return None,
            Ok(metadata) if !metadata.is_dir() => return Some(PathIssue::NotDirectory),
            Ok(_) => {}
            Err(error) => return missing_issue(&error),
        }
    }
    None
}

fn missing_issue(error: &io::Error) -> Option<PathIssue> {
    (error.kind() == io::ErrorKind::NotFound).then_some(PathIssue::Missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_path_entries_without_splitting_quoted_semicolons() {
        let entries: Vec<_> = path_entries(r#";; C:\Tools ; "D:\With;Semicolon"; E:\Bin;"#).collect();
        assert_eq!(entries, [r"C:\Tools", r#""D:\With;Semicolon""#, r"E:\Bin"]);
        assert_eq!(
            expand_entry(entries[1], PathScope::User, true).as_deref(),
            Some(r"D:\With;Semicolon")
        );
        assert!(expand_entry(r"%pAtH%\bin", PathScope::User, true).is_none());
        assert!(expand_entry(r"%UNEXPANDED%\bin", PathScope::User, false).is_none());
    }

    #[test]
    fn accepts_only_unambiguous_local_drive_paths() {
        let (root, parts) = local_parts(r"C:\Program Files\Tools").unwrap();
        assert_eq!(root, r"C:\");
        assert_eq!(parts.collect::<Vec<_>>(), ["Program Files", "Tools"]);
        for entry in [
            r"C:Tools",
            r"\Tools",
            r"\\server\share",
            r"\\?\C:\path",
            r"C:\A\..\B",
            r"C:\PROGRA~1",
            r"C:\a:stream",
        ] {
            assert!(local_parts(entry).is_none(), "{entry}");
        }
    }

    #[test]
    fn permission_denied_is_not_reported_as_missing() {
        assert_eq!(missing_issue(&io::Error::from(io::ErrorKind::PermissionDenied)), None);
        assert_eq!(
            missing_issue(&io::Error::from(io::ErrorKind::NotFound)),
            Some(PathIssue::Missing)
        );
    }
}
