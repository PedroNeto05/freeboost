//! Informações do sistema (painel) e elevação.
//! Contrato público NÃO deve mudar sem atualizar o frontend.

use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;
use sysinfo::{CpuRefreshKind, DiskKind, Disks, Gpus, MemoryRefreshKind, RefreshKind, System};

use rust_i18n::t;

use crate::error::{AppError, AppResult};
use crate::util::registry::{DISPLAY_CLASS, Hive, NT_CURRENT_VERSION, RegData, read_value};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub kind: DiskType,
}

/// Tipo do disco. `Unknown` quando o Windows não informa (RAID, USB, VM...): o painel não chuta "HD".
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DiskType {
    Ssd,
    Hdd,
    Unknown,
}

impl From<DiskKind> for DiskType {
    fn from(kind: DiskKind) -> Self {
        match kind {
            DiskKind::SSD => Self::Ssd,
            DiskKind::HDD => Self::Hdd,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub hostname: String,
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub gpu_names: Vec<String>,
    pub total_memory_bytes: u64,
    pub disks: Vec<DiskInfo>,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SystemUsage {
    /// `None` na primeira amostra (ou cedo demais): sem intervalo suficiente o uso sai 0%/impreciso.
    pub cpu_percent: Option<f32>,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub uptime_secs: u64,
    pub process_count: u32,
}

/// Estado gerenciado: mantém um `sysinfo::System` vivo para calcular uso de CPU por delta.
#[derive(Default)]
pub struct SystemState {
    pub sys: Mutex<Option<sysinfo::System>>,
    /// Momento da última leitura de CPU válida como base do delta.
    pub cpu_sampled_at: Mutex<Option<Instant>>,
}

/// Uso de CPU desde a amostra anterior, ou `None` se ainda não há base ou ela é recente demais
/// (abaixo de `MINIMUM_CPU_UPDATE_INTERVAL` o sysinfo devolve 0%/impreciso). Nesse caso não refaz
/// a leitura, para a próxima chamada ter um intervalo de verdade.
fn sample_cpu(sys: &mut System, sampled_at: &mut Option<Instant>, now: Instant) -> Option<f32> {
    match *sampled_at {
        Some(prev) if now.duration_since(prev) < sysinfo::MINIMUM_CPU_UPDATE_INTERVAL => None,
        prev => {
            sys.refresh_cpu_usage();
            *sampled_at = Some(now);
            prev.map(|_| sys.global_cpu_usage())
        }
    }
}

#[tauri::command]
pub async fn system_info() -> AppResult<SystemInfo> {
    tauri::async_runtime::spawn_blocking(collect_system_info)
        .await
        .map_err(|e| AppError::Msg(t!("system.collectFailed", error = e).into_owned()))?
}

#[tauri::command]
pub async fn system_usage(state: tauri::State<'_, SystemState>) -> AppResult<SystemUsage> {
    // Barato (CPU + RAM + contagem de processos): roda direto, sem spawn_blocking.
    let mut guard = state
        .sys
        .lock()
        .map_err(|_| AppError::Msg(t!("system.stateCorrupted").into_owned()))?;
    if guard.is_none() {
        let sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .map_err(|e| AppError::Msg(t!("system.monitorFailed", error = e : {:?}).into_owned()))?;
        *guard = Some(sys);
    }
    let sys = guard.as_mut().expect("inicializado acima");
    let cpu_percent = {
        let mut sampled_at = state
            .cpu_sampled_at
            .lock()
            .map_err(|_| AppError::Msg(t!("system.stateCorrupted").into_owned()))?;
        sample_cpu(sys, &mut sampled_at, Instant::now())
    };
    sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());

    Ok(SystemUsage {
        cpu_percent,
        memory_used_bytes: sys.used_memory(),
        memory_total_bytes: sys.total_memory(),
        uptime_secs: System::uptime().unwrap_or(0),
        // Snapshot do Toolhelp: não abre handle em processo nenhum (o sysinfo abriria em todos).
        process_count: crate::util::processes::list().len() as u32,
    })
}

#[tauri::command]
pub fn is_admin() -> bool {
    crate::util::is_elevated()
}

/// Reabre o FreeBoost como administrador (UAC) e fecha a instância atual.
#[tauri::command]
pub async fn relaunch_as_admin(app: tauri::AppHandle) -> AppResult<()> {
    let exe = std::env::current_exe()?;
    let argument = crate::relaunch::argument();
    // ShellExecuteW bloqueia até o usuário responder ao UAC.
    tauri::async_runtime::spawn_blocking(move || {
        shell_execute_with_args("runas", &exe.to_string_lossy(), Some(&argument))
    })
    .await
    .map_err(|e| AppError::Msg(t!("system.relaunchFailed", error = e).into_owned()))?
    .map_err(|e| match e {
        ShellExecError::Cancelled => AppError::Msg(t!("system.elevationCancelled").into_owned()),
        ShellExecError::Other(code) => AppError::Msg(t!("system.elevationFailed", code = code).into_owned()),
    })?;
    // Só depois do UAC aceito (recusado, seguimos como instância única): solta a trava já, sem
    // depender de a thread principal estar livre para encerrar.
    tauri_plugin_single_instance::destroy(&app);
    app.exit(0);
    Ok(())
}

// ---------------------------------------------------------------------------
// ShellExecute (compartilhado com restore.rs)
// ---------------------------------------------------------------------------

pub(crate) enum ShellExecError {
    /// Usuário recusou o UAC.
    Cancelled,
    Other(isize),
}

impl ShellExecError {
    /// Recusa no UAC vira `Cancelled`; qualquer outro código, a mensagem montada por `other`.
    pub(crate) fn into_app(self, other: impl FnOnce(isize) -> String) -> AppError {
        match self {
            ShellExecError::Cancelled => AppError::Cancelled,
            ShellExecError::Other(code) => AppError::Msg(other(code)),
        }
    }
}

/// `ShellExecuteW(verb, file)`. Usa o verbo "runas" para pedir elevação via UAC.
pub(crate) fn shell_execute(verb: &str, file: &str) -> Result<(), ShellExecError> {
    shell_execute_with_args(verb, file, None)
}

fn shell_execute_with_args(verb: &str, file: &str, args: Option<&str>) -> Result<(), ShellExecError> {
    use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR};

    let verb = HSTRING::from(verb);
    let file = HSTRING::from(file);
    let cwd = std::env::current_dir().ok().map(|d| HSTRING::from(d.as_os_str()));
    let cwd_ptr = cwd.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null());

