//! Detecção de dual boot (somente leitura).
//!
//! Fontes, da mais barata à mais completa:
//! - tipos de partição (GPT/MBR) via `Get-Partition` — funciona sem admin;
//! - volumes com letra que contêm outro Windows;
//! - nomes das distros nas entradas de boot do firmware (`bcdedit /enum firmware`, só leitura, exige admin).
//!
//! A leitura crua (só quando a varredura funciona) fica em cache — as partições não mudam durante a
//! sessão; os textos são montados a cada consulta, no idioma do momento — e é aquecida no boot do app,
//! para que `list_tweaks` possa consultá-lo sem rodar PowerShell. Só o "Reanalisar" da tela Hardware
//! (ação do usuário) refaz a varredura, via `dualboot_info(refresh: true)`.

use std::path::Path;
use std::sync::Mutex;

use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::error::AppResult;
use crate::util::{is_elevated, run_cmd, run_powershell_json};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OsKind {
    Linux,
    Macos,
    Windows,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OtherSystem {
    pub kind: OsKind,
    /// Nome para exibir: "Linux", "Ubuntu", "macOS", "Windows (D:)".
    pub name: String,
    /// Onde foi encontrado: "Disco 0 (P3-256)".
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DualBootInfo {
    /// A varredura rodou. `false` = não deu para ler as partições (nada é afirmado).
    pub scanned: bool,
    /// Há pelo menos outro sistema neste PC.
    pub detected: bool,
    pub systems: Vec<OtherSystem>,
    /// Algum outro sistema guarda o relógio da placa-mãe em UTC (Linux/macOS).
    pub utc_clock: bool,
    /// Os nomes das distros vieram das entradas de boot do firmware (só com admin).
    pub firmware_read: bool,
}

impl DualBootInfo {
    /// "Ubuntu e Windows (D:)" — rótulo curto para avisos.
    pub fn label(&self) -> Option<String> {
        self.detected
            .then(|| join_names(self.systems.iter().map(|s| s.name.as_str())))
    }

    /// Só os sistemas que usam relógio em UTC (Linux/macOS).
    pub fn utc_label(&self) -> Option<String> {
        self.utc_clock.then(|| {
            join_names(
                self.systems
                    .iter()
                    .filter(|s| s.kind != OsKind::Windows)
                    .map(|s| s.name.as_str()),
            )
        })
    }
}

/// "A", "A e B", "A, B e C" (no idioma do momento).
fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let v: Vec<&str> = names.collect();
    match v.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => t!("system.dualboot.listJoin", rest = rest.join(", "), last = last).into_owned(),
    }
}

// ---------------------------------------------------------------------------
// Comando + cache
// ---------------------------------------------------------------------------

/// O que a varredura leu, sem nenhum texto traduzido: é isto que fica em cache, e `classify` monta a
/// resposta (nomes de discos, listas) no idioma do momento a cada consulta (é puro e barato).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Scan {
    rows: Vec<Row>,
    system_drive: char,
    /// Letras (fora a do sistema) de volumes com outro Windows instalado.
    windows_letters: Vec<char>,
    /// Saída do `bcdedit /enum firmware` (só com admin).
    firmware: Option<String>,
}

impl Scan {
    fn info(&self) -> DualBootInfo {
        classify(
            &self.rows,
            self.system_drive,
            |l| self.windows_letters.contains(&l),
            self.firmware.as_deref(),
        )
    }
}

fn info_of(scan: Option<&Scan>) -> DualBootInfo {
    scan.map_or_else(DualBootInfo::default, Scan::info)
}

static CACHE: Mutex<Option<Scan>> = Mutex::new(None);

/// Resultado em cache; detecta na primeira chamada (as demais esperam a mesma varredura).
pub fn get() -> DualBootInfo {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(scan) = cache.as_ref() {
        return scan.info();
    }
    let scan = detect();
    remember(&mut cache, scan.as_ref());
    info_of(scan.as_ref())
}

fn refresh() -> DualBootInfo {
    let scan = detect();
    remember(&mut CACHE.lock().unwrap_or_else(|e| e.into_inner()), scan.as_ref());
    info_of(scan.as_ref())
}

/// Só guarda varreduras que funcionaram: uma falha (PowerShell indisponível no boot, por exemplo)
/// não pode ficar valendo a sessão toda; a próxima consulta tenta de novo.
fn remember(cache: &mut Option<Scan>, scan: Option<&Scan>) {
    if let Some(scan) = scan {
        *cache = Some(scan.clone());
    }
}

