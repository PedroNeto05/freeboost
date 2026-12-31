# Frontend tests

The React frontend is tested with **Vitest** + **Testing Library** in **jsdom**, with the Tauri backend replaced
by the official mocks from `@tauri-apps/api/mocks`. Tests never touch the real system: no command reaches Rust,
nothing is read from or written to Windows. Backend tests are separate (`cd src-tauri; cargo test --lib`).

## Running

| Command                                          | What it does                                                   |
| ------------------------------------------------ | -------------------------------------------------------------- |
| `npm run test`                                   | Runs every frontend test once (`vitest run`). CI and pre-push. |
| `npm run test:watch`                             | Watch mode while you work (`vitest`); press `h` for filters.   |
| `npx vitest run src/pages/SettingsPage.test.tsx` | One file. `-t "reverts"` filters by test name.                 |

`npm run test` runs in the CI (`.github/workflows/ci.yml`, step "Testes do front") and in the husky **pre-push**
hook, next to `tsc --noEmit`. The pre-commit hook stays light (lint + format only).

## Stack and configuration

- **Vitest** is configured inside `vite.config.ts` (`test` block), so tests use the same plugins and the same
  `@/` alias as the app. Test files are never imported by `src/main.tsx`, so they are not in the production bundle.
- **jsdom** (not happy-dom): it is the environment Testing Library and Radix (shadcn/ui) are tested against;
  Radix Select/DropdownMenu/Dialog work in it with the few stubs in `src/test/setup.ts`.
- **No globals**: import `describe`, `it`, `expect`, `vi` from `vitest`. jest-dom matchers (`toBeInTheDocument`,
  `toBeChecked`...) are loaded by the setup file.
- **Lint/format**: test files follow the same oxlint/oxfmt rules as production code, plus the `vitest` oxlint plugin
  (`it.only`/`describe.only` and duplicated test titles are errors). Types are checked by `tsc --noEmit` like the
  rest of `src/`.

## Where tests live

Next to the file they test, named `<file>.test.ts(x)`:

```
src/pages/SettingsPage.tsx
src/pages/SettingsPage.test.tsx
src/components/layout/language-menu.tsx
src/components/layout/language-menu.test.tsx
src/lib/format.ts
src/lib/format.test.ts
```

Why co-located: the test is found (and updated) together with the code, imports stay short (`./SettingsPage`), and a
missing test is visible in the file list. Shared helpers live in `src/test/` (never imported by app code).

| File                   | Purpose                                                                         |
| ---------------------- | ------------------------------------------------------------------------------- |
| `src/test/setup.ts`    | Runs before every test file: jsdom stubs, clean state before/after each test.   |
| `src/test/tauri.ts`    | Fake backend: `mockTauri`, `rejectWith`, `runOutsideTauri`, typed commands.     |
| `src/test/promises.ts` | `pending` (never answers) and `deferred` (the test answers when it wants).      |
| `src/test/render.tsx`  | `renderWithProviders`, `setTestLanguage`, `seedQueries`, `TEST_LANGUAGES`.      |
| `src/test/zustand.ts`  | Resets every Zustand store after each test (pattern from the Zustand docs).     |
| `src/test/fixtures/`   | Typed fixtures (`systemInfo()`, `tweak()`, `profile()`, `cs2benchStatus()`...). |

## What every test gets for free

`src/test/setup.ts` makes each test start from a freshly opened app:

- fake Tauri backend installed, "running inside Tauri" (`isTauri()` is `true`), with only the boot defaults:
  `set_locale`, `plugin:app|version`, `plugin:updater|check` (no update), and `gpu_settings_plan` and `gpu_backups`
  (both empty);
