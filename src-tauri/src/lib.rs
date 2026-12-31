mod anticheat;
mod apps;
mod backups;
mod cleanup;
pub(crate) mod cs2bench;
mod cs2cfg;
mod deepscan;
mod dualboot;
mod error;
mod games;
mod gpu_settings;
mod hardware;
mod i18n;
mod leftovers;
mod memory;
mod programs;
mod progress;
mod relaunch;
mod repair;
mod restore;
mod safety;
mod system;
mod tweaks;
mod usage;
mod util;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

// Textos do backend em inglês e português: src-tauri/locales/<área>.yml, embutidos no binário.
// `t!("area.chave")` usa o idioma que o frontend definiu via `i18n::set_locale` (ver docs/i18n.md).
rust_i18n::i18n!("locales", fallback = "en");

// FreeBoost é exclusivo para Windows 10/11.
#[cfg(not(windows))]
compile_error!("FreeBoost só compila para Windows.");

const WINDOW_REVEAL_TIMEOUT: Duration = Duration::from_secs(5);

/// Até quando a janela (criada oculta) espera o frontend mostrá-la.
struct StartupWindow {
    deadline: Instant,
    revealed: AtomicBool,
}

impl StartupWindow {
    fn new(now: Instant, resume_benchmark: bool) -> Self {
        // A retomada do benchmark não espera: a janela aparece já na abertura.
        let wait = if resume_benchmark {
            Duration::ZERO
        } else {
            WINDOW_REVEAL_TIMEOUT
        };
        Self {
            deadline: now + wait,
            revealed: AtomicBool::new(false),
        }
    }

    fn pending_deadline(&self) -> Option<Instant> {
        (!self.revealed.load(Ordering::Relaxed)).then_some(self.deadline)
    }

    fn should_focus(&self, now: Instant) -> bool {
        self.pending_deadline().is_none_or(|deadline| now >= deadline)
    }

    fn should_show_fallback(&self, now: Instant) -> bool {
        self.pending_deadline().is_some_and(|deadline| now >= deadline)
    }
}

