//! Registros por usuário que podem ser atribuídos a um programa removido e restaurados.

use super::*;
use crate::util::is_braced_guid;

pub(super) const BASE: &str = r"Software\Classes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClassKey<'a> {
    LocalServer,
    AppId(&'a str),
    AppPath(&'a str),
    ProgId(&'a str),
    Extension(&'a str),
}

fn below<'a>(base: &str, key: &'a str) -> Option<&'a str> {
    let (head, tail) = key.split_at_checked(base.len())?;
    head.eq_ignore_ascii_case(base).then_some(())?;
    tail.strip_prefix('\\')
}

// Chaves nativas e genéricas de Classes não identificam produtos. Na remoção, também são conferidas
// as associações da máquina e as escolhas do usuário, inclusive para tipos de arquivo de terceiros.
const RESERVED: &[&str] = &[
    "allfilesystemobjects",
    "application",
    "applications",
    "appusermodelid",
    "appx",
    "audio",
    "autoplayhandlers",
    "browser",
    "clsid",
    "componentcategories",
    "desktopbackground",
    "directory",
    "drive",
    "file",
    "filefolder",
    "filesystem",
    "folder",
    "htmlfile",
    "http",
    "https",
    "image",
    "interface",
    "local settings",
    "mailto",
    "mime",
    "ms-settings",
    "music",
    "package",
    "packagedcom",
    "progid",
    "protocols",
    "shell",
    "systemfileassociations",
    "text",
    "typelib",
    "unknown",
    "url",
    "video",
    "windows",
];

const COMMON_EXTENSIONS: &[&str] = &[
    "7z", "aac", "ai", "apk", "app", "appx", "aspx", "avi", "bak", "bat", "bin", "bmp", "cab", "cfg", "cmd", "com",
    "cpp", "cr2", "csv", "dat", "db", "dll", "doc", "docm", "docx", "dot", "dxf", "eml", "exe", "flac", "gif", "gz",
    "heic", "hlp", "htm", "html", "ico", "inf", "ini", "iso", "jar", "jfif", "jpeg", "jpg", "js", "json", "lnk", "log",
    "m4a", "md", "mkv", "mov", "mp3", "mp4", "mpeg", "msi", "msix", "odf", "odp", "ods", "odt", "ogg", "pdf", "php",
    "png", "pot", "pps", "ppt", "pptm", "pptx", "ps1", "psd", "rar", "reg", "rtf", "scr", "svg", "sys", "tar", "tif",
    "tiff", "tmp", "torrent", "tsv", "txt", "url", "vbs", "wav", "webm", "webp", "wma", "wmv", "wps", "xls", "xlsm",
    "xlsx", "xml", "xps", "yaml", "yml", "zip",
];

fn product_id(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (MIN_NAME..=100).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && !name.contains("..")
        && !RESERVED.contains(&lower.as_str())
        && !RESERVED_KEYS.contains(&lower.as_str())
        && !orphans::is_excluded_name(name)
        && !orphans::is_shared_component(name)
        && !registry::excluded(&[name])
}

pub(super) fn class_key<'a>(base: &str, key: &'a str) -> Option<ClassKey<'a>> {
    let tail = below(base, key)?;
    if let Some((part, rest)) = tail.split_once('\\') {
        if part.eq_ignore_ascii_case("CLSID") {
            let (guid, leaf) = rest.split_once('\\')?;
            return (is_braced_guid(guid) && leaf.eq_ignore_ascii_case("LocalServer32"))
                .then_some(ClassKey::LocalServer);
        }
        if part.eq_ignore_ascii_case("AppUserModelId") {
            if product_id(rest) {
                return Some(ClassKey::AppId(rest));
            }
            if rest.contains('/') && !rest.contains('\\') && rest.to_ascii_lowercase().ends_with(".exe") {
                return Some(ClassKey::AppPath(rest));
            }
        }
        return None;
    }
    if let Some(ext) = tail.strip_prefix('.') {
        (product_id(ext)
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            && !COMMON_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .then_some(ClassKey::Extension(ext))
    } else {
        product_id(tail).then_some(ClassKey::ProgId(tail))
    }
}

