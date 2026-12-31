//! Pastas órfãs de programas desinstalados (grupo `orphan_folders` do Deep Scan).
//!
//! Monta, no PC do usuário e só lendo, o conjunto do que está instalado: programas de "Programas e
//! Recursos" (todas as entradas, inclusive componentes do sistema), apps da Store, serviços e drivers,
//! App Paths, inicialização (Run, RunOnce e pastas Inicializar), tarefas agendadas, servidores COM,
//! SharedDLLs, pastas do Windows Installer, variáveis de ambiente (PATH...), atalhos (menu Iniciar, Área de
//! Trabalho, barra de tarefas), regras do Firewall, "Abrir com" e associações de arquivo do usuário,
//! processos em execução (só nomes, via Toolhelp) e o último uso registrado pelo Windows. Depois cruza com as pastas de 1º nível
//! de AppData (Roaming, Local, LocalLow), `%LOCALAPPDATA%\Programs`, ProgramData e Arquivos de Programas
//! (e com as de 2º nível dentro de uma pasta de fabricante, tipo `Roaming\<Fabricante>\<Produto>`).
//!
//! Regra de ouro: **na dúvida, não é órfã.** Falso positivo apaga dado do usuário; falso negativo só
//! deixa lixo. Uma pasta só entra se TUDO valer: nada instalado casa com ela (nome ou caminho), nenhum
//! executável dela está rodando nem foi usado nos últimos 30 dias, nada dentro dela mudou há mais de 30
//! dias, ela não é (nem tem dentro) link/junção, não parece guardar saves nem ser um programa (executável
//! no topo de uma pasta de dados, qualquer executável numa pasta de instalação), e não está nas exclusões fixas
//! (Windows/Microsoft, drivers e fabricantes de hardware, anti-cheats, launchers e jogos, ferramentas de
//! desenvolvimento, navegadores, e-mail, mensageiros, antivírus). Toda pasta passa por `safety::ensure_path_allowed`.
//! A limpeza manda para a Lixeira e refaz todas essas checagens, pasta por pasta, logo antes.
//!
//! Threads (rayon): cada fonte do índice é lida numa thread, e as pastas candidatas são listadas,
//! medidas e analisadas em paralelo. O progresso volta para a thread da varredura por um canal.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;

use rayon::prelude::*;
use winreg::enums::KEY_READ;

use super::registry;
use crate::cleanup::fsutil::{self, DeleteStats};
use crate::cleanup::sources;
use crate::safety;
use crate::usage::UsageIndex;
use crate::util::registry::{Hive, MACHINE_ENV, RUN, RUN_WOW, SERVICES, UNINSTALL_BASES};
use crate::util::{expand_env, is_drive_abs};

/// Id do grupo e código da fase no progresso (traduzidos no frontend: `groups.orphan_folders`).
pub(crate) const GROUP_ID: &str = "orphan_folders";
/// Nada dentro da pasta pode ter mudado nestes dias.
pub(crate) const MIN_AGE_DAYS: i64 = 30;
/// Nomes menores que isso só casam por igualdade (senão "go" casaria com "google").
const MIN_SUBSTRING: usize = 4;
/// Nome normalizado menor que isso não diz de qual programa é: na dúvida, não é órfã.
const MIN_NAME: usize = 3;
/// Pasta com mais entradas que isso não é analisada até o fim: na dúvida, não é órfã.
const MAX_ENTRIES: u64 = 300_000;
/// Máximo de subpastas analisadas dentro de uma pasta de fabricante.
const MAX_CHILDREN: usize = 200;

const RUN_ONCE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_ONCE_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce";
const TASK_CACHE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tasks";
const INSTALLER_FOLDERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\Folders";

// ---------------------------------------------------------------------------
// Raízes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RootKind {
    /// AppData, LocalLow e ProgramData: dados e configurações de programas.
    Data,
    /// Arquivos de Programas e `%LOCALAPPDATA%\Programs`: pastas de instalação. Pasta com executável
    /// aqui pode ser um programa portátil que o usuário copiou: nunca é órfã.
    Install,
}

#[derive(Debug, Clone)]
pub(crate) struct CandidateRoot {
    pub root: fsutil::RuleRoot,
    pub kind: RootKind,
    /// Remover pastas daqui exige administrador (Arquivos de Programas e ProgramData).
    pub needs_admin: bool,
}

impl CandidateRoot {
    pub(crate) fn contains_real_dir(&self, path: &Path) -> bool {
        // Os chamadores já localizaram o caminho dentro desta raiz (sem distinção de caixa).
        let relative: PathBuf = path.components().skip(self.root.path.components().count()).collect();
        self.root.is_current()
            && fsutil::rule_root(&self.root.path, &relative).is_some_and(|dir| lower(&dir) == lower(path))
    }
}

/// Raízes candidatas deste PC (só as que existem, canônicas e sem repetir).
pub(crate) fn system_roots() -> Vec<CandidateRoot> {
    let raw = [
        (sources::roaming_appdata(), "", RootKind::Data, false),
        (sources::local_appdata(), "", RootKind::Data, false),
        (sources::local_low(), "", RootKind::Data, false),
        (sources::local_appdata(), "Programs", RootKind::Install, false),
        (Some(sources::program_data()), "", RootKind::Data, true),
        (sources::env_dir("ProgramFiles"), "", RootKind::Install, true),
        (sources::env_dir("ProgramW6432"), "", RootKind::Install, true),
        (sources::env_dir("ProgramFiles(x86)"), "", RootKind::Install, true),
    ];
    let mut out: Vec<CandidateRoot> = Vec::new();
    for (base, relative, kind, needs_admin) in raw {
        let Some(base) = base else {
            continue;
        };
        let root = fsutil::RuleRoot::new(&base, Path::new(relative));
        if root.is_current() && !out.iter().any(|r| lower(&r.root.path) == lower(&root.path)) {
            out.push(CandidateRoot {
                root,
                kind,
                needs_admin,
            });
        }
    }
    out
}

/// Minúsculas, `\` e sem barra no fim.
pub(crate) fn lower(p: &Path) -> String {
    fsutil::lower_str(p).trim_end_matches('\\').to_string()
}

/// `child` está dentro de `parent` (os dois já em `lower`).
pub(crate) fn is_inside(child: &str, parent: &str) -> bool {
    child.len() > parent.len() && child.starts_with(parent) && child[parent.len()..].starts_with('\\')
}

// ---------------------------------------------------------------------------
// Normalização de nomes
// ---------------------------------------------------------------------------

/// Palavras que não identificam o programa: sufixos de empresa, arquitetura, "edition"...
pub(crate) const STOP_WORDS: &[&str] = &[
    "inc",
    "incorporated",
    "llc",
    "ltd",
    "ltda",
    "limited",
    "corp",
    "corporation",
    "co",
    "company",
    "software",
    "technologies",
    "technology",
    "gmbh",
    "ag",
    "sa",
    "srl",
    "sro",
    "bv",
    "plc",
    "pty",
    "kg",
    "the",
    "for",
    "and",
    "of",
    "by",
    "x64",
    "x86",
    "x32",
    "win32",
    "win64",
    "amd64",
    "arm64",
    "bit",
    "edition",
    "version",
    "setup",
    "installer",
    "beta",
    "remove",
    "only",
];

pub(crate) fn fold_char(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

/// Versão ou arquitetura: `2022`, `v3`, `64bit`.
pub(crate) fn is_version_word(w: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    digits(w) || w.strip_prefix('v').is_some_and(digits) || w.strip_suffix("bit").is_some_and(digits)
}

/// Palavras que identificam o nome: minúsculas, sem acento e pontuação, sem sufixos de empresa
/// ("inc", "corporation", "software"...), sem versões e sem dígitos no fim (`obs64` -> `obs`).
pub(crate) fn words(s: &str) -> Vec<String> {
    let folded: String = s.to_lowercase().chars().map(fold_char).collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !is_version_word(w))
        .map(|w| {
            let letters = w.trim_end_matches(|c: char| c.is_ascii_digit());
            if letters.chars().count() >= 3 { letters } else { w }
        })
        .filter(|w| w.chars().count() > 1 && !STOP_WORDS.contains(w))
        .map(str::to_string)
        .collect()
}

/// Nome normalizado: as palavras de `words` juntas (`"OBS Studio"` e `"obs-studio"` -> `obsstudio`).
pub(crate) fn normalize(s: &str) -> String {
    words(s).concat()
}