    let args = args.map(HSTRING::from);
    let args_ptr = args.as_ref().map(|a| PCWSTR(a.as_ptr())).unwrap_or(PCWSTR::null());

    let code = unsafe {
        let h = ShellExecuteW(None, &verb, &file, args_ptr, cwd_ptr, SW_SHOWNORMAL);
        h.0 as isize
    };
    if code > 32 {
        return Ok(());
    }
    let last = unsafe { GetLastError() };
    // SE_ERR_ACCESSDENIED (5) é o que ShellExecute devolve quando o UAC é recusado.
    if last == ERROR_CANCELLED || code == 5 {
        Err(ShellExecError::Cancelled)
    } else {
        Err(ShellExecError::Other(code))
    }
}

// ---------------------------------------------------------------------------
// Coleta de informações
// ---------------------------------------------------------------------------

fn reg_string(path: &str, name: &str) -> Option<String> {
    match read_value(Hive::Hklm, path, name).ok().flatten()? {
        RegData::Sz(s) | RegData::ExpandSz(s) => Some(s.trim().to_string()),
        RegData::Dword(v) => Some(v.to_string()),
        RegData::Qword(v) => Some(v.to_string()),
    }
}

fn reg_dword(path: &str, name: &str) -> Option<u32> {
    match read_value(Hive::Hklm, path, name).ok().flatten()? {
        RegData::Dword(v) => Some(v),
        _ => None,
    }
}

