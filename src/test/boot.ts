// Answers of every command the whole app calls on boot: tests that render <App /> start from here.
import {
  antiCheatGate,
  antiCheatStatus,
  cs2benchStatus,
  dualBootInfo,
  hardwareReport,
  installedGame,
  programsReport,
  systemInfo,
  systemUsage,
  tweak,
} from "./fixtures";

export function bootMocks() {
  return {
    is_admin: true,
    system_info: systemInfo(),
    system_usage: systemUsage(),
    list_tweaks: [tweak()],
    list_profiles: [],
    cleanup_scan: [],
    restore_list_points: [],
    restore_list_backups: [],
    restore_list_game_backups: [],
    startup_list: [],
    apps_list: [],
    programs_list: programsReport(),
    hardware_scan: hardwareReport(),
    dualboot_info: dualBootInfo(),
    anticheat_status: antiCheatStatus(),
    anticheat_gate: antiCheatGate(),
    games_list: [installedGame()],
    cs2bench_status: cs2benchStatus(),
    cs2bench_results: [],
    "plugin:window|is_maximized": false,
  };
}