fn reveal_window(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.show()?;
    if window.label() == "main" {
        window.state::<StartupWindow>().revealed.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
fn sync_window_background(
    window: tauri::WebviewWindow,
    color: tauri::utils::config::Color,
    reveal: bool,
) -> tauri::Result<()> {
    let background = window.set_background_color(Some(color));
    // A janela nasce oculta para o WebView carregar o tema salvo antes de aparecer.
    if reveal {
        reveal_window(&window)?;
    }
    background
}

/// Garante que as tarefas de abertura que gravam (benchmark pendente, recuperação e ETW órfão)
/// rodem uma única vez.
struct StartupWork {
    ran: AtomicBool,
}

impl StartupWork {
    fn new() -> Self {
        Self {
            ran: AtomicBool::new(false),
        }
    }

    fn run_once(&self, work: impl FnOnce()) -> bool {
        if self.ran.swap(true, Ordering::SeqCst) {
            return false;
        }
        work();
        true
    }
}

/// Roda uma única vez as tarefas de abertura que gravam em disco, no Agendador ou em sessões ETW.
pub(crate) fn run_startup_work_once(app: &tauri::AppHandle) {
    app.state::<StartupWork>().run_once(|| {
        // Benchmark do CS2: fps_max pendente e tarefa de retomada (apaga se o app abriu por ela
        // depois de reiniciar, ou se sobrou).
        std::thread::spawn(cs2bench::on_startup);
        let app_handle = app.clone();
        std::thread::spawn(move || cs2bench::full::recover_on_startup(&app_handle));
        // Cleanup only. Starting a diagnostic trace always requires the diagnostic button.
        std::thread::spawn(hardware::diagnostics::cleanup_orphan);
    });
}

/// Comandos permitidos mesmo com FACEIT ou Gamers Club abertos.
/// Qualquer comando fora desta lista (inclusive comandos novos) é recusado enquanto bloqueado.
const ALLOWED_WHILE_BLOCKED: &[&str] = &[
    // Janela, idioma, consulta do próprio bloqueio e elevação.
    "sync_window_background",
    "set_locale",
    "anticheat_gate",
    "relaunch_as_admin",
    // Listas, varreduras somente leitura, status, informações, planos, rótulos, resultados e listas de backups.
    "list_tweaks",
    "list_profiles",
    "cleanup_scan",
    "memory_scan",
    "deepscan_prepare",
    "deepscan_start",
    "system_info",
    "system_usage",
    "is_admin",
    "dualboot_info",
    "anticheat_status",
    "hardware_scan",
    "games_list",
    "read_gpu_settings",
    "gpu_settings_plan",
    "gpu_backups",
    "cs2_autoexec_status",
    "cs2bench_status",
    "cs2bench_full_labels",
    "cs2bench_results",
    "cs2bench_running",
    "cs2bench_restore_point_check",
    "restore_list_points",
    "restore_list_backups",
    "restore_list_game_backups",
    "repair_scan_paths",
    "apps_list",
    "startup_list",
    "programs_list",
    "leftovers_scan",
    // Telas próprias do Windows (Segurança, Restauração, Proteção, Variáveis de ambiente e Explorer).
    "open_core_isolation_settings",
    "restore_open_system_ui",
    "restore_open_backups_folder",
    "restore_open_protection_settings",
    "repair_open_environment_settings",
    // Cancelar, parar, aguardar ou descartar algo já em andamento.
    "deepscan_cancel",
    "hardware_diagnose_cancel",
    "refresh_preview_wait",
    "refresh_preview_decide",
    "cs2bench_cancel",
    "cs2bench_full_cancel",
    "programs_stop_assistant",
    "leftovers_discard",
];

fn command_allowed_while_blocked(command: &str) -> bool {
    ALLOWED_WHILE_BLOCKED.contains(&command)
}

/// Passa os comandos adiante, menos os que mudam o PC com FACEIT ou Gamers Club abertos.
fn refuse_while_blocked(
    handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        if !command_allowed_while_blocked(invoke.message.command()) {
            let gate = anticheat::gate();
            if gate.blocked() {
                let _ = invoke
                    .message
                    .webview()
                    .app_handle()
                    .emit(anticheat::BLOCKED_EVENT, gate);
                invoke.resolver.reject(gate.blocked_error());
                return true;
            }
        }
        handler(invoke)
    }
}

pub fn run() {
    if hardware::refresh::run_worker() {
        return;
    }

    // Cópia elevada do "Reabrir como administrador": espera a anterior sair antes do single-instance.
    relaunch::wait_for_previous_instance();
    let resume_benchmark = std::env::args().any(|arg| arg == safety::RESUME_TASK_ARG);

    tauri::Builder::default()
        .manage(StartupWindow::new(Instant::now(), resume_benchmark))
        .manage(StartupWork::new())
        // Uma instância só (tem que ser o primeiro plugin): a segunda foca a janela aberta e, se veio
        // da tarefa de retomada do benchmark do CS2 (`--resume-benchmark`), repassa o pedido.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if app.state::<StartupWindow>().should_focus(Instant::now())
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.unminimize();
                let _ = reveal_window(&window);
                let _ = window.set_focus();
            }
            cs2bench::on_second_instance(app, &args);
        }))
        .plugin(tauri_plugin_process::init())
        // Só o backend usa (sem permissão para a tela): "Salvar como" da CFG exportada.
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(deepscan::DeepScanState::default())
        .manage(system::SystemState::default())
        .manage(memory::MemoryState::default())
        .manage(leftovers::LeftoverState::default())
        .setup(|app| {
            let startup = app.state::<StartupWindow>();
            if startup.should_show_fallback(Instant::now()) {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = reveal_window(&window);
                }
            } else if let Some(deadline) = startup.pending_deadline() {
                // Reserva: se o frontend não mostrar a janela até o prazo, o backend mostra (uma vez).
                let app = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    // Confere na thread da janela, onde o comando do frontend também a mostra.
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        // O timer já disparou: um despertar adiantado não pode perder a única chance.
                        if handle
                            .state::<StartupWindow>()
                            .should_show_fallback(Instant::now().max(deadline))
                            && let Some(window) = handle.get_webview_window("main")
                        {
                            let _ = reveal_window(&window);
                        }
                    });
                });
            }

            // Aquece o cache de dual boot (PowerShell, ~1 s) fora do caminho de `list_tweaks`.
            std::thread::spawn(|| {
                dualboot::get();
            });
            // Tarefas de abertura que gravam só rodam quando FACEIT e Gamers Club estão fechados
            // (senão ficam para a primeira resposta liberada de `anticheat_gate`).
            if !anticheat::gate().blocked() {
                run_startup_work_once(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                )
            {
                hardware::refresh::close_preview(false);
            }
        })
        .invoke_handler(refuse_while_blocked(tauri::generate_handler![
            sync_window_background,
            // Idioma dos textos do backend (o frontend chama no boot e a cada troca)
            i18n::set_locale,
            // Otimizações
            tweaks::list_tweaks,
            tweaks::set_tweak,
            tweaks::run_action,
            tweaks::revert_all_tweaks,
            tweaks::list_profiles,
            tweaks::apply_tweaks,
            // Limpeza
            cleanup::cleanup_scan,
            cleanup::cleanup_run,
            // Limpeza > Memória RAM (ver safety::ensure_process_close_allowed)
            memory::memory_scan,
            memory::memory_close,
            memory::memory_force_close,
            memory::memory_empty_cache,
            // Deep Scan
            deepscan::deepscan_prepare,
            deepscan::deepscan_start,
            deepscan::deepscan_cancel,
            deepscan::deepscan_clean,
            // Sistema
            system::system_info,
            system::system_usage,
            system::is_admin,
            system::relaunch_as_admin,
            // Dual boot (somente leitura)
            dualboot::dualboot_info,
            // FACEIT AC / Vanguard instalados + Integridade de Memória + bloqueio de processos (somente leitura)
            anticheat::anticheat_status,
            anticheat::anticheat_gate,
            anticheat::open_core_isolation_settings,
            // Hardware & BIOS (somente leitura)
            hardware::hardware_scan,
            hardware::diagnostics::hardware_diagnose,
            hardware::diagnostics::hardware_diagnose_cancel,
            hardware::refresh::session::refresh_preview_start,
            hardware::refresh::session::refresh_preview_decide,
            hardware::refresh::session::refresh_preview_wait,
            // Jogos instalados (detecção somente leitura)
            games::games_list,
            gpu_settings::read_gpu_settings,
            gpu_settings::gpu_settings_plan,
            gpu_settings::apply_gpu_settings,
            gpu_settings::revert_gpu_settings,
            gpu_settings::gpu_backups,
            // Perfis do CS2 com benchmark antes/depois (exceções aprovadas pelo dono: ver safety.rs)
            cs2bench::cs2_launch,
            cs2cfg::cs2_cfg_save,
            cs2bench::autoexec::cs2_autoexec_status,
            cs2bench::autoexec::cs2_autoexec_save,
            cs2bench::autoexec::cs2_autoexec_undo,
            cs2bench::cs2bench_status,
            cs2bench::cs2bench_run,
            cs2bench::full::cs2bench_full_run,
            cs2bench::full::cs2bench_full_cancel,
            cs2bench::full::cs2bench_full_restore,
            cs2bench::full::cs2bench_full_labels,
            cs2bench::cs2bench_resume,
            cs2bench::cs2bench_cancel,
            cs2bench::cs2bench_discard,
            cs2bench::cs2bench_results,
            cs2bench::cs2bench_revert_video,
            cs2bench::cs2bench_apply_video,
            cs2bench::cs2bench_open_map_page,
            cs2bench::cs2bench_restart_now,
            cs2bench::cs2bench_running,
            cs2bench::cs2bench_restore_point_check,
            cs2bench::cs2bench_discard_fps_restore,
            // Restauração
            restore::restore_create_point,
            restore::restore_list_points,
            restore::restore_open_system_ui,
            restore::restore_list_backups,
            restore::restore_import_backup,
            restore::restore_list_game_backups,
            restore::restore_open_backups_folder,
            restore::restore_delete_backups,
            restore::restore_open_protection_settings,
            // Reparos do Windows
            repair::repair_run,
            repair::paths::repair_scan_paths,
            repair::repair_open_environment_settings,
            // Apps
            apps::apps_list,
            apps::apps_remove,
            apps::startup_list,
            apps::startup_set_enabled,
            // Programas instalados (último uso; desinstalar abre o desinstalador do programa)
            programs::programs_list,
            programs::programs_uninstall,
            programs::programs_stop_assistant,
            // Desinstalação completa: restos do programa, só depois da revisão do usuário
            leftovers::leftovers_scan,
            leftovers::leftovers_remove,
            leftovers::leftovers_discard,
        ]))
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit) {
                hardware::diagnostics::cancel_on_exit();
                cs2bench::full::cancel_on_exit();
                app.state::<leftovers::LeftoverState>().cancel_on_exit();
                hardware::refresh::close_preview(true);
            }
        });
}