/// Só letras e dígitos, minúsculos e sem acento (para as listas de exclusão).
fn compact(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(fold_char)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(crate) fn is_guid_like(s: &str) -> bool {
    crate::util::is_guid_like(s.trim().trim_start_matches('{').trim_end_matches('}'))
}

/// `a` e `b` (normalizados) são o mesmo nome ou um contém o outro (só com 4+ letras).
fn similar(a: &str, b: &str) -> bool {
    a == b || (b.len() >= MIN_SUBSTRING && a.contains(b)) || (a.len() >= MIN_SUBSTRING && b.contains(a))
}

// ---------------------------------------------------------------------------
// Exclusões fixas
// ---------------------------------------------------------------------------

/// Nomes (forma `compact`) que nunca são órfãos: pastas do Windows e nomes genéricos que não dizem de
/// qual programa são.
const EXCLUDED_NAMES: &[&str] = &[
    "programs",
    "packages",
    "temp",
    "tmp",
    "crashdumps",
    "comms",
    "commonfiles",
    "ssh",
    "internetexplorer",
    "referenceassemblies",
    "msbuild",
    "iis",
    "iisexpress",
    "uninstallinformation",
    "history",
    "publishers",
    "apps",
    "app",
    "deployment",
    "assembly",
    "applicationdata",
    "startmenu",
    "templates",
    "desktop",
    "documents",
    "favorites",
    "music",
    "pictures",
    "videos",
    "downloads",
    "identities",
    "fontconfig",
    "cef",
    "crashreportclient",
    "diagnostics",
    "packagestaging",
    "licenses",
    "license",
    "licensing",
    "oem",
    "cache",
    "caches",
    "logs",
    "log",
    "data",
    "config",
    "configs",
    "settings",
    "common",
    "shared",
    "sharedfiles",
    "update",
    "updates",
    "updater",
    "download",
    "installer",
    "installers",
    "install",
    "setup",
    "backup",
    "backups",
    "profiles",
    "profile",
    "users",
    "user",
    "default",
    "public",
    "plugins",
    "plugin",
    "extensions",
    "addons",
    "fonts",
    "bin",
    "lib",
    "libs",
    "runtime",
    "runtimes",
    "redist",
    "resources",
    "framework",
    "frameworks",
    "components",
    "engine",
    "tools",
    "sdk",
    "services",
    "service",
    "helper",
    "crashpad",
    "crashreports",
    "local",
    "roaming",
    "locallow",
    "boot",
    "recovery",
    "sources",
    "src",
    "test",
    "tests",
];

/// Trechos (forma `compact`) que excluem a pasta onde aparecerem no nome.
const EXCLUDED_FRAGMENTS: &[&str] = &[
    // Windows e Microsoft.
    "microsoft",
    "windows",
    "msedge",
    "onedrive",
    "office",
    "skype",
    "xbox",
    "dotnet",
    "netframework",
    "nuget",
    "visualstudio",
    "powershell",
    "packagecache",
    "packagemanagement",
    "d3dscache",
    "shadercache",
    "connecteddevices",
    "softwaredistribution",
    "usoshared",
    "usoprivate",
    "placeholdertile",
    "peerdist",
    "virtualstore",
    "isolatedstorage",
    "elevateddiagnostics",
    "mediacenter",
    "hyperv",
    "wsl",
    "directx",
    "vcredist",
    "webview",
    "defender",
    // Drivers e fabricantes de hardware.
    "nvidia",
    "geforce",
    "physx",
    "realtek",
    "razer",
    "logitech",
    "lghub",
    "corsair",
    "steelseries",
    "hyperx",
    "gigabyte",
    "aorus",
    "asrock",
    "nzxt",
    "elgato",
    "creative",
    "conexant",
    "synaptics",
    "lenovo",
    "alienware",
    "qualcomm",
    "broadcom",
    "mediatek",
    "killer",
    "intel",
    "wacom",
    "tobii",
    "coolermaster",
    "thermaltake",
    "roccat",
    "samsung",
    "kingston",
    "seagate",
    "westerndigital",
    "sandisk",
    "crucial",
    "dolby",
    "nahimic",
    "avolute",
    "armoury",
    "icue",
    "synapse",
    "openrgb",
    "signalrgb",
    "radeon",
    "ryzen",
    "atitechnologies",
    "hewlett",
    "driver",
    "firmware",
    "chipset",
    "bluetooth",
    "printer",
    "epson",
    "canon",
    "brother",
    // Anti-cheats, launchers e jogos (saves e configurações de jogos nunca).
    "faceit",
    "gamersclub",
    "gcac",
    "gcsecure",
    "riot",
    "vanguard",
    "valorant",
    "leagueoflegends",
    "easyanticheat",
    "battleye",
    "steam",
    "valve",
    "epicgames",
    "epiconline",
    "counterstrike",
    "cs2",
    "csgo",
    "esea",
    "punkbuster",
    "battlenet",
    "blizzard",
    "ubisoft",
    "uplay",
    "origin",
    "eadesktop",
    "electronicarts",
    "rockstar",
    "goggalaxy",
    "gaming",
    "game",
    "minecraft",
    "mojang",
    "roblox",
    "overwolf",
    "unity",
    "unreal",
    "hoyoverse",
    "mihoyo",
    "cognosphere",
    "garena",
    "nexon",
    "wargaming",
    "bethesda",
    "playnite",
    "itchio",
    "heroic",
    "medal",
    "fivem",
    "citizenfx",
    // Qualquer anti-cheat (regra 1), inclusive os que não têm "easyanticheat" no nome.
    "anticheat",
    "xigncode",
    "wellbia",
    "nprotect",
    "ahnlab",
    "hackshield",
    "equ8",
    "denuvo",
    "javelin",
    "mhyprot",
    // Motores de jogos que guardam saves em pasta própria (Godot: `app_userdata`; Ren'Py).
    "godot",
    "renpy",
    // Ferramentas de desenvolvimento (pacotes globais, SDKs, chaves).
    "nodegyp",
    "nodejs",
    "pnpm",
    "yarn",
    "pypa",
    "python",
    // Caches de bibliotecas do Python (recriados sozinhos; o "programa" é o Python, não a pasta).
    "matplotlib",
    "jupyter",
    "ipython",
    "pypoetry",
    "conda",
    "jupyter",
    "composer",
    "gradle",
    "maven",
    "rustup",
    "cargo",
    "scoop",
    "chocolatey",
    "deno",
    "docker",
    "github",
    "gnupg",
    "golang",
    "java",
    "oracle",
    "android",
    "flutter",
    "jetbrains",
    "vscode",
    "llvm",
    "msys",
    "mingw",
    "cygwin",
    "volta",
    "vmware",
    "virtualbox",
    // Navegadores, e-mail, senhas e antivírus (perfis, mensagens e cofres do usuário).
    "google",
    "chrome",
    "chromium",
    "mozilla",
    "firefox",
    "thunderbird",
    "brave",
    "opera",
    "vivaldi",
    "yandex",
    "waterfox",
    "librewolf",
    "torbrowser",
    "outlook",
    "mail",
    // Mensageiros: o histórico local pode ser a única cópia das conversas (Signal, Telegram...).
    "signal",
    "telegram",
    "whatsapp",
    "viber",
    "threema",
    "keepass",
    "bitwarden",
    "1password",
    "authy",
    "veracrypt",
    "certificate",
    "crypto",
    "credential",
    "vault",
    "password",
    "avast",
    "kaspersky",
    "norton",
    "mcafee",
    "bitdefender",
    "malwarebytes",
    "sophos",
    "trendmicro",
    "avira",
    "webroot",
    "symantec",
    "comodo",
    "zonealarm",
    "antivirus",
    "security",
    // O próprio FreeBoost (em desenvolvimento ele não aparece como instalado).
    "freeboost",
];

/// Trechos curtos (forma `compact`): só valem no início do nome ("git" não pode excluir "digital").
const EXCLUDED_PREFIXES: &[&str] = &[
    "git", "npm", "pip", "nvm", "bun", "go", "uv", "jdk", "ea", "hp", "msi", "amd", "ati", "rog", "dts", "elan",
    "dell", "acer", "asus", "logi", "epic", "gog", "avg", "eset",
];

/// Trechos genéricos que, dentro de uma pasta de fabricante (2º nível), indicam componente compartilhado
/// entre os produtos dele ("Common", "Shared Components", "Updater"...).
const SHARED_FRAGMENTS: &[&str] = &[
    "shared",
    "common",
    "runtime",
    "update",
    "crash",
    "licens",
    "plugin",
    "helper",
    "service",
    "cache",
    "log",
    "temp",
    "backup",
    "setting",
    "config",
    "data",
    "install",
    "setup",
    "redist",
    "framework",
    "component",
    "engine",
    "core",
    "lib",
    "bin",
    "resource",
    "tool",
    "sdk",
    "driver",
    "profile",
    "user",
    // Dados que os produtos do fabricante dividem: dicionários, licença/ativação, conta, sincronização,
    // loja/cliente do fabricante, telemetria, modelos e predefinições.
    "linguistic",
    "dictionar",
    "spell",
    "activation",
    "auth",
    "account",
    "identity",
    "sync",
    "store",
    "client",
    "agent",
    "telemetry",
    "oobe",
    "preference",
    "template",
    "preset",
];

/// O nome da pasta, sozinho, já a tira da lista (exclusões fixas e nomes que não identificam programa).
pub(crate) fn is_excluded_name(name: &str) -> bool {
    let raw = name.trim();
    if raw.is_empty() || raw.starts_with(['.', '$', '~', '{', '_']) {
        return true;
    }
    if raw.to_lowercase().starts_with("regid.") || is_guid_like(raw) {
        return true;
    }
    let c = compact(raw);
    c.chars().count() < MIN_NAME
        || c.chars().all(|ch| ch.is_ascii_digit())
        // Nome aleatório (hash): não diz de qual programa é.
        || (c.len() >= 16 && c.chars().all(|ch| ch.is_ascii_hexdigit()))
        || EXCLUDED_NAMES.contains(&c.as_str())
        || EXCLUDED_FRAGMENTS.iter().any(|f| c.contains(f))
        || EXCLUDED_PREFIXES.iter().any(|p| c.starts_with(p))
}

/// Subpasta de fabricante com cara de componente compartilhado.
pub(crate) fn is_shared_component(name: &str) -> bool {
    let c = compact(name);
    SHARED_FRAGMENTS.iter().any(|f| c.contains(f))
}

// ---------------------------------------------------------------------------
// O que está instalado
// ---------------------------------------------------------------------------

/// Tudo o que está instalado/em uso no PC, em forma de nomes normalizados e caminhos.
#[derive(Debug, Default, Clone)]
pub(crate) struct InstalledIndex {
    /// Nomes completos normalizados (programas, apps, serviços, inicialização, processos).
    names: Vec<String>,
    /// Palavras soltas e partes de caminhos citados: só casam por igualdade.
    tokens: HashSet<String>,
    /// Fabricantes: uma pasta com esse nome é "de fabricante" (as subpastas são analisadas).
    publishers: Vec<String>,
    /// Caminhos absolutos citados (minúsculos, sem barra no fim).
    paths: Vec<String>,
    /// Executáveis em execução (minúsculos, `app.exe`).
    running: HashSet<String>,
    /// Último uso registrado pelo Windows (UserAssist e, como administrador, Prefetch).
    usage: Option<Arc<UsageIndex>>,
}

/// Como uma pasta casa com o que está instalado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Match {
    None,
    /// É de algo instalado (ou não dá para saber): não é órfã.
    Product,
    /// Pasta de um fabricante com produto instalado: não é órfã, mas as subpastas são analisadas.
    Vendor,
}

impl InstalledIndex {
    pub(crate) fn add_name(&mut self, s: &str) {
        let ws = words(s);
        for w in &ws {
            if w.chars().count() >= MIN_NAME {
                self.tokens.insert(w.clone());
            }
        }
        let full = ws.concat();
        if full.chars().count() >= MIN_NAME {
            self.names.push(full);
        }
    }

    pub(crate) fn add_publisher(&mut self, s: &str) {
        let n = normalize(s);
        if n.chars().count() >= MIN_NAME {
            self.publishers.push(n);
        }
    }

    /// Caminho absoluto citado (pasta ou arquivo). Cada parte do caminho vira palavra solta.
    pub(crate) fn add_path(&mut self, raw: &str) {
        let p = raw.trim().trim_matches('"').trim().replace('/', "\\");
        if !is_drive_abs(&p) {
            return;
        }
        let l = p.to_lowercase().trim_end_matches('\\').to_string();
        let parts: Vec<&str> = l.get(3..).unwrap_or("").split('\\').filter(|s| !s.is_empty()).collect();
        for (i, seg) in parts.iter().enumerate() {
            // Último componente com extensão (arquivo): vale o nome sem ela.
            let seg = if i + 1 == parts.len() {
                seg.rsplit_once('.').map_or(*seg, |(stem, _)| stem)
            } else {
                seg
            };
            let n = normalize(seg);
            if n.chars().count() >= MIN_NAME {
                self.tokens.insert(n);
            }
        }
        self.paths.push(l);
    }

    /// Texto livre do registro (linha de comando, ícone, lista de pastas): extrai os caminhos.
    pub(crate) fn add_text(&mut self, s: &str) {
        for p in paths_in_text(s) {
            self.add_path(&p);
        }
    }

    /// Processo em execução (só o nome do executável, do snapshot do Toolhelp).
    pub(crate) fn add_process(&mut self, exe: &str) {
        let l = exe.trim().to_lowercase();
        if l.is_empty() {
            return;
        }
        let stem = l.strip_suffix(".exe").unwrap_or(&l).to_string();
        self.add_name(&stem);
        self.running.insert(l);
    }

    fn merge(&mut self, other: InstalledIndex) {
        self.names.extend(other.names);
        self.tokens.extend(other.tokens);
        self.publishers.extend(other.publishers);
        self.paths.extend(other.paths);
        self.running.extend(other.running);
        if self.usage.is_none() {
            self.usage = other.usage;
        }
    }

    /// Pronto para cruzar: inclui a forma real dos caminhos (nome curto 8.3, junção, outra unidade),
    /// descarta caminhos genéricos (uma raiz ou acima dela, ex. `C:\Program Files`) e tira repetidos.
    pub(crate) fn finish(mut self, roots: &[CandidateRoot]) -> Self {
        let root_l: Vec<String> = roots.iter().map(|r| lower(&r.root.path)).collect();
        let win = lower(&sources::win_dir());
        let extra: Vec<String> = self
            .paths
            .par_iter()
            .filter(|p| p.contains('~') || !(root_l.iter().any(|r| is_inside(p, r)) || is_inside(p, &win)))
            .filter_map(|p| {
                let real = fsutil::canonical(Path::new(p.as_str()))
                    .map(|c| lower(&c))
                    .or_else(|| safety::long_path_name(p).map(|l| l.to_lowercase()))?;
                (real != *p).then_some(real)
            })
            .collect();
        self.paths.extend(extra);
        self.paths.retain(|p| !root_l.iter().any(|r| r == p || is_inside(r, p)));
        for v in [&mut self.paths, &mut self.names, &mut self.publishers] {
            v.sort();
            v.dedup();
        }
        self
    }