pub(crate) fn is_class_key(key: &str) -> bool {
    class_key(BASE, key).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Label,
    ProgId,
    Command,
    Icon,
    ToastIcon,
    ToastColor,
    ToastFlag,
    ToastActivator,
    DefaultVerb,
}

fn known_section(kind: ClassKey<'_>, part: &str) -> bool {
    part.is_empty()
        || matches!(kind, ClassKey::ProgId(_))
            && matches!(part, "defaulticon" | "shell" | r"shell\open" | r"shell\open\command")
}

fn field(kind: ClassKey<'_>, part: &str, name: &str) -> Option<Field> {
    match (kind, part, name.to_ascii_lowercase().as_str()) {
        (ClassKey::LocalServer, "", "") => Some(Field::Command),
        (ClassKey::AppId(_) | ClassKey::AppPath(_), "", "" | "displayname")
        | (ClassKey::ProgId(_), "", "" | "friendlytypename") => Some(Field::Label),
        (ClassKey::AppId(_) | ClassKey::AppPath(_), "", "iconuri") => Some(Field::ToastIcon),
        (ClassKey::AppId(_) | ClassKey::AppPath(_), "", "iconbackgroundcolor") => Some(Field::ToastColor),
        (ClassKey::AppId(_) | ClassKey::AppPath(_), "", "has7.0.1fix" | "hassentnotification") => {
            Some(Field::ToastFlag)
        }
        (ClassKey::AppId(_) | ClassKey::AppPath(_), "", "customactivator") => Some(Field::ToastActivator),
        (ClassKey::Extension(_), "", "") => Some(Field::ProgId),
        (ClassKey::ProgId(_), "defaulticon", "") => Some(Field::Icon),
        (ClassKey::ProgId(_), "shell", "") => Some(Field::DefaultVerb),
        (ClassKey::ProgId(_), r"shell\open", "") => Some(Field::Label),
        (ClassKey::ProgId(_), r"shell\open\command", "") => Some(Field::Command),
        _ => None,
    }
}

/// A restauração aceita as mesmas subchaves e nomes de valores da busca, sem incluir entradas vizinhas.
pub(crate) fn backup_section_allowed(
    root: &str,
    key: &str,
    values: &[(String, crate::util::registry::RawRegValue)],
) -> bool {
    let Some(kind) = class_key(BASE, root) else {
        return false;
    };
    let part = if root.eq_ignore_ascii_case(key) {
        String::new()
    } else {
        let Some(part) = below(root, key) else { return false };
        part.to_ascii_lowercase()
    };
    if let ClassKey::AppPath(app) = kind {
        let path = app.replace('/', "\\");
        if local_parts(&path).is_none()
            || safety::ensure_path_allowed(&path).is_err()
            || registry::check_path(&path) != PathState::Missing
            || !toast_path_values(values)
        {
            return false;
        }
    }
    known_section(kind, &part)
        && values.iter().all(|(name, raw)| {
            field(kind, &part, name).is_some_and(|field| {
                field_value(field, raw.vtype, &raw.bytes).is_some_and(|value| match (kind, field) {
                    (ClassKey::AppId(app), Field::Label) if !value.is_empty() => {
                        Names::new(&value, "", None, &[]).exact_product(&value, app)
                    }
                    (ClassKey::AppId(app), Field::ToastIcon) if !value.is_empty() => {
                        let path = expand_env(value.trim().trim_matches('"')).replace('/', "\\");
                        let expected = Path::new(r"ToastNotificationManagerCompat\Apps")
                            .join(app)
                            .join("Icon.png");
                        local_parts(&path).is_some()
                            && safety::ensure_path_allowed(&path).is_ok()
                            && Path::new(&orphans::lower(Path::new(&path))).ends_with(orphans::lower(&expected))
                    }
                    (ClassKey::AppPath(app), Field::Label) if !value.is_empty() => {
                        let path = app.replace('/', "\\");
                        Path::new(&path).file_stem().is_some_and(|stem| {
                            Names::new(&value, "", None, &[]).exact_product(&value, &stem.to_string_lossy())
                        })
                    }
                    _ => true,
                })
            })
        })
}