- empty query cache (the app's own `queryClient`, cleared after each test; retries off so errors show at once);
- every Zustand store back to its initial state, `localStorage` empty;
- interface in English, open toasts dismissed.

After each test it **fails the test** if:

- a Tauri command was called without a mock (the call also rejects with a message naming the command);
- a `t()` key that exists in no language was rendered (it would show the raw key on screen).

## Mocking the backend (`src/test/tauri.ts`)

`mockTauri` takes a map `command → response`. The response is a value, or a function of the command's arguments.
Command names, arguments and results are typed from `TAURI_COMMANDS`, which mirrors `src/lib/api.ts` (a test fails
if `api.ts` calls a command that is missing there, so add new commands in the same change).

```tsx
import { mockTauri, rejectWith } from "@/test/tauri";
import { tweak, revertAllReport } from "@/test/fixtures";

const tauri = mockTauri({
  list_tweaks: [tweak(), tweak({ id: "hags", name: "HAGS" })],
  set_tweak: ({ id, enabled }) => tweak({ id, applied: enabled }), // typed args
  revert_all_tweaks: rejectWith("Access denied"), // backend error, a plain string like Rust sends
  "plugin:process|restart": undefined, // plugin commands are untyped
});

expect(tauri.callsTo("set_tweak")).toEqual([{ id: "hags", enabled: true }]);
tauri.on("list_tweaks", []); // replace a response later (e.g. after a mutation invalidates the query)
tauri.clearCalls(); // forget the calls made while rendering
```

- Call `mockTauri` **before** rendering. Calling it again adds/replaces commands.
- Simulate errors with `rejectWith("message")` (or a function that throws): the Rust backend rejects with an
  already translated string, which the screens show through `errorMessage()`.
- `runOutsideTauri()` simulates plain `vite` in a browser (`isTauri()` false).

### Events

`listen()` from `@tauri-apps/api/event` works against the fake backend. Fire an event with `tauri.emit` (wrapped in
`act()`; payload typed for the app's events in `TauriEvents`):

```tsx
import { DEEPSCAN_PROGRESS_EVENT } from "@/lib/types";

await tauri.emit(DEEPSCAN_PROGRESS_EVENT, {
  phase: "temp",
  currentPath: "C:\\Temp",
  filesScanned: 10,
  bytesFound: 0,
  percent: 5,
});
```

A pending command can be held open to test in-progress states: return a promise you resolve later.

```tsx
let finish!: (r: DeepScanResult) => void;
mockTauri({ deepscan_start: () => new Promise((resolve) => (finish = resolve)) });
```

For a command that reports progress over a Tauri channel, call `progress.onmessage(update)` in the mock handler.
Use a deferred result to check the bar after its one-second delay, then resolve or reject the command and check that the bar clears.

## Rendering (`src/test/render.tsx`)

```tsx
const { user } = renderWithProviders(<SettingsPage />, {
  language: "pt-BR", // default "en"
  queryData: { appVersion: "0.1.0", update: null, cs2bench: cs2benchStatus() },
  sidebar: false, // true for components that call useSidebar (LanguageMenu, AppSidebar)
  pageScroll: false, // true for screens with VirtualSettingsList (see below)
});
await user.click(screen.getByRole("button", { name: i18n.t("restore:revert.button") }));
```

Providers: TanStack Query (the app's `queryClient`, so `invalidate()` and `setLanguage()` reach the screen),
`TooltipProvider` and the sonner `Toaster` (toasts are in the DOM and can be asserted).

**`queryData` vs mocked commands.** The real app prefetches every query at boot (`prefetchAll`), so screens never
show a loading state. `queryData` reproduces that: the data is in the cache before the first render (typed per
query, e.g. `queryData.tweaks` is `TweakInfo[]`). Queries you do not seed are fetched through the mocked commands
(use `findBy...` to wait). Mock the commands too when the screen refetches (actions that invalidate a query,
language change), or the test fails with "unmocked command".

**Virtual lists.** jsdom has no layout, so `VirtualSettingsList` renders zero rows. `pageScroll: true` wraps the UI
in the page scroll container of `App.tsx` with an 800 px viewport: the rows that fit (plus overscan, about 30 rows of
56 px) are mounted. Keep fixture lists short, or use the screen's search/filter to reach a row further down.

## Both languages

Screen tests run in English and Portuguese with `describe.each(TEST_LANGUAGES)`. Look texts up through the
translations (`i18n.t("ns:key")` after rendering, which reads the current language) or by role/label, never with a
literal string, so tests survive wording changes:

```tsx
describe.each(TEST_LANGUAGES)("SettingsPage (%s)", (language) => {
  it("renders the title", () => {
    renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });
    expect(screen.getByRole("heading", { level: 1, name: i18n.t("settings:title") })).toBeInTheDocument();
  });
});
```

Outside a render (pure functions such as `src/lib/format.ts`), switch with `setTestLanguage("pt-BR")`. To test the
language switch itself, use the real UI (Settings select or `LanguageMenu`): it calls `setLanguage`, which must call
`set_locale` on the backend (see `language-menu.test.tsx`). Language names in `LANGUAGES` are never translated and
can be queried directly.

Prefer accessible queries: `getByRole(role, { name })`, then `getByLabelText`, then `getByText`. Radix roles:
`switch`, `checkbox`, `combobox` + `option` (Select), `menuitem`/`menuitemradio` (DropdownMenu), `dialog`,
`alertdialog`, `tab`/`tabpanel`.

## Fixtures (`src/test/fixtures/`)

Factories typed with `src/lib/types.ts`; each returns a fresh object and takes overrides:

```tsx
import { dangerousTweak, profile, systemInfo, tweak } from "@/test/fixtures";

tweak({ applied: true });
dangerousTweak({ locked: "FACEIT AC is installed" });
systemInfo({ isAdmin: false, gpuNames: [] });
```

One file per area (`system.ts`, `tweaks.ts`, `cs2bench.ts`, `app.ts`), re-exported by `index.ts`. Add what a screen
needs in the file of its area (e.g. `cleanup.ts`, `apps.ts`, `restore.ts`) and export it from `index.ts`. Texts that
come from the backend (names, descriptions, messages) are already translated by Rust; in fixtures any text works.

## What to test on each screen

For every `src/pages/*Page.tsx` (and the components it owns), in `<Page>.test.tsx`:

1. **Renders in both languages** with the boot data (`queryData`): title, sections, main rows.
2. **Query states**: empty list (empty state with its message), error (the command rejects: the error message and
   any retry button), loading only where the screen really has one (e.g. a scan in progress).
3. **Actions call the right command with the right arguments** (`tauri.callsTo(...)`), and the screen reflects the
   result: toast, updated row, refetched query.
4. **Confirmation dialogs**: cancelling calls nothing; confirming calls the command. Dangerous tweaks show the
   anti-cheat warning before anything runs.
5. **Backend errors** are shown (toast/inline) with the backend's message, and the UI recovers (buttons enabled
   again, state rolled back).
6. **Events and long tasks** (Deep Scan, CS2 benchmark, uninstall): progress from `tauri.emit`, cancel, finish.
7. **No hardcoded text**: every visible string comes from `t()`. The missing-key check catches keys that do not
   exist; review that new UI text has keys in both `src/locales/en` and `src/locales/pt-BR` (`npm run i18n:check`).

Keep tests about behaviour the user sees, not implementation details (no snapshots of whole screens, no CSS class
assertions).

## Regression tests (rule 8 of CLAUDE.md)

**Every fixed bug gets a regression test** that fails without the fix. Write the test first, watch it fail, then fix.
Name it after the bug so it is clear why it exists, for example:

```tsx
// Regression: toasts from the previous scan stayed on screen after a new scan started.
it("clears the previous scan's toasts when a new scan starts", async () => { ... });
```

If a bug really cannot be tested (pure visual issue, real hardware), say so explicitly in the report and in the
commit message.

## Pending hardware checks

- AMD Adrenalin: the coordinator will compare global 3D and per-display results with the panel on an AMD PC. The ignored Rust test `live_gpu_settings_read` prints a snapshot for that comparison.
- NVIDIA Control Panel: real hardware has not been tested. Compare Global Settings, the CS2 program profile and inherited values, and verify that display-only settings direct the player to the correct panel pages.
- Apply and revert (AMD): the automated tests use a fake driver. On a real card, first close CS2, note the values in Adrenalin, turn **Radeon Chill** on (RX 580 has nothing to apply otherwise), then use **Read driver settings → Apply recommended → Revert** and compare with Adrenalin after each step. The ignored test `live_gpu_settings_apply_and_revert` only reads unless `FREEBOOST_GPU_WRITE=1`.
- The automated suites leave the ignored read test disabled. See [the driver settings feasibility notes](graphics-driver.md) for API coverage and evidence.

## CS2 full benchmark

The complete benchmark offers three levels (two rounds per configuration, estimated at 3 minutes per launch):

- **Quick** (default, 3 configurations, 6 rounds, ~18 min): Normal, Light, Heavy.
- **Detailed** (up to 6 configurations, 12 rounds, ~36 min): adds Native + low graphics, Low resolution + max graphics, and Intermediate resolution + low graphics.
- **Maximum** (up to 13 configurations, 26 rounds, ~78 min): adds Intermediate resolution + max graphics and six Heavy-minus-one-setting runs (MSAA, Shadows, Shaders, Models/Textures, Particles, Ambient Occlusion).

Configurations whose resulting `cs2_video.txt` would be identical to an earlier one in the plan are deduplicated (reflected in the count and estimated time; Normal matching Light still sets `normal_is_light` and keeps Light). The intermediate resolution prefers 1280×960 when supported strictly between low and native, otherwise the supported mode between them closest in pixel count to 1280×960.

| Stage               | Configuration                                                                                                                                                                                                                                                                                                                                                        |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Normal              | Launches CS2 with the player's configuration.                                                                                                                                                                                                                                                                                                                        |
| Light               | Keeps an already-low resolution or prefers a supported 1024×768 mode. Uses the Performance profile's graphics values.                                                                                                                                                                                                                                                |
| Heavy               | Uses the selected display's native resolution and the Skins profile's Very High graphics values.                                                                                                                                                                                                                                                                     |
| Native · low        | Native resolution + Performance graphics values.                                                                                                                                                                                                                                                                                                                     |
| Low · max           | Light resolution + Skins Very High graphics values.                                                                                                                                                                                                                                                                                                                  |
| Medium · low / max  | Intermediate resolution + Performance / Skins graphics values.                                                                                                                                                                                                                                                                                                       |
| Heavy − one setting | Heavy with one group set to its Performance low value: MSAA (`setting.msaa_samples`), Shadows (`setting.videocfg_shadow_quality` + `setting.videocfg_dynamic_shadows`), Shaders (`setting.shaderquality`), Models/Textures (`setting.videocfg_texture_detail`), Particles (`setting.videocfg_particle_detail`), or Ambient Occlusion (`setting.videocfg_ao_detail`). |

Only non-Normal configurations can write these keys in `cs2_video.txt`.

| Key                                                                                                               | Light                                                                                                   | Heavy                            |
| ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | -------------------------------- |
| `setting.defaultres`, `setting.defaultresheight`, `setting.aspectratiomode`                                       | Supported low/intermediate mode and its aspect ratio                                                    | Native mode and its aspect ratio |
| `setting.fullscreen`, `setting.coop_fullscreen`, `setting.nowindowborder`, `setting.fullscreen_min_on_focus_loss` | Switches to fullscreen when a resolution change needs it                                                | Same rule                        |
| `setting.refreshrate_numerator`, `setting.refreshrate_denominator`                                                | Keeps the current rate if the mode supports it, otherwise uses the highest available rate for that mode | Same rule                        |
| `setting.msaa_samples`                                                                                            | 0                                                                                                       | 8                                |
| `setting.r_csgo_cmaa_enable`                                                                                      | 0                                                                                                       | 0                                |
| `setting.videocfg_shadow_quality`                                                                                 | 0                                                                                                       | 3                                |
| `setting.videocfg_dynamic_shadows`                                                                                | 0                                                                                                       | 1                                |
| `setting.videocfg_texture_detail`                                                                                 | 0                                                                                                       | 2                                |
| `setting.r_texturefilteringquality`                                                                               | 0                                                                                                       | 5                                |
| `setting.shaderquality`                                                                                           | 0                                                                                                       | 1                                |
| `setting.videocfg_particle_detail`                                                                                | 0                                                                                                       | 3                                |
| `setting.videocfg_ao_detail`                                                                                      | 0                                                                                                       | 3                                |
| `setting.videocfg_parallax_detail`                                                                                | 0                                                                                                       | 1                                |
| `setting.videocfg_hdr_detail`                                                                                     | 3 (Performance)                                                                                         | -1 (Quality)                     |
| `setting.videocfg_fsr_detail`                                                                                     | 0                                                                                                       | 0                                |

Each launch retains the player's V-Sync, Reflex and starting `fps_max`. The workshop script can set `fps_max` to 0
during the run. Only the existing kind of FPS restoration is applied to `cs2_machine_convars.vcfg` afterward. The
app's profile default is 999. The verdict about an FPS cap is an inference from the core (Normal, Light, Heavy) used runs.
During execution, `SetThreadExecutionState` keeps the display awake and prevents sleep, and is cleared on completion,
cancellation, or error.

If the two rounds of a configuration disagree beyond the consistency thresholds (10% average FPS or 20% 1% low), one
extra third round runs immediately with the same safety gates (and updates the progress total and remaining time). If
any pair among the three is consistent, the tightest pair is used for averages and telemetry and the third round is
marked **Not used in average**; otherwise the stage stays inconsistent and the verdict names which core stage(s) varied.

Cancelling during the first three configurations behaves as before (no report, previous saved report kept). Cancelling
or failing after the first three configurations restores settings and delivers a partial report with every completed
configuration. The latest complete or partial report is saved atomically in `%LOCALAPPDATA%\FreeBoost\cs2bench\full-report.json`
as raw codes/values (translated when shown) and reloaded on reopen with its timestamp. Version 2 reports recompute the
monitor assessment from the saved stages and refresh rate, including reports saved before the target FPS fields were
added. Corrupt files and unsupported report versions are ignored.

The monitor target assessment uses Normal's effective refresh rate (video file rate in exclusive fullscreen; current
Windows rate on the game's display in windowed/borderless; omitted if unavailable). The nominal Headroom targets are
1.25× Hz for average FPS and 1× Hz for 1% low. A result within 5% below either target counts as meeting it, using the
same noise tolerance as the nearly flat FPS comparison. The tolerance also applies when comparing average FPS to Hz
and when choosing the highest-quality tested consistent configuration that meets Headroom (ranked by resolution pixels
then graphics score). For example, at 144 Hz, Normal with roughly 297 average FPS and 142 FPS 1% low has Headroom.
Detailed and Maximum also report resolution vs. graphics crossover (Heavy → Low·max and Heavy → Native·low), and
Maximum adds a sorted **Impact of each
setting** list; differences are only shown when both sides are consistent, ranges do not overlap, and the change exceeds
run-to-run spread (otherwise **No clear difference**).

The complete benchmark saves a write-ahead backup for each round. On completion, cancellation or error it tries to
restore after the game closes. If CS2 is still open, the backup survives closing the app, a crash, or a restart.
FreeBoost retries on opening and the Video tab also offers **Restore settings**. At round end, FreeBoost restores the
graphics values it changed and the full display group if it changed any display value. If that restore fails, the
backup records the round-end restore for retry. In recovery after an interruption, a later resolution or display
mode change preserves the full display group. Refresh rate, aspect ratio and fullscreen focus changes alone are
treated as game normalization. Later graphics and nonzero FPS limit edits take precedence for their respective keys
in that recovery. FreeBoost removes the backup after rereading and verifying the expected values.

For manual validation on a test PC with the workshop map subscribed, use a Steam session with anti-cheat programs
and clients closed and their processes stopped. Idle resident drivers can stay loaded. Save the two configuration
files and note the display mode, graphics and FPS limit. Open the level dialog, check the three levels' round counts
and estimates, and cancel to verify that nothing starts. Run Quick, Detailed, and Maximum (or cancel Maximum after the
third configuration to verify the partial report and restoration), confirm the screen stays awake during a long run,
and verify the final files, monitor target assessment, crossover/setting impacts, sorting and resolution/aspect filters
(including at 640 px in light and dark themes), and that the report reappears with its timestamp after reopening FreeBoost
(and switches language cleanly). Repeat by cancelling in Light, closing FreeBoost in Heavy, and reopening it after an
interruption, and verify that the frame time telemetry option also comes back. With CS2 still open at recovery, close
it normally and check deferred restoration. Test a harmless later
config change while CS2 is closed and verify that it survives recovery. Check AMD and NVIDIA separately, including
missing sensors, and check the original benchmark independently.

With a long report at 640 px, scroll the rounds and expand a round. Check that the title, filters and column headings
stay visible while the rows scroll. At each end, keep scrolling to move the page. Tab to the rounds, scroll with the
keyboard, then sort or filter and check that the list returns to the top.

With CS2 closed, record the original display, graphics, FPS limit and player contrast, then apply a video profile.
Open a round with different settings and choose **Apply** in **CS2 settings**. Check that the dialog lists only changed values,
then cancel and compare the files. Confirm via the round or the recommendation. Check that Video refreshes and the
round says **In use**. Open CS2 to confirm the tested display and graphics settings and the profile's FPS limit and
contrast. With CS2 still open, try applying a different round and check the close-CS2 warning. Close the game, use
**Revert CS2 video** once and verify that the original display, graphics, FPS limit and player contrast are restored.
Check that Revert is no longer available for that account.

On either benchmark, navigate away from the CS2 screen and minimize FreeBoost during a run. At the end, verify that
FreeBoost restores the window and focuses it or requests attention on the taskbar if Windows declines focus. It should
do this only once at the end of the run. Verify the completion, partial-result and error dialogs, including the stop
reason on an interrupted run. Esc and outside clicks leave the dialog open. **Close** acknowledges it and leaves the
report available on the CS2 screen. Switching pages or reopening FreeBoost with a saved report does not show the dialog
again. With a completion dialog open and both benchmarks idle, close FreeBoost using the window's X. Cancel a run
and verify that FreeBoost does not request focus or show a completion dialog.

For both benchmarks on Windows 11, start with CS2 set to exclusive fullscreen at 1280×960. Click **Start** and
immediately activate another window while Steam opens CS2. Check that CS2 comes to the foreground or FreeBoost
asks you to click CS2 on the taskbar. Click it if prompted and verify that the prompt clears. During measurement,
briefly switch away and back in under two seconds, then on a separate run keep another window active for at least
three seconds. Verify that the brief switch is tolerated and the sustained switch repeats the same round once.
Repeat the sustained switch during the retry and verify the final message. Cancel during a retry in the full
benchmark and check that the settings are restored. If the map returns to the menu without a VProf result,
check that the attempt is rejected within a few seconds of disconnect instead of waiting six minutes.

The complete benchmark can start `FreeBoost.Cs2Benchmark.Frames`, a read-only, real-time ETW session that listens
for DXGI presents from the verified CS2 process. Max and min FPS are the highest and lowest present counts in
retained one-second buckets through the last active map tick, including for rounds excluded from the average.
Both fields are `None` if the session is unavailable, starts too late, loses events, sees ambiguous swap chains or
invalid event data, has a window shorter than 15 seconds, or cannot deliver a usable result by the time the game
closes. Safety blocks, PID changes, cancellation, errors, and map restarts invalidate the capture. The ETW mean must
be within 15% of the VProf average. Average FPS and 1% low come from VProf and are used for the verdict.

On a test PC, check that the session stops when the measurement ends or the round is interrupted, and verify
that map exit does not depress the minimum. Compare the ETW mean against the VProf average for each measured round.
Repeat equivalent runs with ETW capture enabled and with it disabled in a test build to check for an impact on
average FPS and 1% low.

The thresholds are estimates for this map. GPU saturation starts at 95% and CPU-limit comparisons require GPU use below
85%. A light-stage gain of 12% is clear and up to 5% in either direction is nearly flat. A clear gain with GPU use of at
least 85% in the Normal stage points to the graphics card. The FPS-limit check uses a 2%
spread across the core stages' used rounds with low GPU and CPU load. Within one stage, the used rounds must agree
within 10% for FPS and 20% for 1% low. RAM pressure requires less than 1 GiB free and at least five disk page reads per
second together for at least 10% of the samples in both used rounds. VRAM needs at least 95% use with a drop of 20% in
1% low and in the 1% low to average FPS ratio. Thermal slowdown needs at least 85 °C at the GPU or 100 °C at its
hotspot with a 10% clock drop under load. The analysis requires at least 15 usable readings for each required signal in
a round.

## FreeBoost NSIS installer

Use snapshots of a disposable Windows 10 or 11 x64 VM in English and Brazilian Portuguese.

1. Install the release candidate. Check the setup language, the FreeBoost entry in Installed apps, and the installed
   `LICENSE` and `THIRD-PARTY-NOTICES.txt`. Open FreeBoost and verify the version and both app languages in Settings.
2. Close FreeBoost and run setup again in the same directory. Choose the in-place option. Open FreeBoost and check the
   version, language preference and backups. Repeat with an older test build and the in-app updater when available.
   Verify the update keeps any pending benchmark state and its resume task.
3. Uninstall from Installed apps with FreeBoost open (leaving **Remove all settings and backups** / **Remover todas as
   configurações e os backups** unchecked, its default) and repeat from a fresh snapshot with `uninstall.exe /S`. Check
   that the app closes or setup asks you to close it, the executable, installed notices, shortcuts and uninstall entry
   disappear after success, and an unrelated file in the install directory stays. Repeat the interactive flow in both
   languages. A task cleanup failure or a failure to delete `%LOCALAPPDATA%\FreeBoost` (e.g. a locked file) should show
   a warning interactively, still run the task cleanup, and return exit code 2 in silent mode without opening a dialog.
4. Repeat with a reversible Windows tweak applied and a pending benchmark, leaving the checkbox unchecked. Verify that
   uninstall leaves the tweak, `com.freeboost.app`, benchmark recovery files and backups under
   `%LOCALAPPDATA%\FreeBoost` intact. Only the matching `\FreeBoost\ResumeBenchmark` task and its empty folder should
   disappear. Test with an unrelated task in the folder and a same-named task with a different action. Reinstall and
   check that the retained data still lets you undo the tweak and recover or cancel the benchmark.
5. Repeat with the checkbox ticked (**Remove all settings and backups** / **Remover todas as configurações e os
   backups**) in both languages:
   - With a backup present under `%LOCALAPPDATA%\FreeBoost`, answer **No** to the confirmation prompt: uninstall
     completes and everything under `%LOCALAPPDATA%\FreeBoost` (and `com.freeboost.app`) stays intact.
   - From a fresh snapshot with a backup present, tick the checkbox and answer **Yes**: uninstall completes and both
     `com.freeboost.app` and `%LOCALAPPDATA%\FreeBoost` disappear (already applied Windows, graphics card and CS2
     settings stay as they are).
   - From a fresh snapshot with data and backups present, run `uninstall.exe /S /DELETEAPPDATA`: no dialog opens and
     both `com.freeboost.app` and `%LOCALAPPDATA%\FreeBoost` disappear.
   - Verify that an update (in-place or in-app updater) keeps `%LOCALAPPDATA%\FreeBoost` and `com.freeboost.app`.
   - CS2, Steam, and their files must never be touched by the installer or uninstaller.

## Complete uninstall

The Rust tests (`src-tauri/src/leftovers/tests.rs`) use temporary folders, a throwaway registry key and a fake Recycle
Bin. They never open an uninstaller. Validate the real flow on a test PC or virtual machine, never on a PC in use.

Start FreeBoost and the test installers from Explorer or a regular terminal. A program started by a packaged (MSIX) app
can write AppData and HKCU to that app's private copy, and FreeBoost refuses folders whose real path is elsewhere, so
the review comes up empty.

1. Install a small free program that is not in the blocked groups, open it once and note its folders in AppData.
2. Uninstall it with **Normal**. No search runs and no review opens.
3. Install it again, choose **Complete** and cancel the uninstaller. Nothing is searched or removed.
4. Choose **Complete** again, go to another screen and finish the uninstaller. The review opens on that screen. Check that
   every path belongs to the program and that items with possible personal files are unchecked.
5. Close with **Keep everything**. Every item is still there.
6. Repeat, reinstall the program while the review is open and confirm. Every item is kept because the program is back.
7. Repeat and confirm. Files are in the Recycle Bin, and the `.reg` backup in Restore brings the registry key back.
8. Repeat without administrator rights. Items in Program Files, ProgramData and HKLM can't be checked, and the rest works.
9. Check the dialog at 640 px wide, with a long list, in the light, dark, dark green and system themes.

## Batch uninstall

The automated tests use a fake backend. Validate the real flow on a test PC or virtual machine with three small free
programs (include one that uses Inno Setup or NSIS):

1. Mark them, search, sort and switch tabs. The marks stay. Protected programs and programs that block removal can't
   be marked.
2. Uninstall the batch with **Normal**. Only one uninstaller is open at a time, and the next opens after the current
   program leaves the list and its uninstaller windows close.
3. Repeat and cancel the first uninstaller. Nothing else opens until you choose **Continue with the next** or **Stop**.
   With Inno Setup and NSIS, which copy themselves to %TEMP%, "still installed" must show only after their window
   closes, both when cancelling and when finishing. Exit surveys, restarted Explorer processes, and the processes
   they launch must not hold the batch.
4. Press **Stop** with an uninstaller open. The batch ends at once, the uninstaller stays open, and until you close it
   that program's button and new batches are disabled and no leftover review opens. The other buttons work.
5. Change screens while the batch runs. The progress bar stays, and the other Uninstall buttons are disabled.
6. Deny the administrator prompt of one item. The batch goes on and the summary says it didn't open.
7. Repeat with **Complete**, including a blocked program. No review opens before the batch ends; then one opens per
   removed program.
8. Check the footer, the confirmation and the bar at 640 px wide in every theme.
9. With a test uninstaller that leaves a helper running, check the wait limits: two minutes after its registry
   entry disappears, 15 minutes after the original process exits while the entry remains, or two hours while the
   original process is still running. The batch ends with **uninstaller still open** if a process is known to be
   running. The next item stays unstarted, the helper keeps running, and Complete skips the review for that item.
   Repeat with a temporary uninstaller copy whose parent exits before the copy can be seen in the process snapshot.

## Automatic uninstall

Use a disposable Windows VM with snapshots. Include Greenshot, an MSI package that can report a pending restart,
a verified NSIS uninstaller and a program that only offers an interactive uninstaller, such as Rainmeter 5.

The ordinary Rust suite exercises command detection with temporary files, dialog policy with English and
Brazilian Portuguese test cases, and Win32 messaging with test windows. It covers a slow button handler,
background operation, progress updates and recovery from prompts that need input.
The registry regressions run under the FreeBoost test key and check both string and DWORD flags.

| Silent command              | Evidence to verify in the VM                                                                                                                                                                                                                                                                                                                                                                              |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| WiX Burn                    | Check a cached bundle with a matching registration GUID and PE section. Its arguments should be /uninstall /quiet /norestart. [WiX registration](https://github.com/wixtoolset/wix/blob/main/src/burn/engine/registration.cpp) and [PE section](https://github.com/wixtoolset/wix/blob/main/src/burn/engine/section.cpp).                                                                                 |
| Squirrel.Windows / Electron | Check the registered Update.exe --uninstall command and the -s alias. [Squirrel option parser](https://github.com/Squirrel/Squirrel.Windows/blob/develop/src/Update/StartupOption.cs).                                                                                                                                                                                                                    |
| Qt Installer Framework      | Check a maintenance tool with the maintenance marker and the CLI confirmation option. Use purge --confirm-command. [Qt binary markers](https://github.com/qtproject/installer-framework/blob/master/src/libs/installer/binarycontent.h) and [Qt CLI](https://doc.qt.io/qtinstallerframework/ifw-cli.html).                                                                                                |
| Advanced Installer          | Check the /x // bootstrapper form and its /exenoui and MSI options. [Advanced Installer EXE setup](https://docs.advancedinstaller.com/exe-setup-file.html).                                                                                                                                                                                                                                               |
| InstallShield Express       | Check the registered Setup.exe /v/x form used to delegate removal to MSI. An InstallScript command that needs a recorded response goes to the original uninstaller. [Revenera Express arguments](https://docs.revenera.com/isxhelp31/Content/helplibrary/IHelpSetup_EXECmdLine.htm) and [InstallScript response files](https://docs.revenera.com/installshield26helplib/helplibrary/SilentUninstall.htm). |

1. Open the confirmation for one program and for a batch. Choose **Automatic** and check the names listed for
   unavailable cleanup. Leave a runtime in the batch to check its normal fallback.
2. Check that **Remove program leftovers** starts on and **Also remove settings and data** starts off. Turn on data
   removal, then turn off leftover removal. The data checkbox clears and disables. Close and reopen the dialog.
   The closing animation retains its contents, and the next opening starts in **Normal** with both options reset.
3. Uninstall Greenshot in Automatic mode. Check that cleanup starts after its registry entry is gone and the
   uninstaller closes. Test all checkbox combinations from a fresh snapshot. Verify the install remnants, broken
   shortcuts, and Greenshot registrations under the current user's Classes key, including the toast icon folder.
   Check that profile folders, program settings in AppData and Documents, and files such as `settings.ini` in the
   install folder only go with data removal enabled. Check that an empty install folder or one containing only
   known program binaries goes with leftover removal enabled. Review the system registry backups in Restore and
   restore the four Classes entries. Check the icon color, both notification flags, and the CustomActivator GUID.
   Add an unknown value and verify the app ID stays with **Couldn't confirm it belongs to this program**.
   Repeat after the toast icon folder or the owned LocalServer32 registration is already gone. The CLSID parent
   goes when the local server was its only content. An unrelated association or sibling COM registration stays.
4. Repeat without administrator rights. Add an unexpected executable to a left-behind folder and try recycling a
   file larger than the Recycle Bin accepts. Check that the summary lists the kept items with their reasons and
   opens the normal leftover review. Repeat with a second version installed and check that shared items stay.
5. Run the interactive uninstall as a standard user.
   Deny the UAC request and check the batch records the denial. Relaunch FreeBoost as administrator and repeat.
   Confirm the assistant only advances supported controls of the opened process and its tracked descendants.
   Check a native Task Dialog and a modern window with accessible buttons and checkboxes.
   The assistant reads both through Windows UI Automation, applies the same rules as for classic controls,
   and leaves prompts with unsupported controls for the user. Verify that mouse position and foreground focus stay put.
   Use another app while the second uninstaller in a batch opens behind it. Check that FreeBoost keeps the
   other app in focus, follows any confirmation dialog, and can retry an unchanged page once when it becomes active.
   For the Rainmeter 5 wrapper, verify that an uninstaller next to the program is only chosen when
   its product and publisher match both the program and the registry, and the installer format is verified.
   Check both settings and data choices, declining a restart, and clearing options to open a website or survey.
   For Rainmeter, check that the verification checkbox follows the selected data option. Keep UAC open during
   the progress page. After success, check that the assistant dismisses the single **OK** button.
   Deny elevation and check that the failure dialog remains open so the user can read it.
   Check that a hidden uninstaller and a long progress page with no enabled advance button leave the normal
   progress message in place. Let the operation run for more than three minutes and check that FreeBoost
   clicks **Finish** when it becomes available. Leave an unknown prompt, offer or license waiting for input
   and check **Continue in the … uninstaller** after about 20 seconds without changes. Answer the prompt and
   check that the message clears and the assistant advances on the next supported page.
6. When the MSI reports a pending restart and its
   registry entry remains, the batch continues and the summary shows **Finishes when you restart your PC**.
   Check the uninstall count, the still-installed results, and that cleanup is skipped for the pending item.
   When the registry entry is gone, it counts as uninstalled and shows **Restart to finish**.
7. Stop during an interactive and a silent uninstall. The assistant stops clicking and the current uninstaller
   stays open. The next program stays unstarted, and the summary updates when the current program finishes.
   Check the confirmation, progress bar, summary and review at 640 px in every theme and both languages.
8. Repeat the batch wait-limit check in Automatic mode. Check that the next program stays unstarted and the
   summary reports both the open uninstaller and the skipped cleanup, even if the entry already disappeared.

## Anti-cheat gate (FACEIT, Gamers Club, Vanguard)

Validate on a Windows PC with the clients installed (process detection only; never tests installed services/drivers):

1. **FACEIT open before FreeBoost:** open the FACEIT client or FACEIT AC, then open FreeBoost. Confirm only the close
   screen and window title bar appear, nothing changes on the PC, and clicking **Check again** while it is still open
   keeps the screen with the status message. Close FACEIT completely (including the tray icon near the clock) and click
   **Check again**: FreeBoost loads and opens normally.
2. **FACEIT opened after FreeBoost:** with FreeBoost already open (for example on Optimizations with a search typed),
   open FACEIT and try an action that makes a change. Confirm the action does not run and the close screen covers the
   app while the title bar stays usable. Close FACEIT and click **Check again**: the app returns to the same screen
   with its state and focus intact.
3. **Gamers Club:** repeat steps 1 and 2 with the Gamers Club client or Gamers Club AC (`GCAC.exe`), and once with both
   FACEIT and Gamers Club open to check both names in the title.
4. **Riot Vanguard:** with Vanguard running (`vgc.exe` or `vgtray.exe`) and without FACEIT or Gamers Club, open
   FreeBoost. Confirm the app is not blocked and shows the dismissible notice banner at the top; dismiss it and confirm
   it stays hidden for the session.
