> [!CAUTION]
> **⚠️ IMPORTANT: download FreeBoost only from this repository.**
>
> The only official FreeBoost, and the only one I take responsibility for, is the one published at [github.com/PedroNeto05/freeboost](https://github.com/PedroNeto05/freeboost). Get the installer only from this repository's [Releases page](https://github.com/PedroNeto05/freeboost/releases). Copies from any other site, repository, video link or message are not official and may contain malware.

# FreeBoost

**English** | [Português (Brasil)](README.pt-BR.md)

PC optimizer for Windows 10/11 focused on CS2, FACEIT and Gamers Club players, built not to interfere with anti-cheat. Available in English and Brazilian Portuguese.

Windows only (no macOS, Linux or mobile support). Built with Tauri 2 (Rust), React 19 and TypeScript.

## Features

- **Dashboard**: PC overview (processor, memory, graphics card and drives), live CPU/RAM usage and a quick optimization with the recommended tweaks.
- **Profiles**: ready-made sets of tweaks, such as CS2 Competitive and Maximum Performance, with a preview of what will change and what is already done.
- **Optimizations**: dozens of Windows tweaks (performance, gaming, network, privacy, appearance and graphics card), each with an explanation, a risk level, an anti-cheat warning when relevant and detection of its real state.
- **Games**: recommended profiles and in-game tips for installed games.
- **Counter-Strike 2**:
  - Editable Balanced, Performance, Competitive and Skins video profiles, an optional FPS benchmark and Windows optimizations.
  - Latency guidance for in-game Reflex or Anti-Lag 2, based on your graphics card. Compare AMD and NVIDIA driver settings with recommendations. Apply and revert AMD settings with a single recommendation. NVIDIA is read only, and its Control Panel options have not been tested on real hardware. A CS2 profile in Adrenalin can override global values.
  - Copy individual launch options or the complete line into Steam and find in-game tips. Optionally set up autoexec.cfg to run your own CFG, with backup and undo.
  - **Crosshair & HUD**: adjust the crosshair, viewmodel, radar and HUD with an approximate preview. Optionally import a CFG, including by dragging it onto the screen, and export a new one with only your changes while keeping the rest. Nothing is written to the game. Export refuses Steam and CS2 folders.
  - A floating button opens CS2 through Steam. Steam must be open.
- **Input latency**: the Games page surfaces monitor refresh-rate findings, eligible Windows gaming settings, and in-game low-latency options.
- **Cleanup**: temporary files and caches. Cleanup and Deep Scan can clear DirectX, NVIDIA, AMD and Intel shader caches to fix problems or free space, not to increase FPS. These caches are unchecked by default and are not deleted while a known game is open or the game status is unknown. The RAM tab lists open apps from the largest memory use to the smallest and closes the ones you choose (normal close first for apps with a window; apps without one can only be forced, after confirmation). Windows processes, games, launchers, anti-cheats, antivirus and hardware software are never listed or closed.
- **Deep Scan**: finds leftover files, registry entries and orphaned program folders. It rechecks selected folders before moving them to the Recycle Bin.
- **Hardware & BIOS**: checks for XMP/EXPO, dual channel, Resizable BAR, monitor refresh rate, Secure Boot, TPM, Core Isolation and more, with step-by-step instructions for each one. Try the highest refresh rate at your current resolution here or in the CS2 Latency tab, with automatic undo and a backup.
- **More BIOS readings**: CPU cores and threads, memory modules and voltage, and the graphics card's PCIe link, plus guides for options Windows can't read. Read only.
- **Windows repairs**: verify and repair system files with SFC and DISM, run an online disk check on the Windows volume, and find broken local Windows PATH entries with guidance for correcting them.
- **Tool progress**: longer operations show elapsed time, with a percentage or item count when available. The combined system file repair shows DISM and SFC as separate stages.
- **Apps**: installed programs with their last use, removable Microsoft Store apps and programs that start with Windows. Complete uninstall lets you review what the uninstaller left behind. Automatic uninstall uses supported silent commands or tries to advance the uninstaller window. The batch bar tells you when to take over. Both modes use the Recycle Bin and registry backups. You can select several programs and uninstall them one at a time.
- **Restore**: Windows restore points, backups of Windows tweaks and CS2 settings, the registry copies made by Deep Scan and uninstall cleanup, and **Revert all** for Windows tweaks and AMD driver settings. You can delete unused FreeBoost backups here or in Cleanup.
- **Themes**: In **Settings > General**, choose **System**, **Light**, **Dark** (default), or **Dark green**. System follows the Windows app appearance, including changes while FreeBoost is open.
- **Automatic updates**: the app checks for a new version when it opens and asks whether you want to update.

## CS2 video profiles

1. Go to **Counter-Strike 2** and choose **Balanced**, **Performance**, **Competitive** or **Skins**. Each card describes what it prioritizes.
2. Expand **Settings** below the cards to see what will be applied. Change individual options or choose **Keep current** to leave a setting at its current value. Performance uses 1024×768 and Competitive uses 1280×960, both in 4:3 fullscreen. Balanced uses fullscreen windowed at 1920×1080 (16:9). Skins uses the Very High graphics preset and fullscreen windowed at the highest available resolution, favoring the monitor’s native aspect ratio. Expect lower FPS. Apply keeps your current resolution when the preset resolution is unavailable. All profiles set the in-game FPS limit (fps_max) to 999. You can choose another value or keep the current one. The menu FPS limit changes only if you edit it. All profiles turn on Boost Player Contrast, which you can turn off there.
3. Close CS2, FACEIT and Gamers Club and keep Steam open and signed in. Check the number of settings that will change, then select **Apply**. This writes the selected video settings and keeps a backup. Use **Revert CS2 video** to restore the original settings.

Choose **Test and apply** to use those same video settings with the profile's Windows optimizations and compare average FPS and 1% low before and after. The test uses the current screen for both measurements. Both measurements run without an FPS limit and the profile's in-game limit is left in place afterwards. Apply any menu FPS limit change before testing. The test requires the CS2 FPS BENCHMARK DUST2 Workshop map and may need a restart to finish applying the Windows optimizations.

**Full benchmark** shows what limits your FPS in CS2: graphics card, processor, memory or an FPS limit. It takes about 18 minutes, opens CS2 six times and changes the resolution and graphics during the test. Your settings are backed up first and restored afterwards. Close FACEIT, Gamers Club and other anti-cheat programs before starting.

Competitive targets a clean image and high FPS with anti-aliasing off and all dynamic shadows enabled. Performance puts FPS above everything with a lower 1024×768 resolution and dynamic shadows from the sun only. Balanced draws on a ProSettings sample of 31 pros and uses 4x MSAA, 4x anisotropic filtering and high shader detail. [ProSettings CS2 player settings](https://prosettings.net/lists/cs2/) · [ProSettings video guide](https://prosettings.net/guides/cs2-options/)

## Anti-cheat safety

The project's number one rule: FreeBoost must not interfere with FACEIT AC, Gamers Club AC, Riot Vanguard, Easy Anti-Cheat or BattlEye, nor with CS2 and Steam files, apart from the exceptions below. FreeBoost protects the services, drivers, folders and registry keys used by these anti-cheats, Steam and games. Service, file and registry operations go through the checks in `src-tauri/src/safety.rs`.

What the app **never** does:

- Touch services, drivers, folders or registry keys belonging to anti-cheats, Steam or games, apart from the two CS2 exceptions below. The checks in `safety.rs` also block the Windows services that games and anti-cheats depend on.
- Inject DLLs, read or edit another process's memory, use test signing, change driver signature enforcement through `bcdedit` or create IFEO rules for game executables.
- Force-close games. Games are closed with a window close request (`WM_CLOSE`, the same as Alt+F4 or the X button), never by terminating the process. The process list comes from a system snapshot (Toolhelp), without opening a handle to any process. The RAM tab can force-close selected eligible apps after confirmation; the OneDrive removal tweak also force-closes `OneDrive.exe`.

**Exception approved by the owner:** the CS2 profiles can write a limited set of graphics and screen settings in the signed-in Steam account's `cs2_video.txt`. Only **Apply** writes screen settings, using the profile and your choices. In the same account's `cs2_machine_convars.vcfg`, they can change only Boost Player Contrast (`r_player_visibility_mode`), which the profiles turn on unless you choose otherwise, the in-game FPS limit (`fps_max`), set to 999 by default unless you choose otherwise, and the menu FPS limit (`fps_max_ui$2`), only when you change it. The benchmark, which runs only when you start it, also restores the original `fps_max` line after the Workshop map changes it. FreeBoost backs up both files before editing them, checks every write with `ensure_cs2_config_edit_allowed`, and keeps other Steam and CS2 files blocked apart from the autoexec.cfg exception below. The benchmark also launches the game through Steam and reads `console.log`, and it creates a temporary scheduled task if it has to resume after a restart. It requires Steam to be open and FACEIT and Gamers Club to be closed.

**Second exception approved by the owner:** only the `autoexec.cfg` file in the installed CS2's `game\csgo\cfg` folder, and only when you ask for it in Launch options, so the game runs your own CFG. Anything already in the file stays byte for byte: FreeBoost backs it up, adds or updates its own marked block, and can remove it again. It never edits your CFG, and it only writes with CS2 closed (checked again right before writing).

Other safeguards:

- FreeBoost refuses to run changes while FACEIT or Gamers Club is open and asks you to close them first; when Riot Vanguard is open, it shows a short notice only.
- Risky tweaks (such as turning off Core Isolation or changing Defender) are marked as dangerous, with an anti-cheat warning and a confirmation.
- If the FACEIT client (or FACEIT AC) is installed, the Disable Core Isolation tweak is locked, because it turns off Memory Integrity (HVCI) and FACEIT AC does not start with it turned off.
- Each tweak you turn on or off has its original value backed up. "Revert all" restores those values, and the app can create a Windows restore point before dangerous tweaks.

## Installation

1. Download the `FreeBoost_X.Y.Z_x64-setup.exe` installer from this repository's [Releases page](https://github.com/PedroNeto05/freeboost/releases) only.
2. Run the installer. The app is installed for all users on the PC.

The installed app always opens as administrator (Windows shows the User Account Control prompt). This is required because many tweaks write to system areas: the machine registry (HKLM), services, the power plan, restore points and cleanup of Windows folders.

When uninstalling, the optional **Remove all settings and backups** checkbox (off by default) also deletes FreeBoost's local data and backups, so use **Revert all** and **Revert CS2 video** first if you want your original settings back.

### Windows SmartScreen warning

The FreeBoost executable and installer have no Authenticode signature, because the project does not pay for a code signing certificate. Windows may show "Windows protected your PC". To continue, click **More info** and then **Run anyway**.

Automatic updates are separate: they use the Tauri updater signature. Before installing an update, FreeBoost checks that signature against the public key embedded in the app, and rejects updates without a valid signature.

## Requirements

- Windows 10 or 11, 64-bit.
- Microsoft Edge WebView2. The FreeBoost installer needs an internet connection to download WebView2 if it is missing. For an offline PC, install the WebView2 Evergreen Standalone Installer before running FreeBoost Setup.

## Development

### Prerequisites

- [Node.js](https://nodejs.org/) (LTS).
- [Rust](https://www.rust-lang.org/tools/install) (stable).
- Visual Studio Build Tools with "Desktop development with C++" and WebView2. See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

### Running

```powershell
npm install
npm run tauri dev
```

Run the terminal as administrator, otherwise the tweaks that need administrator rights will not work.

To build the installer locally: `npm run tauri build`.

### Checks

In the project root:

```powershell
npm run lint           # oxlint
npm run format:check   # oxfmt
npm run i18n:check     # translations and bilingual changelog
npm run build          # TypeScript and frontend bundle
npm run test           # frontend tests (Vitest)
```

In `src-tauri`:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

`npm install` sets up the Husky hooks. **Pre-commit** runs lint and format checks on staged files, checks Rust formatting for Rust changes and verifies translations when translations or the changelog change. **Pre-push** checks TypeScript, runs the frontend and backend tests, and runs Clippy. Never use `--no-verify`: fix the problem. GitHub Actions runs the full checks on pushes and pull requests to `main`. [Test guide](docs/testing.md)

### Structure

```
src/                    React frontend
  pages/                one screen per file (*Page.tsx)
  components/           components per screen; ui/ = shadcn/ui
  lib/                  types.ts, api.ts (invoke wrappers), queries.ts (TanStack Query)
  stores/               global state (Zustand)
src-tauri/              Rust backend
  src/lib.rs            registers modules and commands
  src/safety.rs         anti-cheat checks for services, paths and registry
  src/tweaks/           tweak catalog, profiles, backup and revert
  src/cs2bench/         CS2 video profiles and benchmark
  src/cs2cfg.rs         CS2 CFG export
  src/gpu_settings/     AMD and NVIDIA driver settings
  src/games.rs          game detection and guidance
  src/apps.rs           apps and startup programs
  src/programs.rs       installed programs
  src/leftovers.rs      what Complete and Automatic uninstall find and remove
  src/usage.rs          program usage
  src/restore.rs        restore points and backups
  src/system.rs         system information
  src/cleanup/          cleanup
  src/deepscan/         Deep Scan
  src/repair/           Windows repairs (SFC, DISM, disk check, PATH entries)
  src/hardware/         hardware and BIOS checks
  src/util/             PowerShell, registry, processes, data folders
```

The types in `src/lib/types.ts`, the wrappers in `src/lib/api.ts` and the Rust structs (serde in camelCase) must stay in sync.

### Contributing

- **Anti-cheat safety.** Every code path that touches services, processes, files or the registry goes through `safety.rs` (`ensure_service_allowed`, `ensure_path_allowed`, `ensure_registry_allowed`); closing processes goes through `ensure_process_close_allowed`. The CS2 video and benchmark flows use `ensure_cs2_config_edit_allowed` for each configuration write, and the autoexec.cfg option uses `ensure_cs2_autoexec_edit_allowed`. Mark risky tweaks as dangerous and include an anti-cheat warning. Pull requests that weaken these rules will not be merged.
- **Libraries over hand-written code.** UI components come from shadcn/ui (`npx shadcn@latest add <component>`); reach for existing crates and React libraries before writing from scratch.
- **Lightweight.** No unnecessary polling and no heavy libraries (no recharts, moment or full lodash). No loading screens: data is loaded at startup with TanStack Query.
- **Theme and language.** Use semantic colors (`bg-card`, `text-primary`, `text-warning`...) and make each new screen work in Light, Dark, and Dark green. Use the translation files for UI text in English and Brazilian Portuguese.

## Release (for maintainers)

1. Update the version in `package.json` and `src-tauri/Cargo.toml` (both must match).
2. Write the `## [X.Y.Z]` section in `CHANGELOG.md`, with `<!-- lang:en -->` and `<!-- lang:pt-BR -->` on their own lines before the relevant notes. Write one plain-text item per line for the release and the app's **What's new** screen.
3. Commit, create the `vX.Y.Z` tag and push the tag.

GitHub Actions runs CI, verifies that the versions match the tag and creates a draft release containing the NSIS installer, its Tauri updater signature (`.sig`) and `latest.json`. Review and publish the release to make it available to the updater.

Store the updater private key in the `TAURI_SIGNING_PRIVATE_KEY` repository secret and its password, if set, in `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The private key must match the public key in `src-tauri/tauri.conf.json`.

## License

See [third-party notices](THIRD-PARTY-NOTICES.txt) for the bundled dependencies and [CS2 preview art](docs/cs2-preview-art.md) for Valve’s images.

FreeBoost is free software under the GNU General Public License v3.0 (see [LICENSE](LICENSE)). You can use, study, modify and redistribute the app, but modified versions that are distributed must remain under the GPL-3.0, with the source code available and the license notices kept.