fn toast_path_values(values: &[(String, crate::util::registry::RawRegValue)]) -> bool {
    let get = |name: &str, field| {
        values
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .and_then(|(_, raw)| field_value(field, raw.vtype, &raw.bytes))
    };
    let Some(guid) = get("CustomActivator", Field::ToastActivator) else {
        return false;
    };
    let Some(icon) = get("IconUri", Field::ToastIcon) else {
        return false;
    };
    let path = expand_env(icon.trim().trim_matches('"')).replace('/', "\\");
    let expected = Path::new(r"ToastNotificationManagerCompat\Apps")
        .join(&guid[1..guid.len() - 1])
        .join("Icon.png");
    local_parts(&path).is_some()
        && safety::ensure_path_allowed(&path).is_ok()
        && Path::new(&orphans::lower(Path::new(&path))).ends_with(orphans::lower(&expected))
}

fn field_value(field: Field, vtype: u32, bytes: &[u8]) -> Option<String> {
    use winreg::enums::{REG_DWORD, REG_SZ};

    if field == Field::ToastFlag && vtype == REG_DWORD as u32 {
        let number = u32::from_le_bytes(bytes.try_into().ok()?);
        return (number <= 1).then(|| number.to_string());
    }
    let text = class_string(vtype, bytes)?;
    let valid = match field {
        Field::ToastFlag => vtype == REG_SZ as u32 && matches!(text.as_str(), "0" | "1"),
        Field::ToastColor => vtype == REG_SZ as u32 && text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit()),
        Field::ToastActivator => vtype == REG_SZ as u32 && is_braced_guid(&text),
        _ => true,
    };
    valid.then_some(text)
}

fn key_may_exist(key: &str, hive: Hive, view: u32) -> bool {
    !hive
        .root()
        .open_subkey_with_flags(key, KEY_READ | view)
        .is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
}

fn open_direct(parent: &RegKey, name: &str) -> io::Result<RegKey> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY, KEY_READ, REG_OPTION_OPEN_LINK, RegOpenKeyExW};
    use windows::core::HSTRING;

    let mut handle = HKEY::default();
    // SAFETY: a chave pai está aberta, o nome termina em NUL e o resultado é gravável.
    let error = unsafe {
        RegOpenKeyExW(
            HKEY(parent.raw_handle()),
            &HSTRING::from(name),
            Some(REG_OPTION_OPEN_LINK.0),
            KEY_READ,
            &mut handle,
        )
    };
    if error != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(error.0 as i32));
    }
    let key = RegKey::predef(handle.0);
    match crate::util::registry::read_raw_value(&key, "SymbolicLinkValue") {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(key),
        Err(err) => Err(err),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidData, "registry link")),
    }
}

fn open_in_classes(base: &str, key: &str) -> io::Result<RegKey> {
    let relative = below(base, key).ok_or(io::ErrorKind::InvalidInput)?;
    // O Windows mapeia esta base do HKCU para o hive Classes do usuário atual.
    let base = Hive::Hkcu.root().open_subkey_with_flags(base, KEY_READ)?;
    relative
        .split('\\')
        .try_fold(base, |parent, name| open_direct(&parent, name))
}

pub(crate) fn restore_destination_allowed(key: &str) -> bool {
    !open_in_classes(BASE, key).is_err_and(|err| err.kind() != io::ErrorKind::NotFound)
}