/// Outros sistemas instalados neste PC. `refresh = true` ignora o cache.
#[tauri::command]
pub async fn dualboot_info(refresh: Option<bool>) -> AppResult<DualBootInfo> {
    let fresh = refresh.unwrap_or(false);
    crate::util::blocking(move || Ok(if fresh { self::refresh() } else { get() })).await
}

// ---------------------------------------------------------------------------
// Coleta
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
struct Row {
    /// "disk" ou "part".
    kind: String,
    disk: i64,
    /// Nome do disco (só em "disk").
    name: String,
    /// Disco removível (BusType USB, SD ou MMC; só em "disk"): pendrive/HD externo com Linux não é dual boot.
    removable: bool,
    /// GptType de "part" ("{0fc63daf-...}") ou vazio.
    gpt: String,
    /// MbrType de "part" ou 0.
    mbr: i64,
    /// Letra da unidade de "part" ou vazio.
    letter: String,
}

const SCRIPT: &str = r#"
$rows = @()
$rows += @(Get-Disk | ForEach-Object {
  # BusType vem como nome ou número do MSFT_Disk: USB = 7, SD = 12, MMC = 13.
  $bus = [string]$_.BusType
  [pscustomobject]@{ kind='disk'; disk=[int]$_.Number; name=[string]$_.FriendlyName; removable=($bus -in 'USB','SD','MMC','7','12','13'); gpt=''; mbr=0; letter='' }
})
$rows += @(Get-Partition | ForEach-Object {
  $l = ''; if ($_.DriveLetter -and [int][char]$_.DriveLetter -ne 0) { $l = [string]$_.DriveLetter }
  [pscustomobject]@{ kind='part'; disk=[int]$_.DiskNumber; name=''; gpt=[string]$_.GptType; mbr=[int]$_.MbrType; letter=$l }
})
ConvertTo-Json -InputObject $rows -Compress
"#;

/// `None` = não deu para ler as partições.
fn detect() -> Option<Scan> {
    let rows = run_powershell_json::<Row>(SCRIPT).ok()?;
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .unwrap_or('C')
        .to_ascii_uppercase();
    // Só leitura: `/enum` lista as entradas; nada no armazenamento de boot é alterado.
    let firmware = is_elevated()
        .then(|| run_cmd("bcdedit.exe", &["/enum", "firmware"]).ok())
        .flatten();
    let mut windows_letters: Vec<char> = Vec::new();
    for p in rows.iter().filter(|r| r.kind == "part") {
        if let Some(letter) = p.letter.chars().next().map(|c| c.to_ascii_uppercase())
            && letter != system_drive
            && !windows_letters.contains(&letter)
            && other_windows_at(letter)
        {
            windows_letters.push(letter);
        }
    }
    Some(Scan {
        rows,
        system_drive,
        windows_letters,
        firmware,
    })
}

/// Volume com letra (que não é o do sistema) contendo um Windows instalado.
fn other_windows_at(letter: char) -> bool {
    Path::new(&format!(r"{letter}:\Windows\System32\ntoskrnl.exe")).is_file()
}

// ---------------------------------------------------------------------------
// Classificação (pura, testável)
// ---------------------------------------------------------------------------

/// Tipos GPT de partições Linux: dados, swap, LVM, RAID, /home, /boot (XBOOTLDR), raiz x86/x64/ARM64.
const LINUX_GPT: &[&str] = &[
    "0fc63daf-8483-4772-8e79-3d69d8477de4",
    "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f",
    "e6d6d379-f507-44c2-a23c-238f2a3df928",
    "a19d880f-05fc-4d3b-a006-743f0f84911e",
    "933ac7e1-2eb4-4f13-b844-0e14e2aef915",
    "bc13c2ff-59e6-4262-a352-b275fd6f7172",
    "44479540-f297-41b2-9af7-d131d5f0458a",
    "4f68bce3-e8cd-4db1-96e7-fbcaf984b709",
    "b921b045-1df0-41c3-af44-4c6f280d3fae",
];

/// Tipos GPT da Apple: APFS, HFS+, Apple Boot (recovery).
const MACOS_GPT: &[&str] = &[
    "7c3457ef-0000-11aa-aa11-00306543ecac",
    "48465300-0000-11aa-aa11-00306543ecac",
    "426f6f74-0000-11aa-aa11-00306543ecac",
];