    /// Cruza a pasta com o que está instalado (só nome e caminho; não lê o disco).
    pub(crate) fn match_folder(&self, path: &Path) -> Match {
        let p = lower(path);
        // Algo citado é a própria pasta, fica dentro dela ou ela fica dentro de algo citado.
        if self
            .paths
            .iter()
            .any(|r| *r == p || is_inside(&p, r) || is_inside(r, &p))
        {
            return Match::Product;
        }
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        let norm = normalize(&name);
        if norm.chars().count() < MIN_NAME
            || self.tokens.contains(&norm)
            || self.names.iter().any(|n| similar(n, &norm))
        {
            return Match::Product;
        }
        if self.publishers.iter().any(|n| similar(n, &norm)) {
            Match::Vendor
        } else {
            Match::None
        }
    }

    /// Algo instalado (ou em execução) tem o nome deste programa ou um parecido: outra versão ou edição.
    pub(crate) fn has_program(&self, name: &str) -> bool {
        let norm = normalize(name);
        norm.chars().count() < MIN_NAME || self.tokens.contains(&norm) || self.names.iter().any(|n| similar(n, &norm))
    }

    pub(crate) fn runs_from(&self, exes: &[String]) -> bool {
        exes.iter().any(|e| self.running.contains(e))
    }

    fn used_since(&self, dir: &Path, exes: &[String], cutoff: i64) -> bool {
        self.usage
            .as_ref()
            .and_then(|u| u.last_for(&[dir.to_string_lossy().into_owned()], exes))
            .is_some_and(|t| t > cutoff)
    }
}

/// Caminhos absolutos dentro de um texto do registro: linha de comando (`"C:\x\a.exe" /s`), ícone
/// (`C:\x\a.exe,0`), `rundll32 "C:\x\a.dll",Entry`, `\??\C:\x\drv.sys` e listas separadas por `;`.
fn paths_in_text(s: &str) -> Vec<String> {
    let expanded = expand_env(s.trim());
    let mut out: Vec<String> = Vec::new();
    for part in expanded.split(';') {
        let part = part.trim();
        let part = part.strip_prefix(r"\??\").unwrap_or(part);
        if part.is_empty() {
            continue;
        }
        if let Some(exe) = registry::exe_from_command(part) {
            out.push(exe);
        }
        out.push(registry::strip_icon_index(part));
        // Trechos entre aspas e cada `X:\...` que aparecer no meio do texto.
        for (i, seg) in part.split('"').enumerate() {
            if i % 2 == 1 {
                out.push(registry::strip_icon_index(seg));
            }
        }
        let bytes = part.as_bytes();
        for i in 1..bytes.len().saturating_sub(1) {
            if bytes[i] == b':' && bytes[i + 1] == b'\\' && bytes[i - 1].is_ascii_alphabetic() {
                let rest = &part[i - 1..];
                let end = rest.find(['"', ',']).unwrap_or(rest.len());
                let tail = &rest[..end];
                out.push(tail.to_string());
                let lower_tail = tail.to_ascii_lowercase();
                for ext in [".exe", ".dll", ".sys"] {
                    if let Some(j) = lower_tail.find(ext) {
                        out.push(tail[..j + ext.len()].to_string());
                    }
                }
            }
        }
    }
    let out: Vec<String> = out
        .into_iter()
        .map(|p| p.trim().trim_matches('"').trim().to_string())
        .filter(|p| is_drive_abs(p))
        .collect();
    // O comando inteiro lido como caminho (`C:\x\a.exe" -Toast`) não é um caminho: com a pasta ainda lá, o
    // Windows responde "nome inválido" (não "não existe") e o programa removido contaria como instalado. Sai,
    // se o caminho limpo que ele começa já está na lista.
    let broken = |p: &str| p[2..].contains(['"', '<', '>', '|', '*', '?', ':']);
    out.iter()
        .filter(|p| !broken(p) || !out.iter().any(|q| !broken(q) && p.starts_with(q.as_str())))
        .cloned()
        .collect()
}

fn utf16_strings(bytes: &[u8]) -> Vec<String> {
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&wide)
        .split(|c: char| c.is_control() || c == '\u{fffd}')
        .filter(|s| s.contains(":\\") || s.contains('%'))
        .map(str::to_string)
        .collect()
}

/// `live_only`: ignora referências que com certeza apontam para algo que não existe mais (o atalho, a regra do
/// Firewall ou a chave que um programa desinstalado deixou não provam que ele ainda está instalado).
type Source = fn(live_only: bool) -> InstalledIndex;

/// O texto cita caminhos e todos sumiram com certeza (unidade ausente ou sem permissão não conta).
fn is_dead(live_only: bool, text: &str) -> bool {
    let paths = if live_only { paths_in_text(text) } else { Vec::new() };
    !paths.is_empty()
        && paths
            .iter()
            .all(|p| registry::check_path(p) == registry::PathState::Missing)
}

/// Fontes do índice (cada uma numa thread).
const SOURCES: &[Source] = &[
    from_uninstall,
    from_store_apps,
    from_services,
    from_com_servers,
    from_app_paths,
    from_run_once,
    from_startup,
    from_scheduled_tasks,
    from_shared_files,
    from_environment,
    from_processes,
    from_usage,
    from_shortcuts,
    from_firewall_rules,
    from_open_with,
];

/// Lê o que está instalado neste PC (só leitura), uma fonte por thread.
pub(crate) fn collect_system(roots: &[CandidateRoot]) -> InstalledIndex {
    collect(SOURCES, false, roots)
}

/// Como `collect_system`, sem as referências mortas nem o histórico de uso: logo depois de uma
/// desinstalação, o que sobrou do próprio programa não pode contar como "instalado".
pub(crate) fn collect_live(roots: &[CandidateRoot]) -> InstalledIndex {
    collect(SOURCES, true, roots)
}

/// Só o que muda de uma hora para outra (programas instalados e processos), para reconferir item por item.
pub(crate) fn collect_volatile(roots: &[CandidateRoot]) -> InstalledIndex {
    collect(&[from_uninstall, from_processes], true, roots)
}

fn collect(sources: &[Source], live_only: bool, roots: &[CandidateRoot]) -> InstalledIndex {
    let parts: Vec<InstalledIndex> = sources.par_iter().map(|f| f(live_only)).collect();
    let mut idx = InstalledIndex::default();
    for p in parts {
        idx.merge(p);
    }
    idx.finish(roots)
}

/// Programas e Recursos: todas as entradas (inclusive componentes do sistema e atualizações), com nome,
/// fabricante e todo caminho citado em qualquer valor (InstallLocation, DisplayIcon, UninstallString...).
fn from_uninstall(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    let dead: HashSet<String> = if live_only {
        registry::dead_uninstall_entries()
    } else {
        HashSet::new()
    };
    for (hive, base) in UNINSTALL_BASES {
        let Some(root) = registry::open(hive, base) else {
            continue;
        };
        for sub in root.enum_keys().flatten() {
            if dead.contains(&registry::display(hive, &format!(r"{base}\{sub}"), None)) {
                continue;
            }
            if !is_guid_like(&sub) {
                idx.add_name(&sub);
            }
            let Ok(k) = root.open_subkey_with_flags(&sub, KEY_READ) else {
                continue;
            };
            for (name, value) in registry::string_values(&k) {
                match name.as_str() {
                    "DisplayName" => idx.add_name(&value),
                    "Publisher" => idx.add_publisher(&value),
                    _ => idx.add_text(&value),
                }
            }
        }
    }
    idx
}

/// Apps da Store: nome do pacote (e cada parte dele), o fabricante (1ª parte) e o nome exibido.
fn from_store_apps(_: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (name, display) in crate::apps::store_package_names() {
        idx.add_name(&name);
        for seg in name.split('.') {
            idx.add_name(seg);
        }
        if let Some(first) = name.split('.').next() {
            idx.add_publisher(first);
        }
        if let Some(d) = display.filter(|d| !d.starts_with('@') && !d.to_ascii_lowercase().starts_with("ms-resource")) {
            idx.add_name(&d);
        }
    }
    idx
}

/// Serviços e drivers: nome, nome exibido, `ImagePath` e `Parameters\ServiceDll`.
fn from_services(_: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    let Some(root) = registry::open(Hive::Hklm, SERVICES) else {
        return idx;
    };
    for name in root.enum_keys().flatten() {
        idx.add_name(&name);
        let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else {
            continue;
        };
        if let Ok(d) = k.get_value::<String, _>("DisplayName")
            && !d.starts_with('@')
        {
            idx.add_name(&d);
        }
        if let Ok(image) = k.get_value::<String, _>("ImagePath") {
            idx.add_text(&image);
        }
        if let Ok(dll) = k
            .open_subkey_with_flags("Parameters", KEY_READ)
            .and_then(|p| p.get_value::<String, _>("ServiceDll"))
        {
            idx.add_text(&dll);
        }
    }
    idx
}

/// Servidores COM registrados (extensões do Explorer, plugins, menus de contexto).
fn from_com_servers(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (hive, base) in [
        (Hive::Hklm, r"SOFTWARE\Classes\CLSID"),
        (Hive::Hklm, r"SOFTWARE\WOW6432Node\Classes\CLSID"),
        (Hive::Hkcu, r"Software\Classes\CLSID"),
    ] {
        if let Some(root) = registry::open(hive, base) {
            add_com_servers(&mut idx, &root, live_only);
        }
    }
    idx
}

/// Executável ou DLL de cada classe de uma chave `CLSID`.
pub(crate) fn add_com_servers(idx: &mut InstalledIndex, root: &winreg::RegKey, live_only: bool) {
    for clsid in root.enum_keys().flatten() {
        for server in ["InprocServer32", "LocalServer32"] {
            if let Ok(v) = root
                .open_subkey_with_flags(format!(r"{clsid}\{server}"), KEY_READ)
                .and_then(|k| k.get_value::<String, _>(""))
                && !is_dead(live_only, &v)
            {
                idx.add_text(&v);
            }
        }
    }
}

/// App Paths: nome do executável, caminho e a pasta `Path`.
fn from_app_paths(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (hive, base) in [
        (Hive::Hklm, registry::APP_PATHS),
        (Hive::Hklm, registry::APP_PATHS_WOW),
        (Hive::Hkcu, registry::APP_PATHS),
    ] {
        let Some(root) = registry::open(hive, base) else {
            continue;
        };
        for sub in root.enum_keys().flatten() {
            let stem = sub.rsplit_once('.').map_or(sub.as_str(), |(stem, _)| stem);
            let Ok(k) = root.open_subkey_with_flags(&sub, KEY_READ) else {
                idx.add_name(stem);
                continue;
            };
            if k.get_value::<String, _>("").is_ok_and(|exe| is_dead(live_only, &exe)) {
                continue;
            }
            idx.add_name(stem);
            for (_, value) in registry::string_values(&k) {
                idx.add_text(&value);
            }
        }
    }
    idx
}