#[cfg(test)]
mod startup_window_tests {
    use super::*;

    #[test]
    fn hidden_window_waits_for_frontend_until_deadline() {
        let now = Instant::now();
        let startup = StartupWindow::new(now, false);
        let deadline = now + WINDOW_REVEAL_TIMEOUT;
        let before_deadline = deadline - Duration::from_millis(1);

        assert!(!startup.should_focus(before_deadline));
        assert!(!startup.should_show_fallback(before_deadline));
        assert!(startup.should_focus(deadline));
        assert!(startup.should_show_fallback(deadline));
        assert!(startup.should_focus(deadline + Duration::from_secs(1)));
    }

    #[test]
    fn revealed_window_can_be_focused_immediately_and_skips_fallback() {
        let now = Instant::now();
        let startup = StartupWindow::new(now, false);
        startup.revealed.store(true, Ordering::Relaxed);

        assert!(startup.should_focus(now));
        assert!(!startup.should_show_fallback(now + WINDOW_REVEAL_TIMEOUT));
    }

    #[test]
    fn benchmark_resume_launch_shows_the_window_at_once() {
        let now = Instant::now();
        let startup = StartupWindow::new(now, true);

        assert!(startup.should_show_fallback(now));
        assert!(startup.should_focus(now));
    }
}