fn activator_allowed(base: &str, guid: &str, owns: impl FnOnce(&str) -> bool) -> bool {
    let clsid = format!(r"{base}\CLSID\{guid}");
    if base.eq_ignore_ascii_case(BASE) {
        use winreg::enums::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
        if [KEY_WOW64_32KEY, KEY_WOW64_64KEY]
            .into_iter()
            .any(|view| key_may_exist(&clsid, Hive::Hklm, view))
        {
            return false;
        }
    }
    match open_in_classes(base, &clsid) {
        Err(err) => err.kind() == io::ErrorKind::NotFound,
        Ok(parent) => match open_direct(&parent, "LocalServer32") {
            Ok(server) => server
                .get_raw_value("")
                .ok()
                .and_then(|raw| class_string(raw.vtype as u32, &raw.bytes))
                .and_then(|cmd| crate::programs::silent::split(&cmd).map(|(exe, _)| exe))
                .is_some_and(|exe| {
                    local_parts(&exe).is_some()
                        && exe.to_ascii_lowercase().ends_with(".exe")
                        && safety::ensure_path_allowed(&exe).is_ok()
                        && owns(&exe)
                }),
            Err(err) => err.kind() == io::ErrorKind::NotFound && empty(&parent),
        },
    }
}

pub(crate) fn restore_activator_allowed(key: &str, values: &[(String, crate::util::registry::RawRegValue)]) -> bool {
    let app = match class_key(BASE, key) {
        Some(ClassKey::AppId(app)) => app,
        Some(ClassKey::AppPath(app)) => {
            let path = app.replace('/', "\\");
            if local_parts(&path).is_none()
                || safety::ensure_path_allowed(&path).is_err()
                || registry::check_path(&path) != PathState::Missing
                || !toast_path_values(values)
            {
                return false;
            }
            return values
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("CustomActivator"))
                .and_then(|(_, raw)| field_value(Field::ToastActivator, raw.vtype, &raw.bytes))
                .is_some_and(|guid| {
                    activator_allowed(BASE, &guid, |exe| exe.replace('/', "\\").eq_ignore_ascii_case(&path))
                });
        }
        _ => return true,
    };
    values
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("CustomActivator"))
        .is_none_or(|(_, raw)| {
            field_value(Field::ToastActivator, raw.vtype, &raw.bytes).is_some_and(|guid| {
                activator_allowed(BASE, &guid, |exe| {
                    let path = Path::new(exe);
                    path.file_stem().is_some_and(|stem| stem.eq_ignore_ascii_case(app))
                        && path
                            .parent()
                            .and_then(Path::file_name)
                            .is_some_and(|name| name.eq_ignore_ascii_case(app))
                        && registry::check_path(exe) == PathState::Missing
                })
            })
        })
}

fn empty(key: &RegKey) -> bool {
    key.query_info()
        .is_ok_and(|info| info.values == 0 && info.sub_keys == 0)
}

/// Só tenta remover o pai direto de um servidor que acabamos de remover com backup.
pub(super) fn prune_empty_clsid(base: &str, path: &str) {
    if class_key(base, path) != Some(ClassKey::LocalServer) {
        return;
    }
    let Some((parent, _)) = path.rsplit_once('\\') else {
        return;
    };
    let Some((clsids, guid)) = parent.rsplit_once('\\') else {
        return;
    };
    if safety::ensure_registry_allowed(parent).is_err() {
        return;
    }
    let Ok(clsids) = open_in_classes(base, clsids) else {
        return;
    };
    let Ok(key) = open_direct(&clsids, guid) else { return };
    if empty(&key) {
        let _ = clsids.delete_subkey(guid);
    }
}