/// RunOnce e o Run lido direto do registro (o Run e as pastas Inicializar também vêm de
/// `apps::startup_entries`, mas o Run 32 bits do usuário não está lá).
fn from_run_once(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (hive, base) in [
        (Hive::Hkcu, RUN_ONCE),
        (Hive::Hklm, RUN_ONCE),
        (Hive::Hklm, RUN_ONCE_WOW),
        (Hive::Hkcu, RUN_WOW),
        (Hive::Hkcu, RUN),
    ] {
        let Some(k) = registry::open(hive, base) else {
            continue;
        };
        for (name, value) in registry::string_values(&k) {
            if is_dead(live_only, &value) {
                continue;
            }
            idx.add_name(&name);
            idx.add_text(&value);
        }
    }
    idx
}

/// Run do usuário e da máquina e pastas Inicializar (atalhos resolvidos).
fn from_startup(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (name, command) in crate::apps::startup_entries() {
        if is_dead(live_only, &command) {
            continue;
        }
        idx.add_name(&name);
        idx.add_text(&command);
    }
    idx
}

/// Tarefas agendadas (cache do Agendador no registro): caminho/nome da tarefa e os caminhos das ações.
fn from_scheduled_tasks(_: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    let Some(root) = registry::open(Hive::Hklm, TASK_CACHE) else {
        return idx;
    };
    for id in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey_with_flags(&id, KEY_READ) else {
            continue;
        };
        if let Ok(path) = k.get_value::<String, _>("Path") {
            for seg in path.split('\\') {
                idx.add_name(seg);
            }
        }
        if let Ok(actions) = k.get_raw_value("Actions") {
            for s in utf16_strings(&actions.bytes) {
                idx.add_text(&s);
            }
        }
    }
    idx
}

/// SharedDLLs (arquivos compartilhados entre programas) e pastas criadas pelo Windows Installer.
fn from_shared_files(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for base in [registry::SHARED_DLLS, registry::SHARED_DLLS_WOW, INSTALLER_FOLDERS] {
        let Some(k) = registry::open(Hive::Hklm, base) else {
            continue;
        };
        for (name, _) in k.enum_values().flatten() {
            if !is_dead(live_only, &name) {
                idx.add_path(&name);
            }
        }
    }
    idx
}

/// Variáveis de ambiente (PATH, JAVA_HOME...): do processo, do usuário e da máquina.
fn from_environment(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    let mut texts: Vec<String> = std::env::vars().map(|(_, v)| v).collect();
    for (hive, base) in [(Hive::Hkcu, "Environment"), (Hive::Hklm, MACHINE_ENV)] {
        if let Some(k) = registry::open(hive, base) {
            texts.extend(registry::string_values(&k).into_iter().map(|(_, v)| v));
        }
    }
    for t in texts {
        for part in expand_env(&t).split(';') {
            if !is_dead(live_only, part) {
                idx.add_path(part);
            }
        }
    }
    idx
}

/// Processos em execução: só os nomes, pelo snapshot do Toolhelp (nenhum handle de processo).
fn from_processes(_: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for p in crate::util::processes::list() {
        idx.add_process(&p.name);
    }
    idx
}

fn from_usage(live_only: bool) -> InstalledIndex {
    // O histórico guarda o uso do programa que acabou de sair.
    if live_only {
        return InstalledIndex::default();
    }
    InstalledIndex {
        usage: Some(Arc::new(UsageIndex::collect())),
        ..Default::default()
    }
}

/// Atalhos do menu Iniciar (do usuário e de todos), da Área de Trabalho e da barra de tarefas: nome do
/// atalho, nome das pastas do menu e o programa de destino. Pega programas portáteis ou instalados sem
/// registro (Scoop, zip) que o usuário ainda abre por atalho. Lê o `.lnk` sem resolver (só leitura).
fn from_shortcuts(live_only: bool) -> InstalledIndex {
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
    };
    let mut idx = InstalledIndex::default();
    let reader = crate::apps::LnkReader::new();
    let target = |p: &Path| reader.target_path(p);
    // (pasta, níveis de subpastas): na Área de Trabalho só o topo (não varre as pastas do usuário).
    let mut dirs: Vec<(PathBuf, u8)> = Vec::new();
    for id in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
        dirs.extend(sources::known_folder(id).map(|d| (d, 3)));
    }
    for id in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
        dirs.extend(sources::known_folder(id).map(|d| (d, 0)));
    }
    if let Some(r) = sources::roaming_appdata() {
        dirs.push((r.join(r"Microsoft\Internet Explorer\Quick Launch"), 2));
    }
    for (dir, depth) in dirs {
        add_shortcuts(&mut idx, &dir, &target, depth, live_only);
    }
    idx
}

/// Atalhos (`.lnk`) de `dir`, descendo até `depth` níveis de subpastas (sem seguir links). `target`
/// devolve o destino de um atalho. Devolve se achou algo que conta como instalado: com `live_only`, a pasta
/// do menu só com atalhos quebrados não vale pelo nome.
fn add_shortcuts(
    idx: &mut InstalledIndex,
    dir: &Path,
    target: &dyn Fn(&Path) -> Option<String>,
    depth: u8,
    live_only: bool,
) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        // Não deu para ler: na dúvida, conta.
        return true;
    };
    let mut found = false;
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else {
            continue;
        };
        let name = e.file_name().to_string_lossy().into_owned();
        if m.is_dir() {
            if depth > 0 && !fsutil::is_reparse(&m) {
                let used = add_shortcuts(idx, &e.path(), target, depth - 1, live_only);
                if used || !live_only {
                    idx.add_name(&name);
                    found = true;
                }
            }
        } else if name.to_lowercase().ends_with(".lnk") {
            let t = target(&e.path());
            if t.as_deref().is_some_and(|t| is_dead(live_only, t)) {
                continue;
            }
            found = true;
            idx.add_name(&name[..name.len() - 4]);
            if let Some(t) = t {
                idx.add_text(&t);
            }
        }
    }
    found
}

const FIREWALL_RULES: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";

/// Regras do Firewall do Windows: o executável de cada regra (`App=...`).
fn from_firewall_rules(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    if let Some(k) = registry::open(Hive::Hklm, FIREWALL_RULES) {
        for (_, rule) in registry::string_values(&k) {
            for app in firewall_apps(&rule) {
                if !is_dead(live_only, &app) {
                    idx.add_text(&app);
                }
            }
        }
    }
    idx
}

/// Executáveis citados numa regra do firewall (`v2.33|Action=Allow|App=C:\x\a.exe|Name=...|`).
fn firewall_apps(rule: &str) -> Vec<String> {
    rule.split('|')
        .filter_map(|f| f.strip_prefix("App="))
        .map(expand_env)
        .filter(|p| is_drive_abs(p))
        .collect()
}

/// "Abrir com" e associações de arquivo: `Classes\Applications\<exe>` (programa escolhido pelo usuário,
/// inclusive portátil) e os tipos de arquivo do usuário (`HKCU\Software\Classes`).
fn from_open_with(live_only: bool) -> InstalledIndex {
    let mut idx = InstalledIndex::default();
    for (hive, base) in [
        (Hive::Hkcu, r"Software\Classes"),
        (Hive::Hklm, r"SOFTWARE\Classes\Applications"),
    ] {
        if let Some(k) = registry::open(hive, base) {
            add_open_commands(&mut idx, &k, live_only);
        }
    }
    idx
}

/// Comando "abrir" (`<chave>\shell\open\command`) de cada subchave de `classes` e de `Applications`.
pub(crate) fn add_open_commands(idx: &mut InstalledIndex, classes: &winreg::RegKey, live_only: bool) {
    let mut add = |k: &winreg::RegKey| {
        for sub in k.enum_keys().flatten() {
            if let Ok(cmd) = k
                .open_subkey_with_flags(format!(r"{sub}\shell\open\command"), KEY_READ)
                .and_then(|c| c.get_value::<String, _>(""))
                && !is_dead(live_only, &cmd)
            {
                idx.add_text(&cmd);
            }
        }
    };
    add(classes);
    if let Ok(apps) = classes.open_subkey_with_flags("Applications", KEY_READ) {
        add(&apps);
    }
}

// ---------------------------------------------------------------------------
// Análise de uma pasta
// ---------------------------------------------------------------------------

/// Por que uma pasta NÃO é órfã (para os testes e o teste manual de falsos positivos).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    /// Exclusão fixa, pasta protegida (`safety`), raiz ou nome que não identifica programa.
    Excluded,
    /// Casa com algo instalado (nome, fabricante ou caminho).
    InUse,
    /// É ou tem dentro link simbólico/junção.
    Link,
    /// Algo dentro mudou há menos de 30 dias (ou não tem data).
    Recent,
    /// Um executável dela está rodando.
    Running,
    /// O Windows registrou uso de um executável dela há menos de 30 dias.
    RecentlyUsed,
    /// Tem cara de saves ou dados de jogo (`looks_like_game_data`).
    Saves,
    /// Pasta de instalação com executável (pode ser programa portátil) ou pasta de dados com executável
    /// no topo (programa instalado só para o usuário).
    Programs,
    /// Algo dentro não pôde ser lido.
    Unreadable,
    /// Grande demais para analisar até o fim.
    TooBig,
    Cancelled,
}

/// Pasta órfã encontrada.
#[derive(Debug, Clone)]
pub(crate) struct OrphanFolder {
    pub path: PathBuf,
    pub size: u64,
    /// Data mais recente de tudo dentro (segundos Unix).
    pub modified: Option<i64>,
    /// Remover exige administrador e o FreeBoost não está elevado.
    pub needs_admin: bool,
}

pub(crate) struct Inspection {
    pub size: u64,
    newest: Option<i64>,
    pub exes: Vec<String>,
    /// Há executável na própria pasta ou numa subpasta direta (`Update.exe`, `app-1.2.3\App.exe`,
    /// `bin\tool.exe`): é um programa instalado, não sobra.
    pub shallow_exe: bool,
}

/// Arquivo que indica saves ou dados de jogo: "save" no nome, extensão `.sav` ou o log que todo jogo
/// Unity cria na pasta de dados dele (`Player.log`, `output_log.txt`).
pub(crate) fn looks_like_game_data(name_lower: &str) -> bool {
    name_lower.contains("save")
        || name_lower.ends_with(".sav")
        || matches!(name_lower, "player.log" | "player-prev.log" | "output_log.txt")
}

impl Inspection {
    fn touch(&mut self, t: Option<i64>, cutoff: i64) -> Result<(), Keep> {
        match t {
            Some(t) if t <= cutoff => {
                self.newest = Some(self.newest.map_or(t, |n| n.max(t)));
                Ok(())
            }
            _ => Err(Keep::Recent),
        }
    }
}

/// Lê a pasta inteira (sem seguir links): tamanho, data mais recente e executáveis. Para no primeiro
/// motivo para não apagar.
fn inspect(dir: &Path, cutoff: i64, cancel: &AtomicBool, scanned: &AtomicU64) -> Result<Inspection, Keep> {
    inspect_tree(dir, Some(cutoff), cancel, scanned, |_, _| {})
}

