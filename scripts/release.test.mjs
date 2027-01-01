import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  checkConfig,
  checkSignedVersion,
  checkTag,
  checkUpdater,
  draftAssets,
  draftEdit,
  versionNotes,
} from "./release.mjs";

const version = "0.1.0";
const repo = "PedroNeto05/freeboost";
const notes = "<!-- lang:en -->\n\nFirst release.\n\n<!-- lang:pt-BR -->\n\nPrimeira versão.";
const signatureWithComment = (comment) =>
  Buffer.from(`untrusted comment: test\nsignature\ntrusted comment: ${comment}\nglobal\n`).toString("base64");

test("only a version-matched tag can be released", () => {
  checkTag("refs/tags/v0.1.0", version);
  assert.throws(() => checkTag("refs/heads/main", version), /existing v0.1.0 tag/);
  assert.throws(() => checkTag("refs/tags/v0.1.1", version), /existing v0.1.0 tag/);
});

test("prepare checks the event ref, checkout, lockfile and updater endpoint", (t) => {
  const folder = mkdtempSync(join(tmpdir(), "freeboost release "));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  execFileSync("git", ["clone", "--shared", "--no-checkout", "--no-tags", join(import.meta.dirname, ".."), folder], {
    stdio: "pipe",
  });
  for (const name of ["scripts", "src-tauri"]) mkdirSync(join(folder, name));
  for (const name of [
    "scripts/release.mjs",
    "scripts/changelog-languages.mjs",
    "package.json",
    "package-lock.json",
    "src-tauri/Cargo.toml",
    "src-tauri/Cargo.lock",
    "src-tauri/tauri.conf.json",
  ]) {
    writeFileSync(join(folder, name), readFileSync(new URL(`../${name}`, import.meta.url)));
  }
  writeFileSync(join(folder, "CHANGELOG.md"), `## [${version}]\r\n\r\n${notes.replaceAll("\n", "\r\n")}\r\n`);
  const git = (...args) => execFileSync("git", args, { cwd: folder, stdio: "pipe" });
  git("update-ref", `refs/tags/v${version}`, "HEAD");

  const output = join(folder, "github output.txt");
  const run = (overrides) =>
    spawnSync(process.execPath, [join(folder, "scripts", "release.mjs"), "prepare"], {
      cwd: folder,
      encoding: "utf8",
      env: {
        ...process.env,
        GITHUB_REF: `refs/tags/v${version}`,
        GITHUB_REPOSITORY: repo,
        GITHUB_OUTPUT: output,
        ...overrides,
      },
    });
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  const [tag, marker, ...body] = readFileSync(output, "utf8").trimEnd().split("\n");
  assert.equal(tag, `tag=v${version}`);
  assert.equal(body.pop(), marker.slice("notes<<".length));
  assert.equal(body.join("\n"), notes);
  assert.match(run({ GITHUB_REF: "refs/heads/main" }).stderr, /existing v0.1.0 tag/);
  assert.match(run({ GITHUB_REPOSITORY: "someone/fork" }).stderr, /releases\/latest\/download\/latest.json/);

  const cargo = join(folder, "src-tauri", "Cargo.toml");
  const manifest = readFileSync(cargo, "utf8");
  writeFileSync(cargo, manifest.replace(`version = "${version}"`, 'version = "0.1.1"'));
  assert.match(run().stderr, /Cargo.toml version/);
  writeFileSync(cargo, manifest);

  const cargoLock = join(folder, "src-tauri", "Cargo.lock");
  const locked = readFileSync(cargoLock, "utf8");
  writeFileSync(cargoLock, locked.replace(/(name = "freeboost"\r?\n)version = "[^"]+"/, '$1version = "0.1.1"'));
  assert.match(run().stderr, /Cargo.lock version/);
  writeFileSync(cargoLock, locked);

  const lock = join(folder, "package-lock.json");
  const contents = readFileSync(lock, "utf8");
  writeFileSync(lock, JSON.stringify({ ...JSON.parse(contents), version: "0.1.1" }));
  assert.match(run().stderr, /package-lock.json version/);
  writeFileSync(lock, contents);
  git("update-ref", "-d", `refs/tags/v${version}`);
  assert.match(run().stderr, /rev-parse --verify/);
});

test("the updater requires a public key and a signature bound to the app version", () => {
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  assert.match(checkConfig(config, version, repo), /minisign public key/);
  assert.throws(() => checkConfig({ ...config, version: "0.1.1" }, version, repo), /Tauri version/);
  config.plugins.updater.requireSignedVersion = false;
  assert.throws(() => checkConfig(config, version, repo), /must require a signed version/);
  config.plugins.updater.requireSignedVersion = true;
  config.plugins.updater.pubkey = "";
  assert.throws(() => checkConfig(config, version, repo), /Invalid base64 updater public key/);

  checkSignedVersion(signatureWithComment("timestamp:1\tfile:setup.exe\tversion:0.1.0"), version);
  assert.throws(
    () => checkSignedVersion(signatureWithComment("timestamp:1\tfile:setup.exe"), version),
    /bind the release version/,
  );
  assert.throws(() => checkSignedVersion(signatureWithComment("version:0.1.1"), version), /bind the release version/);
});

test("release notes need non-empty English and Portuguese sections", () => {
  assert.equal(versionNotes(`## [${version}]\n\n${notes}\n`, version), notes);
  assert.equal(versionNotes(`## [${version}]\n\n${notes}\n\n## [0.0.1]\nOld`, version), notes);
  assert.throws(() => versionNotes("## [0.0.1]\nOld", version), /No CHANGELOG/);
  assert.throws(() => versionNotes(`## [${version}]\n<!-- lang:en -->\nEnglish`, version), /Portuguese/);
  assert.throws(() => versionNotes(`## [${version}]\n${notes.split("Primeira")[0]}`, version), /Empty pt-BR/);
});

test("the draft needs all three non-empty uploads", () => {
  const assets = ["FreeBoost_0.1.0_x64-setup.exe", "FreeBoost_0.1.0_x64-setup.exe.sig", "latest.json"].map((name) => ({
    name,
    state: "uploaded",
    size: 1,
  }));
  const draft = { draft: true, prerelease: false, tag_name: "v0.1.0", assets };
  assert.equal(draftAssets(draft, version).installer, assets[0]);
  for (const missing of assets) {
    assert.throws(
      () => draftAssets({ ...draft, assets: assets.filter((asset) => asset !== missing) }, version),
      /asset/,
    );
  }
  assert.throws(() => draftAssets({ ...draft, draft: false }, version), /must be a draft/);
  assert.throws(() => draftAssets({ ...draft, prerelease: true }, version), /must be marked stable/);
  assert.throws(() => draftAssets({ ...draft, tag_name: "v0.1.1" }, version), /draft tag/);
});

// Regression: editing only the body made GitHub rename the v0.1.0 draft to "untagged-...".
test("editing the draft notes keeps its tag", () => {
  const edit = draftEdit(version, "Notes");
  assert.ok(edit.includes("tag_name=v0.1.0"));
  assert.ok(edit.includes("body=Notes"));
});

test("latest.json must describe the shipped NSIS installer and both language sections", () => {
  const installer = { id: 123, name: "FreeBoost_0.1.0_x64-setup.exe" };
  const platform = {
    url: `https://github.com/${repo}/releases/download/v0.1.0/${installer.name}`,
    signature: "test-sig",
  };
  const latest = { version, notes, platforms: { "windows-x86_64": platform } };
  const check = (candidate, signature = "test-sig") =>
    checkUpdater(candidate, signature, installer, version, repo, notes);
  check(latest);
  check({ ...latest, platforms: { "windows-x86_64-nsis": platform } });
  const apiAsset = {
    url: `https://api.github.com/repos/${repo}/releases/assets/${installer.id}`,
    signature: "test-sig",
  };
  check({ ...latest, platforms: { "windows-x86_64": apiAsset, "windows-x86_64-nsis": apiAsset } }, "test-sig\r\n");
  assert.throws(
    () => check({ ...latest, platforms: { "windows-x86_64": { ...apiAsset, signature: "test-sig\r\n" } } }),
    /signature must match/,
  );
  assert.throws(
    () => check({ ...latest, platforms: { "windows-x86_64": { ...apiAsset, url: `${apiAsset.url}4` } } }),
    /must point to this draft/,
  );
  assert.throws(() => check(latest, "other-sig"), /signature must match/);
  assert.throws(() => check({ ...latest, notes: notes.split("<!-- lang:pt-BR -->")[0] }), /Portuguese/);
  assert.throws(() => check({ ...latest, version: "0.1.1" }), /version must match/);
  assert.throws(
    () =>
      check({
        ...latest,
        platforms: { ...latest.platforms, "windows-x86_64-nsis": { ...platform, url: `${platform.url}.zip` } },
      }),
    /must point to this draft/,
  );
});

test(
  "the uninstall hook skips updates and preserves tasks it cannot identify as FreeBoost's",
  { skip: process.platform !== "win32" },
  () => {
    const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
    const hook = readFileSync(
      new URL(`../src-tauri/${config.bundle.windows.nsis.installerHooks}`, import.meta.url),
      "utf8",
    );
    assert.match(hook, /!macro NSIS_HOOK_POSTUNINSTALL\s+;[^\n]*\s+\$\{If\} \$UpdateMode <> 1\s/);
    assert.doesNotMatch(hook, /\b(?:RMDir|DeleteRegKey|APPDATA|Steam)\b/i);
    assert.match(
      hook,
      /SetEnvironmentVariableW\(w "FREEBOOST_UNINSTALL_EXE", w "\$INSTDIR\\\$\{MAINBINARYNAME\}.exe"\)/,
    );
    assert.match(
      hook,
      /\$\{IfNot\} \$\{Silent\}\s+\$\{AndIf\} \$PassiveMode <> 1\s+MessageBox[^\n]+\n\s+\$\{EndIf\}\s+SetErrorLevel 2/,
    );
    const command = hook.match(/-Command "([^"\r\n]+)"/)?.[1].replaceAll("$$", "$");
    assert.ok(command);

    // Execute the actual PowerShell command with a Task Scheduler stand-in.
    const script = String.raw`
function New-Object {
  param([string]$ComObject)
  if ($ComObject -ne 'Schedule.Service') { throw 'Unexpected COM class' }
  $fakeScheduler
}
function Check-Scenario($present, $actions, $other, $child, $expected) {
  $status = @{ Resume = $null -ne $actions; Calls = @() }
  $folder = @{ Name = 'FreeBoost' }
  $folder = [pscustomobject]$folder
  $folder | Add-Member ScriptMethod GetTasks {
    if ($args[0] -ne 1) { throw 'Hidden tasks must be counted' }
    if ($status.Resume) { [pscustomobject]@{ Name = 'ResumeBenchmark'; Definition = @{ Actions = $actions } } }
    if ($other) { [pscustomobject]@{ Name = 'OtherTask' } }
  }
  $folder | Add-Member ScriptMethod GetFolders { if ($child) { [pscustomobject]@{ Name = 'Subfolder' } } }
  $folder | Add-Member ScriptMethod DeleteTask {
    if ($args[0] -ne 'ResumeBenchmark') { throw 'Attempt to delete another task' }
    $status.Resume = $false
    $status.Calls += 'task'
  }
  $rootFolder = [pscustomobject]@{ Name = '\' }
  $rootFolder | Add-Member ScriptMethod GetFolders {
    if ($present) { $folder }
    [pscustomobject]@{ Name = 'Unrelated' }
  }
  $rootFolder | Add-Member ScriptMethod DeleteFolder {
    if ($args[0] -ne 'FreeBoost') { throw 'Attempt to delete another folder' }
    $status.Calls += 'folder'
  }
  $fakeScheduler = [pscustomobject]@{ Name = 'MockScheduler' }
  $fakeScheduler | Add-Member ScriptMethod Connect {}
  $fakeScheduler | Add-Member ScriptMethod GetFolder {
    if ($args[0] -ne '\') { throw 'Expected the root folder' }
    $rootFolder
  }
  & { ${command} }
  if (($status.Calls -join ',') -ne $expected) { throw "Unexpected cleanup: $($status.Calls)" }
}
$env:FREEBOOST_UNINSTALL_EXE = 'C:\Program Files\FreeBoost & Co\FreeBoost.exe'
function Task-Actions($path, $arguments, $count = 1, $type = 0) {
  $items = [pscustomobject]@{ Count = $count; Action = @{ Type = $type; Path = $path; Arguments = $arguments } }
  $items | Add-Member ScriptMethod Item {
    if ($args[0] -ne 1) { throw 'Task actions are indexed from one' }
    $this.Action
  }
  $items
}
$owned = Task-Actions $env:FREEBOOST_UNINSTALL_EXE '--resume-benchmark'
Check-Scenario $false $null $false $false ''
Check-Scenario $true $null $false $false 'folder'
Check-Scenario $true $owned $false $false 'task,folder'
Check-Scenario $true $owned $true $false 'task'
Check-Scenario $true $owned $false $true 'task'
Check-Scenario $true (Task-Actions 'C:\Other\FreeBoost.exe' '--resume-benchmark') $false $false ''
Check-Scenario $true (Task-Actions $env:FREEBOOST_UNINSTALL_EXE '') $false $false ''
Check-Scenario $true (Task-Actions $env:FREEBOOST_UNINSTALL_EXE '--resume-benchmark' 2) $false $false ''
Check-Scenario $true (Task-Actions $env:FREEBOOST_UNINSTALL_EXE '--resume-benchmark' 1 5) $false $false ''
`;
    execFileSync("powershell.exe", [
      "-NoProfile",
      "-NonInteractive",
      "-EncodedCommand",
      Buffer.from(script, "utf16le").toString("base64"),
    ]);
  },
);