#[cfg(test)]
mod anticheat_gate_tests {
    use std::collections::BTreeSet;

    use super::*;

    const WRITING_COMMANDS: &[&str] = &[
        "set_tweak",
        "run_action",
        "revert_all_tweaks",
        "apply_tweaks",
        "cleanup_run",
        "memory_close",
        "memory_force_close",
        "memory_empty_cache",
        "deepscan_clean",
        "hardware_diagnose",
        "refresh_preview_start",
        "apply_gpu_settings",
        "revert_gpu_settings",
        "cs2_launch",
        "cs2_cfg_save",
        "cs2_autoexec_save",
        "cs2_autoexec_undo",
        "cs2bench_run",
        "cs2bench_full_run",
        "cs2bench_full_restore",
        "cs2bench_resume",
        "cs2bench_discard",
        "cs2bench_revert_video",
        "cs2bench_apply_video",
        "cs2bench_open_map_page",
        "cs2bench_restart_now",
        "cs2bench_discard_fps_restore",
        "restore_create_point",
        "restore_import_backup",
        "restore_delete_backups",
        "repair_run",
        "apps_remove",
        "startup_set_enabled",
        "programs_uninstall",
        "leftovers_remove",
    ];

    fn handler_commands(source: &str) -> Vec<&str> {
        let marker = concat!("tauri::", "generate_handler![");
        let start = source.find(marker).expect("generate_handler! in lib.rs") + marker.len();
        let body = &source[start..];
        let end = body.find(']').expect("closing ] of generate_handler!");
        body[..end]
            .lines()
            .map(|line| line.split("//").next().unwrap_or("").trim())
            .filter(|line| !line.is_empty())
            .map(|line| line.trim_end_matches(',').trim())
            .map(|path| path.rsplit("::").next().unwrap_or(path))
            .collect()
    }

    #[test]
    fn allow_list_refuses_writing_and_unknown_commands() {
        for cmd in WRITING_COMMANDS {
            assert!(
                !command_allowed_while_blocked(cmd),
                "{cmd} muda o sistema e não pode estar em ALLOWED_WHILE_BLOCKED"
            );
        }
        assert!(!command_allowed_while_blocked("brand_new_command"));
    }

    #[test]
    fn every_allowed_command_exists_in_handler_list() {
        let registered: BTreeSet<&str> = handler_commands(include_str!("lib.rs")).into_iter().collect();
        let allowed: BTreeSet<&str> = ALLOWED_WHILE_BLOCKED.iter().copied().collect();
        assert_eq!(
            allowed.len(),
            ALLOWED_WHILE_BLOCKED.len(),
            "há comando duplicado em ALLOWED_WHILE_BLOCKED"
        );
        for cmd in ALLOWED_WHILE_BLOCKED {
            assert!(
                registered.contains(cmd),
                "{cmd} está em ALLOWED_WHILE_BLOCKED mas não no generate_handler! do lib.rs"
            );
        }
        let writing: BTreeSet<&str> = WRITING_COMMANDS.iter().copied().collect();
        assert_eq!(
            writing.len(),
            WRITING_COMMANDS.len(),
            "há comando duplicado em WRITING_COMMANDS"
        );
        for cmd in WRITING_COMMANDS {
            assert!(
                registered.contains(cmd),
                "{cmd} está em WRITING_COMMANDS mas não no generate_handler! do lib.rs"
            );
        }
        assert_eq!(
            allowed.len() + writing.len(),
            registered.len(),
            "todo comando registrado em lib.rs deve estar classificado"
        );
    }

    #[test]
    fn startup_work_runs_once() {
        let work = StartupWork::new();
        let mut calls = 0;
        assert!(work.run_once(|| calls += 1));
        assert!(!work.run_once(|| calls += 1));
        assert!(!work.run_once(|| calls += 1));
        assert_eq!(calls, 1);
    }
}