/// `cutoff: None` (restos de um programa recém-desinstalado): sem a regra de idade, e saves não param a
/// leitura (quem chama decide em `visit`). Links, caminhos protegidos e limites continuam valendo.
pub(crate) fn inspect_tree(
    dir: &Path,
    cutoff: Option<i64>,
    cancel: &AtomicBool,
    scanned: &AtomicU64,
    mut visit: impl FnMut(&Path, &fs::Metadata),
) -> Result<Inspection, Keep> {
    let mut ins = Inspection {
        size: 0,
        newest: None,
        exes: Vec::new(),
        shallow_exe: false,
    };
    let m = fs::symlink_metadata(dir).map_err(|_| Keep::Unreadable)?;
    if !m.is_dir() || fsutil::is_reparse(&m) {
        return Err(Keep::Link);
    }
    if let Some(cutoff) = cutoff {
        ins.touch(fsutil::mtime_unix(&m), cutoff)?;
    }
    visit(dir, &m);
    // (pasta, profundidade): 1 = a própria pasta.
    let mut stack = vec![(dir.to_path_buf(), 1u32)];
    let mut entries = 0u64;
    while let Some((d, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Keep::Cancelled);
        }
        for e in fs::read_dir(&d).map_err(|_| Keep::Unreadable)? {
            if cancel.load(Ordering::Relaxed) {
                return Err(Keep::Cancelled);
            }
            let e = e.map_err(|_| Keep::Unreadable)?;
            entries += 1;
            scanned.fetch_add(1, Ordering::Relaxed);
            if entries > MAX_ENTRIES {
                return Err(Keep::TooBig);
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if cutoff.is_some() && looks_like_game_data(&name) {
                return Err(Keep::Saves);
            }
            let path = e.path();
            if safety::is_protected_path(&path.to_string_lossy()) {
                return Err(Keep::Excluded);
            }
            // No Windows, os dados vêm da própria listagem e não seguem links.
            let m = e.metadata().map_err(|_| Keep::Unreadable)?;
            if fsutil::is_reparse(&m) {
                return Err(Keep::Link);
            }
            if let Some(cutoff) = cutoff {
                ins.touch(fsutil::mtime_unix(&m), cutoff)?;
            }
            visit(&path, &m);
            if m.is_dir() {
                stack.push((path, depth + 1));
            } else {
                ins.size += m.len();
                if name.ends_with(".exe") {
                    ins.shallow_exe |= depth <= 2;
                    ins.exes.push(name);
                }
            }
        }
    }
    Ok(ins)
}

/// Contexto de uma análise (varredura ou re-checagem antes de apagar).
struct Ctx<'a> {
    index: &'a InstalledIndex,
    roots: &'a [CandidateRoot],
    root_l: Vec<String>,
    cutoff: i64,
    elevated: bool,
    cancel: &'a AtomicBool,
    scanned: &'a AtomicU64,
}

impl<'a> Ctx<'a> {
    fn new(cfg: &'a OrphanScan, index: &'a InstalledIndex, cancel: &'a AtomicBool, scanned: &'a AtomicU64) -> Self {
        Self {
            index,
            roots: &cfg.roots,
            root_l: cfg.roots.iter().map(|r| lower(&r.root.path)).collect(),
            cutoff: fsutil::now_unix() - cfg.min_age_days * 86_400,
            elevated: cfg.elevated,
            cancel,
            scanned,
        }
    }

    /// Checagens só de caminho: exclusões fixas, `safety`, raízes e pastas sensíveis.
    fn allowed(&self, p: &Path, level: u8) -> bool {
        let Some(name) = p.file_name().map(|n| n.to_string_lossy()) else {
            return false;
        };
        let l = lower(p);
        let parent_ok = level == 1
            || p.parent()
                .and_then(Path::file_name)
                .is_some_and(|n| !is_excluded_name(&n.to_string_lossy()));
        parent_ok
            && !is_excluded_name(&name)
            && (level == 1 || !is_shared_component(&name))
            && safety::ensure_path_allowed(&p.to_string_lossy()).is_ok()
            && !fsutil::is_dangerous_root(p)
            && !self.root_l.iter().any(|r| *r == l || is_inside(r, &l))
    }

    /// Veredito completo de uma pasta.
    fn verdict(&self, path: &Path, root: &CandidateRoot, level: u8) -> Result<OrphanFolder, Keep> {
        if !self.allowed(path, level) {
            return Err(Keep::Excluded);
        }
        if !root.contains_real_dir(path) {
            return Err(Keep::Link);
        }
        if self.index.match_folder(path) != Match::None {
            return Err(Keep::InUse);
        }
        // Subpasta de fabricante: a pasta do fabricante tem que continuar sendo só "de fabricante" (na
        // re-checagem antes de apagar ela pode ter passado a ser de um programa instalado).
        if level == 2
            && path
                .parent()
                .is_none_or(|v| self.index.match_folder(v) == Match::Product)
        {
            return Err(Keep::InUse);
        }
        let ins = inspect(path, self.cutoff, self.cancel, self.scanned)?;
        if self.index.runs_from(&ins.exes) {
            return Err(Keep::Running);
        }
        // Pasta de instalação com qualquer executável, ou pasta de dados com executável logo no topo
        // (programa instalado só para o usuário, sem registro: Squirrel/Electron, zip).
        if (root.kind == RootKind::Install && !ins.exes.is_empty()) || ins.shallow_exe {
            return Err(Keep::Programs);
        }
        if self.index.used_since(path, &ins.exes, self.cutoff) {
            return Err(Keep::RecentlyUsed);
        }
        Ok(OrphanFolder {
            path: path.to_path_buf(),
            size: ins.size,
            modified: ins.newest,
            needs_admin: root.needs_admin && !self.elevated,
        })
    }

    /// Raiz e nível (1 = direto na raiz, 2 = dentro de uma pasta de 1º nível) de um caminho.
    fn locate(&self, p: &Path) -> Option<(&'a CandidateRoot, u8)> {
        let parent = p.parent()?;
        let pl = lower(parent);
        if let Some(i) = self.root_l.iter().position(|r| *r == pl) {
            return Some((&self.roots[i], 1));
        }
        let gl = lower(parent.parent()?);
        let i = self.root_l.iter().position(|r| *r == gl)?;
        Some((&self.roots[i], 2))
    }
}

/// Subpastas reais (sem links/junções).
pub(crate) fn list_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| matches!(e.metadata(), Ok(m) if m.is_dir() && !fsutil::is_reparse(&m)))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

struct Candidate {
    path: PathBuf,
    root: usize,
    level: u8,
}