/// Tipos MBR: Linux (0x83), swap (0x82), LVM (0x8E), RAID (0xFD); HFS+ (0xAF).
const LINUX_MBR: &[i64] = &[0x83, 0x82, 0x8E, 0xFD];
const MACOS_MBR: &[i64] = &[0xAF];

/// Distros reconhecidas nas entradas de boot do firmware: (palavra, nome para exibir).
const DISTROS: &[(&str, &str)] = &[
    ("ubuntu", "Ubuntu"),
    ("kubuntu", "Kubuntu"),
    ("fedora", "Fedora"),
    ("debian", "Debian"),
    ("mint", "Linux Mint"),
    ("linuxmint", "Linux Mint"),
    ("pop", "Pop!_OS"),
    ("manjaro", "Manjaro"),
    ("arch", "Arch Linux"),
    ("endeavouros", "EndeavourOS"),
    ("cachyos", "CachyOS"),
    ("garuda", "Garuda Linux"),
    ("bazzite", "Bazzite"),
    ("nobara", "Nobara"),
    ("opensuse", "openSUSE"),
    ("kali", "Kali Linux"),
    ("zorin", "Zorin OS"),
    ("elementary", "elementary OS"),
    ("nixos", "NixOS"),
    ("gentoo", "Gentoo"),
];

fn firmware_distros(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut names: Vec<&'static str> = Vec::new();
    for (word, name) in DISTROS {
        if words.contains(word) && !names.contains(name) {
            names.push(name);
        }
    }
    names
}

fn normalize_guid(g: &str) -> String {
    g.trim().trim_matches(['{', '}']).to_ascii_lowercase()
}