impl Judge<'_> {
    pub(super) fn class_candidates(&self) -> Vec<RegTarget> {
        let base = &self.env.classes;
        let root = |part| format!(r"{base}\{part}");
        let mut paths: Vec<_> = subkeys(Hive::Hkcu, base).into_iter().map(root).collect();
        paths.extend(
            subkeys(Hive::Hkcu, &root("AppUserModelId".into()))
                .into_iter()
                .map(|name| root(format!(r"AppUserModelId\{name}"))),
        );
        if self.who.install_dir.is_some() {
            paths.extend(
                subkeys(Hive::Hkcu, &root("CLSID".into()))
                    .into_iter()
                    .filter(|id| is_braced_guid(id))
                    .map(|id| root(format!(r"CLSID\{id}\LocalServer32"))),
            );
        }
        paths
            .into_iter()
            .filter(|key| class_key(base, key).is_some_and(|kind| self.owns_class_name(kind)))
            .map(|key| RegTarget {
                hive: Hive::Hkcu,
                key,
                value: None,
            })
            .collect()
    }

    fn owns_class_name(&self, kind: ClassKey<'_>) -> bool {
        match kind {
            ClassKey::LocalServer => self.who.install_dir.is_some(),
            ClassKey::AppPath(path) => Path::new(path)
                .file_stem()
                .is_some_and(|stem| self.who.names.exact_product(&self.who.name, &stem.to_string_lossy())),
            ClassKey::AppId(name) | ClassKey::ProgId(name) | ClassKey::Extension(name) => {
                self.who.names.exact_product(&self.who.name, name)
            }
        }
    }

    pub(super) fn class_registration(&self, target: &RegTarget, kind: ClassKey<'_>) -> Result<Fingerprint, KeptReason> {
        if target.hive != Hive::Hkcu || target.value.is_some() || !self.owns_class_name(kind) {
            return Err(KeptReason::Changed);
        }
        let key = open_in_classes(&self.env.classes, &target.key).map_err(|_| KeptReason::Changed)?;
        if let ClassKey::AppPath(app) = kind {
            let path = app.replace('/', "\\");
            if local_parts(&path).is_none()
                || safety::ensure_path_allowed(&path).is_err()
                || !self.who.owns(&path)
                || !self.unused(Path::new(&path))
                || registry::check_path(&path) != PathState::Missing
            {
                return Err(KeptReason::UncertainOwner);
            }
            let values: Result<Vec<_>, _> = key
                .enum_values()
                .map(|v| {
                    v.map(|(name, raw)| {
                        (
                            name,
                            crate::util::registry::RawRegValue {
                                vtype: raw.vtype as u32,
                                bytes: raw.bytes.to_vec(),
                            },
                        )
                    })
                })
                .collect();
            if !values.is_ok_and(|values| toast_path_values(&values)) {
                return Err(KeptReason::UncertainOwner);
            }
        }
        let verify = |field, value: &str| {
            if matches!(kind, ClassKey::AppPath(_)) && field == Field::ToastIcon {
                let path = expand_env(value.trim().trim_matches('"')).replace('/', "\\");
                let p = Path::new(&path);
                return self.env.toast.as_ref().is_some_and(|root| {
                    root.is_current()
                        && p.parent()
                            .and_then(Path::parent)
                            .is_some_and(|parent| orphans::lower(parent) == orphans::lower(&root.path))
                }) && match registry::check_path(&path) {
                    PathState::Missing => true,
                    PathState::Present => {
                        fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && !fsutil::is_reparse(&m))
                            && fsutil::canonical(p).is_some_and(|real| orphans::lower(&real) == orphans::lower(p))
                    }
                    PathState::Unknown => false,
                };
            }
            self.class_value(field, value)
        };
        if kind == ClassKey::LocalServer {
            let raw = key.get_raw_value("").map_err(|_| KeptReason::Changed)?;
            let command = class_string(raw.vtype as u32, &raw.bytes).ok_or(KeptReason::Changed)?;
            if !crate::programs::silent::split(&command).is_some_and(|(exe, _)| self.who.owns(&exe)) {
                return Err(KeptReason::Changed);
            }
        }
        let mut print = Fingerprint::default();
        class_tree(&key, &target.key, "", kind, &verify, &mut print)?;
        if self.other_installed() {
            return Err(KeptReason::InUse);
        }
        if self.env.classes.eq_ignore_ascii_case(BASE) {
            use winreg::enums::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
            if [KEY_WOW64_32KEY, KEY_WOW64_64KEY]
                .into_iter()
                .any(|view| key_may_exist(&target.key, Hive::Hklm, view))
            {
                return Err(KeptReason::InUse);
            }
            if let ClassKey::Extension(ext) = kind {
                let choice = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}");
                if key_may_exist(&choice, Hive::Hkcu, 0) {
                    return Err(KeptReason::InUse);
                }
            }
        }
        Ok(print)
    }

    fn class_value(&self, field: Field, value: &str) -> bool {
        let value = value.trim();
        if value.is_empty() {
            return true;
        }
        let safe_path = |path: &str| safety::ensure_path_allowed(path).is_ok() && local_parts(path).is_some();
        let dead_local = |path: &str| {
            self.who.owns(path)
                && safe_path(path)
                && self.unused(Path::new(path))
                && registry::check_path(path) == PathState::Missing
        };
        match field {
            Field::ToastFlag | Field::ToastColor => true,
            Field::ToastActivator => activator_allowed(&self.env.classes, value, |exe| self.who.owns(exe)),
            Field::Label => {
                value.eq_ignore_ascii_case(&self.who.name) || self.who.names.exact_product(&self.who.name, value)
            }
            Field::DefaultVerb => value.eq_ignore_ascii_case("open"),
            Field::ProgId => {
                if !product_id(value) || !self.who.names.exact_product(&self.who.name, value) {
                    return false;
                }
                let key = format!(r"{}\{value}", self.env.classes);
                if self.env.classes.eq_ignore_ascii_case(BASE) && key_may_exist(&key, Hive::Hklm, 0) {
                    return false;
                }
                let target = RegTarget {
                    hive: Hive::Hkcu,
                    key,
                    value: None,
                };
                !key_may_exist(&target.key, Hive::Hkcu, 0)
                    || self.class_registration(&target, ClassKey::ProgId(value)).is_ok()
            }
            Field::Command => crate::programs::silent::split(value).is_some_and(|(exe, args)| {
                exe.to_ascii_lowercase().ends_with(".exe")
                    && dead_local(&exe)
                    && (args.is_empty()
                        || ["-ToastActivated", "%1", "\"%1\"", "%L", "\"%L\""]
                            .iter()
                            .any(|arg| args.eq_ignore_ascii_case(arg)))
            }),
            Field::Icon => {
                let path = expand_env(&registry::strip_icon_index(value)).replace('/', "\\");
                dead_local(&path)
            }
            Field::ToastIcon => {
                let path = expand_env(value.trim_matches('"')).replace('/', "\\");
                let p = Path::new(&path);
                let Some(parent) = p.parent() else { return false };
                safe_path(&path)
                    && self.special_folder(self.env.toast.as_ref(), parent)
                    && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Icon.png"))
                    && match registry::check_path(&path) {
                        PathState::Missing => true,
                        PathState::Present => {
                            fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && !fsutil::is_reparse(&m))
                                && fsutil::canonical(p).is_some_and(|real| orphans::lower(&real) == orphans::lower(p))
                        }
                        PathState::Unknown => false,
                    }
            }
        }
    }
}