/// Pastas de 1º nível que não casam com nada, mais as subpastas das pastas de fabricante.
fn list_candidates(ctx: &Ctx) -> Vec<Candidate> {
    let level1: Vec<(usize, PathBuf)> = ctx
        .roots
        .par_iter()
        .enumerate()
        .filter(|(_, r)| r.root.is_current())
        .flat_map_iter(|(i, r)| list_dirs(&r.root.path).into_iter().map(move |p| (i, p)))
        .collect();
    level1
        .par_iter()
        .flat_map_iter(|(i, p)| {
            if ctx.cancel.load(Ordering::Relaxed) || !ctx.allowed(p, 1) {
                return Vec::new();
            }
            match ctx.index.match_folder(p) {
                Match::None => vec![Candidate {
                    path: p.clone(),
                    root: *i,
                    level: 1,
                }],
                Match::Product => Vec::new(),
                Match::Vendor if ctx.roots[*i].contains_real_dir(p) => list_dirs(p)
                    .into_iter()
                    .take(MAX_CHILDREN)
                    .filter(|c| ctx.allowed(c, 2))
                    .map(|c| Candidate {
                        path: c,
                        root: *i,
                        level: 2,
                    })
                    .collect(),
                Match::Vendor => Vec::new(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Varredura e limpeza
// ---------------------------------------------------------------------------

/// Como a limpeza remove a pasta (depois de todas as checagens).
#[derive(Debug, Clone)]
pub(crate) enum Remover {
    RecycleBin,
    /// Só nos testes: move para uma pasta temporária (nada vai para a Lixeira de verdade).
    #[cfg(test)]
    MoveTo(PathBuf),
}

/// Configuração do grupo (o sistema real ou, nos testes, pastas temporárias e um índice montado à mão).
pub(crate) struct OrphanScan {
    pub roots: Vec<CandidateRoot>,
    /// `None` = lê o que está instalado neste PC (na varredura e de novo antes de apagar).
    pub index: Option<InstalledIndex>,
    pub elevated: bool,
    pub min_age_days: i64,
    pub remover: Remover,
}

impl OrphanScan {
    pub(crate) fn system() -> Self {
        Self {
            roots: system_roots(),
            index: None,
            elevated: crate::util::is_elevated(),
            min_age_days: MIN_AGE_DAYS,
            remover: Remover::RecycleBin,
        }
    }

    fn index(&self) -> InstalledIndex {
        match &self.index {
            Some(i) => i.clone().finish(&self.roots),
            None => collect_system(&self.roots),
        }
    }
}

enum Msg {
    Visit(PathBuf),
    Finished(PathBuf),
}

/// Procura as pastas órfãs. `progress(fração, pasta atual)` roda na thread que
/// chamou (as análises rodam no pool do rayon e avisam por um canal).
pub(crate) fn scan(
    cfg: &OrphanScan,
    cancel: &AtomicBool,
    scanned: &AtomicU64,
    progress: &mut dyn FnMut(f32, &Path),
) -> Vec<OrphanFolder> {
    let index = cfg.index();
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let ctx = Ctx::new(cfg, &index, cancel, scanned);
    let candidates = list_candidates(&ctx);
    let n = candidates.len().max(1) as f32;
    let (tx, rx) = mpsc::channel::<Msg>();
    std::thread::scope(|s| {
        let (candidates, ctx) = (&candidates, &ctx);
        let worker = s.spawn(move || {
            candidates
                .par_iter()
                .map_with(tx, |tx, c| {
                    let _ = tx.send(Msg::Visit(c.path.clone()));
                    let found = ctx.verdict(&c.path, &ctx.roots[c.root], c.level).ok();
                    let _ = tx.send(Msg::Finished(c.path.clone()));
                    found
                })
                .flatten()
                .collect::<Vec<OrphanFolder>>()
        });
        let mut done = 0usize;
        for msg in rx {
            match msg {
                Msg::Visit(p) => {
                    progress(done as f32 / n, &p);
                }
                Msg::Finished(p) => {
                    done += 1;
                    progress(done as f32 / n, &p);
                }
            }
        }
        worker.join().unwrap_or_default()
    })
}

#[derive(Debug, Default)]
pub(crate) struct CleanOutcome {
    /// Puladas porque exigem administrador.
    pub needs_admin: u64,
    /// Não foram para a Lixeira (e nada delas foi apagado).
    pub recycle_failed: u64,
}

/// Re-checa cada pasta selecionada (índice novo, conteúdo, idade, links, `safety`) e manda para a
/// Lixeira só as que continuam órfãs. Pasta que agora casa com algo instalado ou virou link é pulada.
pub(crate) fn clean(
    cfg: &OrphanScan,
    paths: &[PathBuf],
    stats: &mut DeleteStats,
    completed: impl FnMut(),
) -> CleanOutcome {
    clean_with(cfg, paths, stats, completed, |path| match &cfg.remover {
        Remover::RecycleBin => crate::backups::recycle_bin(path),
        #[cfg(test)]
        Remover::MoveTo(dest) => fs::rename(path, dest.join(path.file_name().unwrap_or_default())),
    })
}

fn clean_with(
    cfg: &OrphanScan,
    paths: &[PathBuf],
    stats: &mut DeleteStats,
    mut completed: impl FnMut(),
    mut recycle: impl FnMut(&Path) -> std::io::Result<()>,
) -> CleanOutcome {
    let mut out = CleanOutcome::default();
    if paths.is_empty() {
        return out;
    }
    let index = cfg.index();
    let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
    let ctx = Ctx::new(cfg, &index, &cancel, &scanned);
    for path in paths {
        let Some((root, level)) = ctx.locate(path).filter(|(_, level)| ctx.allowed(path, *level)) else {
            stats.skipped += 1;
            completed();
            continue;
        };
        // O índice é compartilhado, mas o conteúdo pode mudar enquanto a Lixeira move outra pasta.
        // Abra e examine esta pasta somente quando chegar a vez dela, com o handle aberto até o fim.
        let attempted = fsutil::with_verified_dir(path, |path, guard| {
            let Ok(folder) = ctx.verdict(path, root, level) else {
                return Ok(false);
            };
            if folder.needs_admin {
                out.needs_admin += 1;
                return Ok(false);
            }
            if !root.contains_real_dir(path) {
                return Ok(false);
            }
            let removed = fsutil::verify_dir_handle(path, guard).and_then(|()| recycle(path));
            if removed
                .as_ref()
                .is_err_and(|err| err.kind() != std::io::ErrorKind::NotFound)
            {
                out.recycle_failed += 1;
            }
            stats.record_recycled(removed.map(|()| folder.size));
            Ok(true)
        });
        if !matches!(attempted, Ok(true)) {
            stats.skipped += 1;
        }
        completed();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::{TempDir, junction, set_age_days, set_dir_age_days};

    #[test]
    fn names_are_normalized() {
        assert_eq!(normalize("OBS Studio"), "obsstudio");
        assert_eq!(normalize("obs-studio"), "obsstudio");
        assert_eq!(normalize("Mozilla Corporation"), "mozilla");
        assert_eq!(normalize("JetBrains s.r.o."), "jetbrains");
        assert_eq!(normalize("Audacity 3.4.2 (64-bit)"), "audacity");
        assert_eq!(normalize("Ação Software Ltda"), "acao");
        assert_eq!(normalize("obs64"), "obs");
        assert_eq!(normalize("Notepad++"), "notepad");
        assert_eq!(normalize("IntelliJIdea2023.1"), "intellijidea");
        assert_eq!(normalize("Foo App v2 x64 Setup"), "fooapp");
        assert_eq!(normalize("Software Inc."), "");
        assert!(similar("intellijideacommunity", "intellijidea"));
        assert!(!similar("google", "go"), "nomes curtos só por igualdade");
    }

    #[test]
    fn fixed_exclusions() {
        for n in [
            "Microsoft",
            "Microsoft.NET",
            "Windows Defender",
            "Packages",
            "Temp",
            "Programs",
            "Package Cache",
            "Common Files",
            "{0B0F2C67-5B1A-4B2B-9C32-1C1C3F4E9A11}",
            "regid.1991-06.com.microsoft",
            "matplotlib",
            ".minecraft",
            "NVIDIA Corporation",
            "Intel",
            "Realtek",
            "Razer",
            "Logitech",
            "AMD",
            "FACEIT",
            "Gamers Club",
            "Riot Games",
            "EasyAntiCheat",
            "BattlEye",
            "Steam",
            "Valve",
            "Epic Games",
            "Counter-Strike 2",
            "npm",
            "Python",
            "Google",
            "Mozilla",
            "Thunderbird",
            "FreeBoost",
            "1234",
            "a1b2c3d4e5f60718293a",
            "x6",
        ] {
            assert!(is_excluded_name(n), "deveria excluir: {n}");
        }
        for n in [
            "OldApp",
            "Macromedia",
            "Audacity",
            "Flash Player",
            "digital-tool",
            "LeftoverInstall",
        ] {
            assert!(!is_excluded_name(n), "não deveria excluir: {n}");
        }
        assert!(is_shared_component("Shared Components"));
        assert!(is_shared_component("Updater"));
        assert!(!is_shared_component("Flash Player"));
    }

    fn sample_index() -> InstalledIndex {
        let mut idx = InstalledIndex::default();
        idx.add_name("OBS Studio");
        idx.add_name("Acrobat Reader");
        idx.add_publisher("Adobe Inc.");
        idx.add_text(r#""C:\Apps\Foo Bar\foo.exe" --tray"#);
        idx.add_text(r#"rundll32.exe "D:\Tools\Shell Ext\ext.dll",Entry"#);
        idx.add_process("tbx_helper.exe");
        idx
    }

    #[test]
    fn folders_are_matched_by_name_vendor_and_path() {
        let roots = vec![CandidateRoot {
            root: fsutil::RuleRoot::new(Path::new(r"C:\Users\x\AppData\Roaming"), Path::new("")),
            kind: RootKind::Data,
            needs_admin: false,
        }];
        let idx = sample_index().finish(&roots);
        let m = |p: &str| idx.match_folder(Path::new(p));
        let r = r"C:\Users\x\AppData\Roaming";
        assert_eq!(m(&format!(r"{r}\obs-studio")), Match::Product);
        assert_eq!(
            m(&format!(r"{r}\OBS")),
            Match::Product,
            "palavra solta do nome (por igualdade)"
        );
        assert_eq!(
            m(&format!(r"{r}\Obsidian")),
            Match::None,
            "'obs' é curto demais para casar por trecho"
        );
        assert_eq!(
            m(&format!(r"{r}\Foo Bar")),
            Match::Product,
            "parte de um caminho citado"
        );
        assert_eq!(
            m(&format!(r"{r}\Shell Ext")),
            Match::Product,
            "caminho entre aspas no meio do texto"
        );
        assert_eq!(m(r"C:\Apps\Foo Bar"), Match::Product, "a própria pasta citada");
        assert_eq!(m(r"C:\Apps"), Match::Product, "contém algo citado");
        assert_eq!(
            m(&format!(r"{r}\Adobe")),
            Match::Vendor,
            "fabricante: analisa as subpastas"
        );
        assert_eq!(m(&format!(r"{r}\Adobe\Acrobat")), Match::Product);
        assert_eq!(m(&format!(r"{r}\Adobe\Flash Player")), Match::None);
        assert_eq!(m(&format!(r"{r}\OldThing")), Match::None);
        assert_eq!(m(&format!(r"{r}\Tbx Helper")), Match::Product, "nome de processo");
        assert!(idx.runs_from(&["tbx_helper.exe".into()]));
        // Caminho genérico citado (a própria raiz ou acima) não "possui" tudo o que há dentro.
        let mut generic = InstalledIndex::default();
        generic.add_path(r"C:\Users\x\AppData\Roaming\");
        generic.add_path(r"C:\");
        let generic = generic.finish(&roots);
        assert_eq!(generic.match_folder(Path::new(&format!(r"{r}\OldThing"))), Match::None);
    }

    #[test]
    fn paths_are_extracted_from_registry_texts() {
        let p = paths_in_text(r#""C:\Program Files\X\x.exe" /min"#);
        assert!(p.contains(&r"C:\Program Files\X\x.exe".to_string()), "{p:?}");
        let p = paths_in_text(r"\??\C:\Program Files\Drv\drv.sys");
        assert!(p.contains(&r"C:\Program Files\Drv\drv.sys".to_string()), "{p:?}");
        let p = paths_in_text(r"C:\Tools\app.exe,0");
        assert!(p.contains(&r"C:\Tools\app.exe".to_string()), "{p:?}");
        let p = paths_in_text(r"C:\a;D:\b\c");
        assert!(
            p.contains(&r"C:\a".to_string()) && p.contains(&r"D:\b\c".to_string()),
            "{p:?}"
        );
        assert!(paths_in_text("MsiExec.exe /X{1}").is_empty());
    }

    /// Regressão: o Greenshot removido deixou `"...\Greenshot.exe" -ToastActivated` num CLSID; com a pasta dele
    /// ainda lá, a referência não contava como morta e os restos não apareciam.
    #[test]
    fn a_command_with_a_missing_exe_is_dead_even_if_the_folder_remains() {
        let t = TempDir::new("dead-command");
        let dir = t.0.join("Green Shot");
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Greenshot.exe").to_string_lossy().into_owned();
        let dll = dir.join("ext.dll").to_string_lossy().into_owned();
        let forms = [
            format!(r#""{exe}" -ToastActivated"#),
            format!(r#""{exe}" --openfile "%1""#),
            format!(r#""{exe}""#),
            format!(r#""{exe}",0"#),
            format!("{exe},-101"),
            format!("{exe} -ToastActivated"),
            format!(r#"{exe} "%1""#),
            format!("{exe} /prefetch:1"),
            format!("{exe} -filter *.png"),
            format!(r#"rundll32 "{dll}",Entry"#),
            format!(r#"rundll32.exe {dll},Entry"#),
            format!(r#""{dll}",Entry"#),
        ];
        for text in &forms {
            assert!(is_dead(true, text), "{text}: {:?}", paths_in_text(text));
        }
        // Com o arquivo lá, as mesmas formas continuam valendo como instaladas.
        t.file(r"Green Shot\Greenshot.exe", 1);
        t.file(r"Green Shot\ext.dll", 1);
        for text in &forms {
            assert!(!is_dead(true, text), "{text}: {:?}", paths_in_text(text));
        }
        // Na dúvida continua instalado: unidade ausente.
        let absent = ('D'..='Z')
            .find(|d| fs::metadata(format!(r"{d}:\")).is_err())
            .expect("uma letra de unidade livre");
        assert!(!is_dead(true, &format!(r#""{absent}:\App\app.exe" -ToastActivated"#)));
    }

    /// Envelhece tudo dentro de `dir` (arquivos e pastas, de baixo para cima), sem tocar em links.
    fn age_tree(dir: &Path, days: u64) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if fsutil::is_reparse(&m) {
                continue;
            }
            if m.is_dir() {
                age_tree(&e.path(), days);
            } else {
                set_age_days(&e.path(), days);
            }
        }
        set_dir_age_days(dir, days);
    }

    struct Fixture {
        t: TempDir,
        victim: TempDir,
        roaming: PathBuf,
        pf: PathBuf,
    }

    /// Duas raízes temporárias (dados e instalação) com um caso de cada regra.
    fn fixture() -> Fixture {
        let t = TempDir::new("orphans");
        let victim = TempDir::new("orphans-victim");
        victim.file("precioso.txt", 5);
        let roaming = t.0.join("roaming");
        let pf = t.0.join("pf");
        // Órfãs.
        t.file(r"roaming\OldApp\settings.ini", 100);
        t.file(r"roaming\OldApp\sub\cache.bin", 50);
        t.file(r"roaming\Adobe\Flash Player\prefs.dat", 30);
        t.file(r"pf\LeftoverInstall\lib.dll", 70);
        t.file(r"roaming\SwapMe\a.txt", 10);
        // Casam com algo instalado.
        t.file(r"roaming\obs-studio\basic.ini", 10);
        t.file(r"roaming\Adobe\Acrobat\x.dat", 10);
        // Exclusões e regras de conteúdo.
        t.file(r"roaming\Adobe\Common\x.dat", 10);
        t.file(r"roaming\Microsoft\x.dat", 10);
        t.file(r"roaming\FACEIT\x.dat", 10);
        t.file(r"roaming\Quester\SaveGames\slot1.dat", 10);
        t.file(r"roaming\ToolBox\tbx_helper.exe", 10);
        t.file(r"roaming\WithLink\x.dat", 10);
        t.file(r"pf\PortableTool\tool.exe", 10);
        t.file(r"roaming\RecentApp\new.dat", 10);
        // Junções: na raiz (nunca listada) e dentro de uma pasta.
        junction(&roaming.join("LinkDir"), &victim.0);
        junction(&roaming.join(r"WithLink\inner"), &victim.0);
        for dir in [&roaming, &pf] {
            for e in fs::read_dir(dir).unwrap().flatten() {
                if e.file_name() != "RecentApp" && !fsutil::is_reparse(&e.metadata().unwrap()) {
                    age_tree(&e.path(), 40);
                }
            }
        }
        Fixture { t, victim, roaming, pf }
    }

    fn config(f: &Fixture, index: InstalledIndex) -> OrphanScan {
        let trash = f.t.0.join("trash");
        fs::create_dir_all(&trash).unwrap();
        OrphanScan {
            roots: vec![
                CandidateRoot {
                    root: fsutil::RuleRoot::new(&f.roaming, Path::new("")),
                    kind: RootKind::Data,
                    needs_admin: false,
                },
                CandidateRoot {
                    root: fsutil::RuleRoot::new(&f.pf, Path::new("")),
                    kind: RootKind::Install,
                    needs_admin: true,
                },
            ],
            index: Some(index),
            elevated: false,
            min_age_days: MIN_AGE_DAYS,
            remover: Remover::MoveTo(trash),
        }
    }

    fn found_names(found: &[OrphanFolder], base: &Path) -> Vec<String> {
        let mut v: Vec<String> = found
            .iter()
            .map(|f| f.path.strip_prefix(base).unwrap().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn scan_finds_only_real_orphans() {
        let f = fixture();
        let cfg = config(&f, sample_index());
        let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
        let mut ticks = 0;
        let found = scan(&cfg, &cancel, &scanned, &mut |frac, _| {
            assert!((0.0..=1.0).contains(&frac));
            ticks += 1;
        });
        assert_eq!(
            found_names(&found, &f.t.0),
            vec![
                r"pf\LeftoverInstall",
                r"roaming\Adobe\Flash Player",
                r"roaming\OldApp",
                r"roaming\SwapMe"
            ]
        );
        assert!(ticks > 0 && scanned.load(Ordering::Relaxed) > 0);
        let old = found.iter().find(|o| o.path.ends_with("OldApp")).unwrap();
        assert_eq!(old.size, 150);
        assert!(old.modified.is_some_and(|m| m < fsutil::now_unix() - 30 * 86_400));
        assert!(!old.needs_admin);
        let pf = found.iter().find(|o| o.path.ends_with("LeftoverInstall")).unwrap();
        assert!(pf.needs_admin, "Arquivos de Programas sem administrador");

        // Os motivos de cada pasta que ficou de fora.
        let idx = sample_index().finish(&cfg.roots);
        let ctx = Ctx::new(&cfg, &idx, &cancel, &scanned);
        let why = |rel: &str| {
            let p = f.t.0.join(rel);
            let (root, level) = ctx.locate(&p).unwrap();
            ctx.verdict(&p, root, level).unwrap_err()
        };
        assert_eq!(why(r"roaming\obs-studio"), Keep::InUse);
        assert_eq!(why(r"roaming\Adobe"), Keep::InUse);
        assert_eq!(why(r"roaming\Adobe\Acrobat"), Keep::InUse);
        assert_eq!(why(r"roaming\Adobe\Common"), Keep::Excluded);
        assert_eq!(why(r"roaming\Microsoft"), Keep::Excluded);
        assert_eq!(why(r"roaming\FACEIT"), Keep::Excluded);
        assert_eq!(why(r"roaming\Quester"), Keep::Saves);
        assert_eq!(why(r"roaming\ToolBox"), Keep::Running);
        assert_eq!(why(r"roaming\WithLink"), Keep::Link);
        assert_eq!(why(r"roaming\LinkDir"), Keep::Link);
        assert_eq!(why(r"roaming\RecentApp"), Keep::Recent);
        assert_eq!(why(r"pf\PortableTool"), Keep::Programs);
    }

    #[test]
    fn min_age_is_respected() {
        let f = fixture();
        let mut cfg = config(&f, sample_index());
        cfg.min_age_days = 60;
        let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
        let found = scan(&cfg, &cancel, &scanned, &mut |_, _| {});
        assert!(found.is_empty(), "nada tem mais de 60 dias: {found:?}");
    }

    #[test]
    fn clean_revalidates_every_folder() {
        let f = fixture();
        let cfg = config(&f, sample_index());
        let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
        let found = scan(&cfg, &cancel, &scanned, &mut |_, _| {});
        assert_eq!(found.len(), 4);
        let mut paths: Vec<PathBuf> = found.iter().map(|o| o.path.clone()).collect();
        // Entre a varredura e a limpeza: OldApp foi reinstalado e SwapMe virou junção para outra pasta.
        let mut now = sample_index();
        now.add_name("Old App");
        let swap = f.roaming.join("SwapMe");
        fs::remove_dir_all(&swap).unwrap();
        junction(&swap, &f.victim.0);
        // Caminho fora das raízes (estado adulterado) também é recusado.
        paths.push(f.victim.0.clone());
        let cfg = config(&f, now);
        let mut stats = DeleteStats::default();
        let mut completed = 0;
        let out = clean(&cfg, &paths, &mut stats, || completed += 1);
        assert_eq!(completed, paths.len());
        assert_eq!(stats.deleted, 1, "só o Flash Player");
        assert_eq!((stats.freed, stats.recycled), (0, 30));
        assert_eq!(stats.skipped, 4);
        assert_eq!(out.needs_admin, 1);
        assert_eq!(out.recycle_failed, 0);
        assert!(!f.roaming.join(r"Adobe\Flash Player").exists());
        assert!(f.t.0.join(r"trash\Flash Player\prefs.dat").exists());
        assert!(f.roaming.join(r"OldApp\settings.ini").exists());
        assert!(f.pf.join(r"LeftoverInstall\lib.dll").exists());
        assert!(f.victim.0.join("precioso.txt").exists());
        // A junção some antes do Drop das pastas temporárias (não apaga nada do alvo).
        let _ = fs::remove_dir(&swap);
    }

    #[test]
    fn rechecks_nested_changes_since_recycling_the_previous_folder() {
        let t = TempDir::new("orphans-recheck");
        let root = t.0.join("roaming");
        let first = root.join("OldProgram");
        let second = root.join("OtherProgram");
        let changed = t.file(r"roaming\OtherProgram\sub\data.ini", 8);
        t.file(r"roaming\OldProgram\data.ini", 4);
        age_tree(&root, 40);
        let cfg = OrphanScan {
            roots: vec![CandidateRoot {
                root: fsutil::RuleRoot::new(&root, Path::new("")),
                kind: RootKind::Data,
                needs_admin: false,
            }],
            index: Some(InstalledIndex::default()),
            elevated: false,
            min_age_days: MIN_AGE_DAYS,
            remover: Remover::MoveTo(t.0.clone()),
        };
        let mut stats = DeleteStats::default();
        let completed = std::cell::Cell::new(0);
        let out = clean_with(
            &cfg,
            &[t.0.join("OutsideRoot"), first.clone(), second],
            &mut stats,
            || completed.set(completed.get() + 1),
            |path| {
                assert_eq!(path, first);
                assert_eq!(completed.get(), 1, "the previous folder was already reported");
                fs::write(&changed, b"new preferences")?;
                fs::rename(path, t.0.join(path.file_name().unwrap()))
            },
        );
        assert_eq!(completed.get(), 3);
        assert!(t.0.join("OldProgram").is_dir());
        assert_eq!(fs::read(changed).unwrap(), b"new preferences");
        assert!(!t.0.join("OtherProgram").exists());
        assert_eq!((stats.deleted, stats.skipped, out.recycle_failed), (1, 2, 0));
    }

    #[test]
    fn verified_dir_refuses_links_and_swapped_parents() {
        let t = TempDir::new("orphans-dir");
        let other = TempDir::new("orphans-dir-target");
        fs::create_dir_all(other.0.join("inner")).unwrap();
        fs::create_dir_all(t.0.join("real")).unwrap();
        junction(&t.0.join("link"), &other.0);
        assert!(fsutil::with_verified_dir(&t.0.join("real"), |_, _| Ok(())).is_ok());
        assert!(fsutil::with_verified_dir(&t.0.join("link"), |_, _| Ok(())).is_err());
        // A pasta acima é uma junção: o caminho final muda e a pasta é recusada.
        assert!(fsutil::with_verified_dir(&t.0.join(r"link\inner"), |_, _| Ok(())).is_err());
        fs::create_dir_all(t.0.join("FACEIT")).unwrap();
        assert!(fsutil::with_verified_dir(&t.0.join("FACEIT"), |_, _| Ok(())).is_err());
        // Com o handle aberto a pasta ainda pode ser movida (é o que a Lixeira faz).
        let dest = t.0.join("moved");
        fsutil::with_verified_dir(&t.0.join("real"), |p, _| fs::rename(p, &dest)).unwrap();
        assert!(dest.is_dir() && !t.0.join("real").exists());
        assert!(other.0.join("inner").is_dir());
        let _ = fs::remove_dir(t.0.join("link"));
    }

    /// Enquanto a pasta é movida, o handle aberto nela impede renomear qualquer pasta acima (trocar a
    /// pasta do fabricante por uma junção para outro lugar no meio da operação).
    #[test]
    fn verified_dir_pins_parent_folders_during_op() {
        let t = TempDir::new("orphans-pin");
        fs::create_dir_all(t.0.join(r"Vendor\Product\data")).unwrap();
        let dest = t.0.join("moved");
        let r = fsutil::with_verified_dir(&t.0.join(r"Vendor\Product"), |p, _| {
            assert!(
                fs::rename(t.0.join("Vendor"), t.0.join("Vendor2")).is_err(),
                "a pasta de cima não pode ser renomeada"
            );
            fs::rename(p, &dest)
        });
        assert!(r.is_ok(), "{r:?}");
        assert!(dest.join("data").is_dir() && t.0.join("Vendor").is_dir());
    }

    #[test]
    fn recheck_refuses_a_regular_folder_replacement() {
        let t = TempDir::new("orphans-replacement");
        let original = t.0.join("original");
        let moved = t.0.join("moved");
        fs::create_dir(&original).unwrap();
        fsutil::with_verified_dir(&original, |path, guard| {
            fs::rename(path, &moved)?;
            fs::create_dir(path)?;
            assert!(fsutil::verify_dir_handle(path, guard).is_err());
            Ok(())
        })
        .unwrap();
        assert!(original.is_dir() && moved.is_dir());
    }

    /// Veredito de cada pasta (relativa a `f.t.0`) com o índice `idx`.
    fn verdict_of(cfg: &OrphanScan, idx: InstalledIndex, f: &Fixture, rel: &str) -> Result<OrphanFolder, Keep> {
        let idx = idx.finish(&cfg.roots);
        let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
        let ctx = Ctx::new(cfg, &idx, &cancel, &scanned);
        let p = f.t.0.join(rel);
        let (root, level) = ctx.locate(&p).unwrap();
        ctx.verdict(&p, root, level)
    }

    /// Regressão: programa instalado só para o usuário em `Local`/`Roaming`, sem chave Uninstall nem
    /// atalho (Squirrel/Electron: `Local\<App>\Update.exe` + `app-1.2.3\<App>.exe`), não usado há mais de
    /// 30 dias, virava "pasta órfã" (a regra do executável só valia nas pastas de instalação).
    #[test]
    fn per_user_program_in_appdata_is_never_orphan() {
        let f = fixture();
        f.t.file(r"roaming\SquirrelApp\Update.exe", 10);
        f.t.file(r"roaming\SquirrelApp\app-1.2.3\SquirrelApp.exe", 10);
        f.t.file(r"roaming\BareTool\bin\baretool.exe", 10);
        f.t.file(r"roaming\DeepHelper\a\b\helper.exe", 10);
        for d in ["SquirrelApp", "BareTool", "DeepHelper"] {
            age_tree(&f.roaming.join(d), 40);
        }
        let cfg = config(&f, sample_index());
        assert_eq!(
            verdict_of(&cfg, sample_index(), &f, r"roaming\SquirrelApp").unwrap_err(),
            Keep::Programs
        );
        assert_eq!(
            verdict_of(&cfg, sample_index(), &f, r"roaming\BareTool").unwrap_err(),
            Keep::Programs
        );
        // Executável fundo na árvore (ajudante esquecido) não impede: a pasta continua candidata.
        assert!(verdict_of(&cfg, sample_index(), &f, r"roaming\DeepHelper").is_ok());
    }

    /// Regressão: saves de jogos sem "save" no nome (`.sav`, pasta de jogo Unity no LocalLow com
    /// `Player.log`/`output_log.txt`) viravam "pasta órfã".
    #[test]
    fn game_saves_without_save_in_the_name_are_kept() {
        let f = fixture();
        f.t.file(r"roaming\RetroQuest\slot1.sav", 10);
        f.t.file(r"roaming\Team Cherry\Hollow Knight\user1.dat", 10);
        f.t.file(r"roaming\Team Cherry\Hollow Knight\Player.log", 10);
        f.t.file(r"roaming\OldIndieTitle\output_log.txt", 10);
        for d in ["RetroQuest", "Team Cherry", "OldIndieTitle"] {
            age_tree(&f.roaming.join(d), 40);
        }
        let cfg = config(&f, sample_index());
        for rel in [r"roaming\RetroQuest", r"roaming\Team Cherry", r"roaming\OldIndieTitle"] {
            assert_eq!(
                verdict_of(&cfg, sample_index(), &f, rel).unwrap_err(),
                Keep::Saves,
                "{rel}"
            );
        }
    }

    /// Regressão: entre a varredura e a limpeza, um programa com o nome da pasta do fabricante foi
    /// instalado (a pasta virou "em uso"); a subpasta ainda ia para a Lixeira na re-checagem.
    #[test]
    fn vendor_child_is_kept_when_vendor_folder_is_in_use() {
        let f = fixture();
        let cfg = config(&f, sample_index());
        assert!(verdict_of(&cfg, sample_index(), &f, r"roaming\Adobe\Flash Player").is_ok());
        let mut now = sample_index();
        now.add_name("Adobe");
        assert_eq!(
            verdict_of(&cfg, now, &f, r"roaming\Adobe\Flash Player").unwrap_err(),
            Keep::InUse
        );
    }

    /// Regressão: dados que os produtos de um fabricante dividem (dicionário do usuário, licença,
    /// conta, cliente/loja do fabricante) viravam "órfãos" dentro de uma pasta de fabricante.
    #[test]
    fn vendor_shared_data_is_not_orphan() {
        for n in [
            "Linguistics",
            "SLStore",
            "OOBE",
            "AdobeGCClient",
            "Account Data",
            "Sync Settings",
            "UserDictionaries",
            "Presets",
        ] {
            assert!(is_shared_component(n), "deveria ser compartilhado: {n}");
        }
        assert!(!is_shared_component("Flash Player"));
        assert!(!is_shared_component("Photoshop Express"));
    }

    /// Regressão: anti-cheats fora da lista curta (ACE, XIGNCODE, nProtect...), mensageiros (o histórico
    /// local pode ser a única cópia) e motores de jogos com pasta de saves própria passavam pelas exclusões.
    #[test]
    fn anticheats_messengers_and_engines_are_excluded() {
        for n in [
            "AntiCheatExpert",
            "XIGNCODE3",
            "Wellbia.com",
            "nProtect",
            "AhnLab",
            "EQU8",
            "Denuvo Anti-Cheat",
            "EA Javelin",
            "mhyprot",
            "Signal",
            "Telegram Desktop",
            "WhatsApp",
            "ViberPC",
            "Threema",
            "Mailbird",
            "eM Client Mail",
            "Godot",
            "RenPy",
        ] {
            assert!(is_excluded_name(n), "deveria excluir: {n}");
        }
    }

    fn roaming_roots() -> Vec<CandidateRoot> {
        vec![CandidateRoot {
            root: fsutil::RuleRoot::new(Path::new(r"C:\Users\x\AppData\Roaming"), Path::new("")),
            kind: RootKind::Data,
            needs_admin: false,
        }]
    }

    /// Regressão: programa portátil/Scoop/zip sem chave Uninstall que o usuário abre por atalho (menu
    /// Iniciar, Área de Trabalho, barra de tarefas) não entrava no índice: as configurações dele em
    /// `Roaming` viravam "órfãs" depois de 30 dias sem abrir.
    #[test]
    fn shortcuts_count_as_installed() {
        let t = TempDir::new("orphans-lnk");
        t.file(r"menu\Cool Tool.lnk", 1);
        t.file(r"menu\Scoop Apps\Sublime Text.lnk", 1);
        t.file(r"menu\Scoop Apps\Deep\Deeper\Deepest\Way Down.lnk", 1);
        t.file(r"menu\readme.txt", 1);
        let target = |p: &Path| {
            (p.file_name()? == "Cool Tool.lnk").then(|| r"D:\Portable\CoolToolPortable\cooltool.exe".to_string())
        };
        let mut idx = InstalledIndex::default();
        add_shortcuts(&mut idx, &t.0.join("menu"), &target, 3, false);
        let idx = idx.finish(&roaming_roots());
        let m = |n: &str| idx.match_folder(&Path::new(r"C:\Users\x\AppData\Roaming").join(n));
        assert_eq!(m("Cool Tool"), Match::Product, "nome do atalho");
        assert_eq!(m("CoolToolPortable"), Match::Product, "pasta do destino");
        assert_eq!(m("Sublime Text 3"), Match::Product, "atalho numa subpasta do menu");
        assert_eq!(m("Way Down"), Match::None, "fundo demais: não desce além do limite");
        assert_eq!(m("readme"), Match::None, "só atalhos");
        // Área de Trabalho: só o nível de cima (não varre as pastas do usuário).
        let mut top = InstalledIndex::default();
        add_shortcuts(&mut top, &t.0.join("menu"), &target, 0, false);
        let top = top.finish(&roaming_roots());
        let tm = |n: &str| top.match_folder(&Path::new(r"C:\Users\x\AppData\Roaming").join(n));
        assert_eq!(tm("Cool Tool"), Match::Product);
        assert_eq!(tm("Sublime Text 3"), Match::None);
    }

    /// Logo depois de desinstalar, o atalho quebrado do próprio programa não prova que ele está instalado.
    #[test]
    fn live_index_ignores_dead_references() {
        let t = TempDir::new("live-index");
        t.file(r"menu\Gone App\Gone App.lnk", 1);
        t.file(r"menu\Alive App\Alive App.lnk", 1);
        let alive = t.file(r"bin\alive.exe", 1).to_string_lossy().into_owned();
        let gone = t.0.join(r"bin\gone.exe").to_string_lossy().into_owned();
        let target = |p: &Path| {
            let is_gone = p.to_string_lossy().contains("Gone App.lnk");
            Some(if is_gone { gone.clone() } else { alive.clone() })
        };
        let matches = |live_only: bool, name: &str| {
            let mut idx = InstalledIndex::default();
            add_shortcuts(&mut idx, &t.0.join("menu"), &target, 3, live_only);
            idx.finish(&roaming_roots())
                .match_folder(&Path::new(r"C:\Users\x\AppData\Roaming").join(name))
        };
        assert_eq!(matches(true, "Gone App"), Match::None);
        assert_eq!(
            matches(false, "Gone App"),
            Match::Product,
            "o Deep Scan continua conservador"
        );
        assert_eq!(matches(true, "Alive App"), Match::Product);
        assert!(is_dead(true, &gone));
        assert!(!is_dead(true, &alive));
        assert!(
            !is_dead(true, r"\\server\share\x.exe"),
            "na dúvida, conta como instalado"
        );
        assert!(!is_dead(true, ""));
    }

    /// Regressão: regras do Firewall do Windows citam o executável de programas instalados (jogos,
    /// servidores, apps de rede) e não entravam no índice.
    #[test]
    fn firewall_rules_cite_programs() {
        let rule =
            r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App=%ProgramFiles%\NetTool\nettool.exe|Name=Net Tool|";
        let apps = firewall_apps(rule);
        assert_eq!(apps.len(), 1, "{apps:?}");
        assert!(apps[0].to_lowercase().ends_with(r"\nettool\nettool.exe"), "{apps:?}");
        assert!(firewall_apps("v2.33|Action=Allow|App=System|Name=x|").is_empty());
        let mut idx = InstalledIndex::default();
        idx.add_text(r"D:\Servers\GameHost\host.exe");
        for a in firewall_apps(r"v2.10|App=D:\Servers\MyServer\srv.exe|") {
            idx.add_text(&a);
        }
        let idx = idx.finish(&roaming_roots());
        assert_eq!(
            idx.match_folder(Path::new(r"C:\Users\x\AppData\Roaming\MyServer")),
            Match::Product
        );
    }

    /// Regressão: programa portátil escolhido em "Abrir com" (`Classes\Applications\<exe>`) ou com
    /// associação de arquivo do usuário não entrava no índice.
    #[test]
    fn open_with_associations_count_as_installed() {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let base = format!(
            r"Software\FreeBoostTest\orphans-classes-{}-{}",
            std::process::id(),
            fsutil::now_unix()
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (k, _) = hkcu
            .create_subkey(format!(r"{base}\Applications\viewer.exe\shell\open\command"))
            .unwrap();
        k.set_value("", &r#""E:\Apps\PhotoViewerX\viewer.exe" "%1""#).unwrap();
        let (k, _) = hkcu
            .create_subkey(format!(r"{base}\MyEditor.Doc\shell\open\command"))
            .unwrap();
        k.set_value("", &r#""E:\Apps\EditorZ\ed.exe" "%1""#).unwrap();
        let mut idx = InstalledIndex::default();
        if let Ok(classes) = hkcu.open_subkey_with_flags(&base, KEY_READ) {
            add_open_commands(&mut idx, &classes, false);
        }
        let _ = hkcu.delete_subkey_all(&base);
        // Só some se ficou vazia (outros testes podem estar usando a chave ao mesmo tempo).
        let _ = hkcu.delete_subkey(r"Software\FreeBoostTest");
        let idx = idx.finish(&roaming_roots());
        let m = |n: &str| idx.match_folder(&Path::new(r"C:\Users\x\AppData\Roaming").join(n));
        assert_eq!(m("PhotoViewerX"), Match::Product);
        assert_eq!(m("EditorZ"), Match::Product);
        assert_eq!(m("SomethingElse"), Match::None);
    }

    /// Só LISTA as pastas órfãs reais deste PC (nada é apagado), para conferir falsos positivos:
    /// `cargo test --lib real_orphans_list -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_orphans_list() {
        let cfg = OrphanScan::system();
        let started = std::time::Instant::now();
        let idx = cfg.index();
        println!(
            "índice: {} nomes, {} palavras, {} fabricantes, {} caminhos, {} processos ({:?})",
            idx.names.len(),
            idx.tokens.len(),
            idx.publishers.len(),
            idx.paths.len(),
            idx.running.len(),
            started.elapsed()
        );
        for r in &cfg.roots {
            println!("raiz: {} {:?} admin={}", r.root.path.display(), r.kind, r.needs_admin);
        }
        let (cancel, scanned) = (AtomicBool::new(false), AtomicU64::new(0));
        let mut found = scan(&cfg, &cancel, &scanned, &mut |_, _| {});
        found.sort_by_key(|f| std::cmp::Reverse(f.size));
        let now = fsutil::now_unix();
        for f in &found {
            let days = f.modified.map(|m| (now - m) / 86_400);
            println!(
                "{:>12} B  {:>5?} dias  admin={}  {}",
                f.size,
                days,
                f.needs_admin,
                f.path.display()
            );
        }
        println!(
            "{} pastas órfãs, {} entradas lidas, {:?}",
            found.len(),
            scanned.load(Ordering::Relaxed),
            started.elapsed()
        );
    }
}