// Regression: NSIS's recursive delete followed a junction and erased files outside FreeBoost's folder.
test("removing all settings keeps the target of a junction", { skip: process.platform !== "win32" }, () => {
  const hook = readFileSync(new URL("../src-tauri/windows/installer-hooks.nsh", import.meta.url), "utf8");
  assert.match(hook, /\$\{If\} \$DeleteAppDataCheckboxState = 1\s+SetShellVarContext current/);
  const command = hook.match(/cmd\.exe" (\/d \/c rd [^'\r\n]+)'/)?.[1];
  assert.ok(command);

  const root = mkdtempSync(join(tmpdir(), "freeboost-test-"));
  try {
    const data = join(root, "Free & Boost");
    const outside = join(root, "outside");
    mkdirSync(join(data, "backups"), { recursive: true });
    mkdirSync(outside);
    writeFileSync(join(data, "backups", "a.reg"), "x");
    writeFileSync(join(outside, "keep.txt"), "x");
    symlinkSync(outside, join(data, "backups", "link"), "junction");
    const result = spawnSync("cmd.exe", [command], {
      env: { ...process.env, FREEBOOST_DELETE_DIR: data },
      windowsVerbatimArguments: true,
    });
    assert.equal(result.status, 0);
    assert.equal(existsSync(data), false);
    assert.equal(existsSync(join(outside, "keep.txt")), true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

// Regression: the release build joins the manifest lines after a space and rewrites non-ASCII text in another encoding.
// An XML declaration or an accent there made Windows refuse to start the installed app (side-by-side error).
test("the release manifest stays valid after it is embedded", () => {
  const manifest = readFileSync(new URL("../src-tauri/app.manifest", import.meta.url), "utf8");
  assert.match(manifest, /^<assembly /);
  assert.match(manifest, /^[\x20-\x7e\r\n]+$/);
  assert.match(manifest, /level="requireAdministrator"/);
});