/// ("Windows 11 Pro", "24H2 (build 26100.4061)")
fn os_name_version() -> (String, String) {
    let product = reg_string(NT_CURRENT_VERSION, "ProductName").unwrap_or_else(|| "Windows".into());
    let build: u32 = reg_string(NT_CURRENT_VERSION, "CurrentBuild")
        .or_else(|| reg_string(NT_CURRENT_VERSION, "CurrentBuildNumber"))
        .and_then(|b| b.parse().ok())
        .unwrap_or(0);
    let display =
        reg_string(NT_CURRENT_VERSION, "DisplayVersion").or_else(|| reg_string(NT_CURRENT_VERSION, "ReleaseId"));
    let ubr = reg_dword(NT_CURRENT_VERSION, "UBR");
    (
        fix_product_name(&product, build),
        format_os_version(display.as_deref(), build, ubr),
    )
}

/// O ProductName continua "Windows 10 ..." no Windows 11; corrige pelo build (>= 22000).
fn fix_product_name(product: &str, build: u32) -> String {
    if build >= 22000 && product.contains("Windows 10") {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product.to_string()
    }
}

fn format_os_version(display: Option<&str>, build: u32, ubr: Option<u32>) -> String {
    let build_s = match ubr {
        Some(u) if build > 0 => format!("{build}.{u}"),
        _ => build.to_string(),
    };
    match display.filter(|d| !d.is_empty()) {
        Some(d) => format!("{d} (build {build_s})"),
        None => format!("build {build_s}"),
    }
}

fn is_virtual_gpu(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.is_empty()
        || n.contains("microsoft basic")
        || n.contains("remote display")
        || n.contains("remote desktop")
        || n.contains("indirect display")
        || n.contains("virtual display")
        || n.contains("hyper-v")
}

/// GPUs presentes via DXGI + SetupAPI (sysinfo, filtra adaptadores fantasmas/virtuais).
/// Fallback: DriverDesc da classe de vídeo no registro.
fn gpu_names() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(gpus) = Gpus::new_with_refreshed_list() {
        for g in gpus.iter() {
            if let Some(m) = g.model() {
                push_gpu(&mut names, m);
            }
        }
    }
    if names.is_empty() {
        names = gpu_names_from_registry();
    }
    names
}

fn push_gpu(names: &mut Vec<String>, name: &str) {
    let name = name.trim();
    if !is_virtual_gpu(name) && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        names.push(name.to_string());
    }
}

fn gpu_names_from_registry() -> Vec<String> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let mut names = Vec::new();
    let Ok(class) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(DISPLAY_CLASS, KEY_READ) else {
        return names;
    };
    for sub in class.enum_keys().flatten() {
        if !sub.chars().all(|c| c.is_ascii_digit()) {
            continue; // "Properties" e afins
        }
        if let Ok(k) = class.open_subkey_with_flags(&sub, KEY_READ)
            && let Ok(desc) = k.get_value::<String, _>("DriverDesc")
        {
            push_gpu(&mut names, &desc);
        }
    }
    names
}