fn class_tree(
    key: &RegKey,
    path: &str,
    part: &str,
    kind: ClassKey<'_>,
    verify: &impl Fn(Field, &str) -> bool,
    print: &mut Fingerprint,
) -> Result<(), KeptReason> {
    if !known_section(kind, part) || safety::ensure_registry_allowed(path).is_err() {
        return Err(KeptReason::Changed);
    }
    let info = key.query_info().map_err(|_| KeptReason::Changed)?;
    let written = &*info.last_write_time;
    print.newest = print
        .newest
        .max((u64::from(written.dwHighDateTime) << 32) | u64::from(written.dwLowDateTime));
    print.entries += 1 + u64::from(info.values);
    if print.entries > MAX_KEYS as u64 {
        return Err(KeptReason::Changed);
    }
    for value in key.enum_values() {
        let (name, raw) = value.map_err(|_| KeptReason::Changed)?;
        let valid = field(kind, part, &name).is_some_and(|field| {
            field_value(field, raw.vtype as u32, &raw.bytes).is_some_and(|value| verify(field, &value))
        });
        if !valid {
            return Err(if matches!(kind, ClassKey::AppId(_) | ClassKey::AppPath(_)) {
                KeptReason::UncertainOwner
            } else {
                KeptReason::InUse
            });
        }
        print.size += raw.bytes.len() as u64;
    }
    for sub in key.enum_keys() {
        let sub = sub.map_err(|_| KeptReason::Changed)?;
        let child = open_direct(key, &sub).map_err(|_| KeptReason::Changed)?;
        let next = if part.is_empty() {
            sub.to_ascii_lowercase()
        } else {
            format!(r"{part}\{}", sub.to_ascii_lowercase())
        };
        class_tree(&child, &format!(r"{path}\{sub}"), &next, kind, verify, print)?;
    }
    Ok(())
}