fn classify(
    rows: &[Row],
    system_drive: char,
    has_windows: impl Fn(char) -> bool,
    firmware: Option<&str>,
) -> DualBootInfo {
    let disk_label = |n: i64| {
        rows.iter()
            .find(|r| r.kind == "disk" && r.disk == n && !r.name.trim().is_empty())
            .map_or_else(
                || t!("system.dualboot.disk", number = n).into_owned(),
                |r| t!("system.dualboot.diskNamed", number = n, name = r.name.trim()).into_owned(),
            )
    };

    let mut linux_disks: Vec<i64> = Vec::new();
    let mut mac_disks: Vec<i64> = Vec::new();
    let mut windows: Vec<OtherSystem> = Vec::new();
    let removable = |n: i64| rows.iter().any(|r| r.kind == "disk" && r.disk == n && r.removable);

    for p in rows.iter().filter(|r| r.kind == "part" && !removable(r.disk)) {
        let gpt = normalize_guid(&p.gpt);
        let is_linux = LINUX_GPT.contains(&gpt.as_str()) || (gpt.is_empty() && LINUX_MBR.contains(&p.mbr));
        let is_mac = MACOS_GPT.contains(&gpt.as_str()) || (gpt.is_empty() && MACOS_MBR.contains(&p.mbr));
        if is_linux && !linux_disks.contains(&p.disk) {
            linux_disks.push(p.disk);
        }
        if is_mac && !mac_disks.contains(&p.disk) {
            mac_disks.push(p.disk);
        }
        if let Some(letter) = p.letter.chars().next().map(|c| c.to_ascii_uppercase())
            && letter != system_drive
            && has_windows(letter)
        {
            windows.push(OtherSystem {
                kind: OsKind::Windows,
                name: format!("Windows ({letter}:)"),
                locations: vec![disk_label(p.disk)],
            });
        }
    }

    // As entradas do firmware só dão nome: uma entrada "ubuntu" órfã na NVRAM (distro já apagada) é comum
    // e, sem partição Linux, não é dual boot.
    let distros = firmware.map(firmware_distros).unwrap_or_default();
    let mut systems = Vec::new();
    if !linux_disks.is_empty() {
        linux_disks.sort_unstable();
        systems.push(OtherSystem {
            kind: OsKind::Linux,
            name: if distros.is_empty() {
                "Linux".into()
            } else {
                join_names(distros.iter().copied())
            },
            locations: linux_disks.iter().map(|&d| disk_label(d)).collect(),
        });
    }
    if !mac_disks.is_empty() {
        mac_disks.sort_unstable();
        systems.push(OtherSystem {
            kind: OsKind::Macos,
            name: "macOS".into(),
            locations: mac_disks.iter().map(|&d| disk_label(d)).collect(),
        });
    }
    systems.extend(windows);

    DualBootInfo {
        scanned: true,
        detected: !systems.is_empty(),
        utc_clock: systems.iter().any(|s| s.kind != OsKind::Windows),
        firmware_read: firmware.is_some(),
        systems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(n: i64, name: &str) -> Row {
        Row {
            kind: "disk".into(),
            disk: n,
            name: name.into(),
            ..Default::default()
        }
    }
    fn part(n: i64, gpt: &str, letter: &str) -> Row {
        Row {
            kind: "part".into(),
            disk: n,
            gpt: gpt.into(),
            letter: letter.into(),
            ..Default::default()
        }
    }
    fn mbr(n: i64, t: i64) -> Row {
        Row {
            kind: "part".into(),
            disk: n,
            mbr: t,
            ..Default::default()
        }
    }

    const WIN_DATA: &str = "{ebd0a0a2-b9e5-4433-87c0-68b6b72699c7}";
    const ESP: &str = "{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}";

    #[test]
    fn windows_only_is_not_dual_boot() {
        let rows = [disk(0, "SSD"), part(0, ESP, ""), part(0, WIN_DATA, "C")];
        let info = classify(&rows, 'C', |_| true, None);
        assert!(info.scanned && !info.detected && !info.utc_clock);
        assert_eq!(info.label(), None);
    }

    #[test]
    fn linux_partitions_on_two_disks() {
        // Igual ao PC de testes: dados Linux no disco 0, ESP + raiz x64 no disco 1.
        let rows = [
            disk(0, "P3-256"),
            disk(1, "SATA3 240GB SSD"),
            part(0, "{0FC63DAF-8483-4772-8E79-3D69D8477DE4}", ""),
            part(1, ESP, ""),
            part(1, "{4f68bce3-e8cd-4db1-96e7-fbcaf984b709}", ""),
            part(2, WIN_DATA, "C"),
        ];
        let info = classify(&rows, 'C', |_| false, None);
        assert!(info.detected && info.utc_clock && !info.firmware_read);
        assert_eq!(info.systems.len(), 1);
        assert_eq!(info.systems[0].name, "Linux");
        assert_eq!(
            info.systems[0].locations,
            ["Disk 0 (P3-256)", "Disk 1 (SATA3 240GB SSD)"]
        );
        assert_eq!(info.utc_label().as_deref(), Some("Linux"));
    }

    #[test]
    fn firmware_names_the_distro() {
        let rows = [disk(1, "SSD"), part(1, "{4f68bce3-e8cd-4db1-96e7-fbcaf984b709}", "")];
        let bcd = "Gerenciador de Inicialização do Firmware\n--------\nidentificador {fwbootmgr}\n\nAplicativo de firmware (101fffff)\n--------\nidentificador {abc}\ndescription ubuntu\n\nAplicativo de firmware\ndescrição Windows Boot Manager";
        let info = classify(&rows, 'C', |_| false, Some(bcd));
        assert_eq!(info.systems[0].name, "Ubuntu");
        assert!(info.firmware_read);
        // "search"/"monarch" não viram "Arch Linux": só palavras inteiras contam.
        assert!(firmware_distros("research monarch").is_empty());
    }

    #[test]
    fn orphan_firmware_entry_without_linux_partition_is_not_dual_boot() {
        // Entrada "ubuntu" que sobrou na NVRAM depois de apagar a distro: só Windows nos discos.
        let rows = [disk(0, "SSD"), part(0, ESP, ""), part(0, WIN_DATA, "C")];
        let bcd = "Aplicativo de firmware (101fffff)\n--------\nidentificador {abc}\ndescription ubuntu";
        let info = classify(&rows, 'C', |_| false, Some(bcd));
        assert!(info.scanned && !info.detected && !info.utc_clock, "{info:?}");
        assert!(info.systems.is_empty());

        // Com a partição Linux, a mesma entrada dá o nome da distro.
        let rows = [
            disk(0, "SSD"),
            part(0, WIN_DATA, "C"),
            part(0, "{0fc63daf-8483-4772-8e79-3d69d8477de4}", ""),
        ];
        let info = classify(&rows, 'C', |_| false, Some(bcd));
        assert!(info.detected && info.utc_clock);
        assert_eq!(info.systems[0].name, "Ubuntu");
        assert_eq!(info.systems[0].locations, ["Disk 0 (SSD)"]);
    }

    #[test]
    fn mbr_mac_and_second_windows() {
        let rows = [
            disk(0, "HD"),
            mbr(0, 0x83),
            part(1, "{7c3457ef-0000-11aa-aa11-00306543ecac}", ""),
            part(2, WIN_DATA, "D"),
        ];
        let info = classify(&rows, 'C', |l| l == 'D', None);
        let names: Vec<_> = info.systems.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Linux", "macOS", "Windows (D:)"]);
        assert_eq!(info.label().as_deref(), Some("Linux, macOS and Windows (D:)"));
        assert_eq!(info.utc_label().as_deref(), Some("Linux and macOS"));
    }

    #[test]
    fn portuguese_texts() {
        // Sem `set_locale` (global): confere os textos em pt-BR direto pela chave.
        assert_eq!(
            t!(
                "system.dualboot.listJoin",
                locale = "pt-BR",
                rest = "Linux, macOS",
                last = "Windows (D:)"
            ),
            "Linux, macOS e Windows (D:)"
        );
        assert_eq!(
            t!("system.dualboot.diskNamed", locale = "pt-BR", number = 0, name = "SSD"),
            "Disco 0 (SSD)"
        );
        assert_eq!(t!("system.dualboot.disk", locale = "pt-BR", number = 2), "Disco 2");
    }

    #[test]
    fn disk_without_name() {
        let rows = [part(3, "{0fc63daf-8483-4772-8e79-3d69d8477de4}", "")];
        let info = classify(&rows, 'C', |_| false, None);
        assert_eq!(info.systems[0].locations, ["Disk 3"]);
    }

    #[test]
    fn usb_linux_is_not_dual_boot() {
        // Pendrive com Ubuntu (live/instalador) e HD externo com Windows: nada disso é dual boot.
        let rows = [
            disk(0, "NVMe"),
            Row {
                removable: true,
                ..disk(1, "SanDisk Ultra")
            },
            Row {
                removable: true,
                ..disk(2, "WD Elements")
            },
            part(0, WIN_DATA, "C"),
            part(1, "{0fc63daf-8483-4772-8e79-3d69d8477de4}", ""),
            mbr(1, 0x83),
            part(2, WIN_DATA, "E"),
        ];
        let info = classify(&rows, 'C', |l| l == 'E', None);
        assert!(info.scanned && !info.detected && !info.utc_clock, "{info:?}");
    }

    #[test]
    fn only_another_windows_keeps_local_clock() {
        let rows = [part(0, WIN_DATA, "C"), part(1, WIN_DATA, "E")];
        let info = classify(&rows, 'C', |l| l == 'E', None);
        assert!(info.detected && !info.utc_clock);
        assert_eq!(info.utc_label(), None);
    }

    /// Somente leitura, no PC real: `cargo test --lib dualboot::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        let info = info_of(detect().as_ref());
        println!("{info:#?}");
        assert!(info.scanned);
    }

    #[test]
    fn failed_scan_is_not_cached() {
        let mut cache = None;
        remember(&mut cache, None);
        assert_eq!(cache, None);
        assert_eq!(info_of(None), DualBootInfo::default());
        let ok = Scan {
            rows: vec![part(0, WIN_DATA, "C"), part(1, WIN_DATA, "E")],
            system_drive: 'C',
            windows_letters: vec!['E'],
            firmware: None,
        };
        remember(&mut cache, Some(&ok));
        assert_eq!(cache.as_ref(), Some(&ok));
        // Uma falha depois não apaga o último resultado bom.
        remember(&mut cache, None);
        assert_eq!(cache.as_ref(), Some(&ok));
        // O cache guarda a leitura crua; a resposta é montada a cada consulta.
        let info = info_of(cache.as_ref());
        assert!(info.scanned && info.detected && !info.utc_clock);
        assert_eq!(info.systems[0].name, "Windows (E:)");
    }

    #[test]
    fn serializes_camel_case() {
        let j = serde_json::to_string(&DualBootInfo {
            scanned: true,
            firmware_read: true,
            ..Default::default()
        })
        .unwrap();
        assert!(j.contains("\"firmwareRead\":true") && j.contains("\"utcClock\":false"));
    }
}