fn collect_system_info() -> AppResult<SystemInfo> {
    let (os_name, os_version) = os_name_version();

    let sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing())
            .with_memory(MemoryRefreshKind::nothing().with_ram()),
    )
    .map_err(|e| AppError::Msg(t!("system.readFailed", error = e : {:?}).into_owned()))?;

    let cpus = sys.cpus();
    let cpu_name = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| t!("system.unknownCpu").into_owned());
    let cpu_threads = cpus.len() as u32;
    let cpu_cores = System::physical_core_count().map(|c| c as u32).unwrap_or(cpu_threads);

    let hostname = System::host_name()
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_default();

    let mut disks: Vec<DiskInfo> = Disks::new_with_refreshed_list()
        .map(|list| {
            list.iter()
                .filter(|d| d.total_space() > 0)
                .map(|d| {
                    let label = d.name().to_string_lossy().trim().to_string();
                    DiskInfo {
                        name: if label.is_empty() {
                            t!("system.localDisk").into_owned()
                        } else {
                            label
                        },
                        mount: d.mount_point().to_string_lossy().to_string(),
                        total_bytes: d.total_space(),
                        available_bytes: d.available_space(),
                        kind: d.kind().into(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    disks.sort_by(|a, b| a.mount.cmp(&b.mount));
    disks.dedup_by(|a, b| a.mount == b.mount);

    Ok(SystemInfo {
        os_name,
        os_version,
        hostname,
        cpu_name,
        cpu_cores,
        cpu_threads,
        gpu_names: gpu_names(),
        total_memory_bytes: sys.total_memory(),
        disks,
        is_admin: crate::util::is_elevated(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_name_fix() {
        assert_eq!(fix_product_name("Windows 10 Pro", 26100), "Windows 11 Pro");
        assert_eq!(fix_product_name("Windows 10 Home", 19045), "Windows 10 Home");
        assert_eq!(fix_product_name("Windows 11 Pro", 26100), "Windows 11 Pro");
    }

    #[test]
    fn os_version_format() {
        assert_eq!(
            format_os_version(Some("24H2"), 26100, Some(4061)),
            "24H2 (build 26100.4061)"
        );
        assert_eq!(format_os_version(None, 19045, None), "build 19045");
        assert_eq!(format_os_version(Some(""), 19045, Some(1)), "build 19045.1");
    }

    #[test]
    fn first_cpu_sample_is_discarded() {
        let mut sys =
            System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing().with_usage()))
                .unwrap();
        let mut sampled_at = None;
        let t0 = Instant::now();
        assert_eq!(sample_cpu(&mut sys, &mut sampled_at, t0), None, "sem base");
        assert_eq!(sampled_at, Some(t0));
        assert_eq!(
            sample_cpu(&mut sys, &mut sampled_at, Instant::now()),
            None,
            "cedo demais"
        );
        assert_eq!(sampled_at, Some(t0), "cedo demais não troca a base");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let cpu = sample_cpu(&mut sys, &mut sampled_at, Instant::now()).expect("intervalo suficiente");
        assert!((0.0..=100.0).contains(&cpu));
    }

    #[test]
    fn disk_kind_unknown_is_not_hdd() {
        assert_eq!(DiskType::from(DiskKind::SSD), DiskType::Ssd);
        assert_eq!(DiskType::from(DiskKind::HDD), DiskType::Hdd);
        assert_eq!(DiskType::from(DiskKind::Unknown(-1)), DiskType::Unknown);
    }

    #[test]
    fn virtual_gpus_filtered() {
        assert!(is_virtual_gpu("Microsoft Basic Display Adapter"));
        assert!(is_virtual_gpu("Microsoft Basic Render Driver"));
        assert!(is_virtual_gpu("Microsoft Remote Display Adapter"));
        assert!(!is_virtual_gpu("NVIDIA GeForce RTX 4070"));
        assert!(!is_virtual_gpu("AMD Radeon RX 7800 XT"));
    }

    /// Roda as leituras reais nesta máquina (somente leitura). `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_system_info() {
        let t = std::time::Instant::now();
        let info = collect_system_info().unwrap();
        println!("{info:#?}\ncoletado em {:?}", t.elapsed());
        let t = std::time::Instant::now();
        println!("registro GPUs: {:?} ({:?})", gpu_names_from_registry(), t.elapsed());
        let t = std::time::Instant::now();
        let g = Gpus::new_with_refreshed_list()
            .map(|g| g.iter().filter_map(|x| x.model().map(String::from)).collect::<Vec<_>>());
        println!("sysinfo GPUs: {:?} ({:?})", g.ok(), t.elapsed());
        let t = std::time::Instant::now();
        let _ = Disks::new_with_refreshed_list();
        println!("discos: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let _ = System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()));
        println!("cpu: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let _ = os_name_version();
        println!("os: {:?}", t.elapsed());
        assert!(!info.cpu_name.is_empty());
        assert!(info.total_memory_bytes > 0);
    }

    #[test]
    #[ignore]
    fn live_usage_cost() {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .unwrap();
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let t = std::time::Instant::now();
            sys.refresh_cpu_usage();
            sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
            println!(
                "cpu {:.1}% mem {} procs {} uptime {} em {:?}",
                sys.global_cpu_usage(),
                sys.used_memory(),
                crate::util::processes::list().len(),
                System::uptime().unwrap_or(0),
                t.elapsed()
            );
        }
    }
}