fn class_string(vtype: u32, bytes: &[u8]) -> Option<String> {
    use winreg::enums::{REG_EXPAND_SZ, REG_SZ};

    let (wide, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() || bytes.len() > 8192 || (vtype != REG_SZ as u32 && vtype != REG_EXPAND_SZ as u32) {
        return None;
    }
    let wide: Vec<_> = wide.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let string = String::from_utf16(&wide).ok()?;
    let string = string.trim_end_matches('\0');
    (!string.contains('\0')).then(|| string.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::registry::RawRegValue;
    use winreg::enums::{REG_DWORD, REG_SZ};

    #[test]
    fn executable_app_id_backup_requires_matching_guid_and_known_values() {
        const KEY: &str = r"Software\Classes\AppUserModelId\C:/FreeBoostMissing/Greenshot/Greenshot.exe";
        let string = |value: &str| RawRegValue {
            vtype: REG_SZ as u32,
            bytes: value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect(),
        };
        let mut values = vec![
            ("DisplayName".into(), string("Greenshot")),
            (
                "CustomActivator".into(),
                string("{47726565-6e73-686f-7400-000000000000}"),
            ),
            (
                "IconUri".into(),
                string(
                    r"C:\UserData\ToastNotificationManagerCompat\Apps\47726565-6e73-686f-7400-000000000000\Icon.png",
                ),
            ),
        ];
        assert!(backup_section_allowed(KEY, KEY, &values));
        values[2].1 =
            string(r"C:\UserData\ToastNotificationManagerCompat\Apps\47726565-6e73-686f-7400-000000000001\Icon.png");
        assert!(!backup_section_allowed(KEY, KEY, &values));
        values[2].1 =
            string(r"C:\UserData\ToastNotificationManagerCompat\Apps\47726565-6e73-686f-7400-000000000000\Icon.png");
        values.push(("Unknown".into(), string("1")));
        assert!(!backup_section_allowed(KEY, KEY, &values));
    }

    #[test]
    fn toast_backup_accepts_only_the_supported_values_and_types() {
        const KEY: &str = r"Software\Classes\AppUserModelId\Greenshot";
        let string = |value: &str| RawRegValue {
            vtype: REG_SZ as u32,
            bytes: value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect(),
        };
        let dword = |value: u32| RawRegValue {
            vtype: REG_DWORD as u32,
            bytes: value.to_le_bytes().into(),
        };
        for (name, value, allowed) in [
            ("DisplayName", string("Greenshot"), true),
            ("DisplayName", string("Other Tool"), false),
            (
                "IconUri",
                string(r"C:\UserData\ToastNotificationManagerCompat\Apps\Greenshot\Icon.png"),
                true,
            ),
            (
                "IconUri",
                string(r"C:\UserData\ToastNotificationManagerCompat\Apps\Other\Icon.png"),
                false,
            ),
            ("IconBackgroundColor", string("FFDDDDDD"), true),
            ("IconBackgroundColor", dword(0xffdddddd), false),
            (
                "CustomActivator",
                string("{47726565-6e73-686f-7400-000000000000}"),
                true,
            ),
            ("CustomActivator", string("{bad}"), false),
            ("HasSentNotification", string("1"), true),
            ("HasSentNotification", dword(1), true),
            ("Has7.0.1Fix", string("1"), true),
            ("Has7.0.1Fix", dword(1), true),
            ("Has7.0.1Fix", dword(2), false),
            ("UnknownValue", string("1"), false),
        ] {
            assert_eq!(
                backup_section_allowed(KEY, KEY, &[(name.into(), value)]),
                allowed,
                "{name}"
            );
        }
    }
}
