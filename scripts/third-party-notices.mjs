import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, isAbsolute, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { build } from "vite";

const root = fileURLToPath(new URL("../", import.meta.url));
const target = "x86_64-pc-windows-msvc";
const noticeFile = resolve(root, "THIRD-PARTY-NOTICES.txt");
const read = (file) => readFileSync(file, "utf8").replaceAll("\r\n", "\n").trim();
const json = (file) => JSON.parse(read(file));

// The webview2-com-sys 0.39.1 upstream revision copies this SDK's native loader.
const webview2LoaderNotice = `Microsoft Edge WebView2 SDK (Microsoft.Web.WebView2 1.0.3800.47) — WebView2LoaderStatic.lib
https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License
https://aka.ms/webview2sdklicense

Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

async function frontendPackages() {
  const { packages } = json(resolve(root, "package-lock.json"));
  // Worktrees may share a read-only node_modules junction with another checkout.
  const localModules = resolve(root, "node_modules");
  const modules = realpathSync(localModules);
  const sharedConfigLoader = process.features.typescript ? "native" : "runner";
  const configLoader = relative(localModules, modules) ? sharedConfigLoader : "bundle";
  const result = await build({ root, configLoader, build: { write: false }, logLevel: "warn" });
  const paths = new Set();
  const css = new Set();
  for (const { output } of [result].flat()) {
    for (const item of output) {
      if (item.type === "asset") {
        for (const path of item.originalFileNames) paths.add(resolve(root, path));
        continue;
      }
      for (const [path, module] of Object.entries(item.modules)) {
        if (module.renderedLength) paths.add(path);
        if (path.endsWith(".css")) css.add(path);
      }
    }
  }

  // Tailwind resolves CSS imports before Rolldown can record them as modules.
  const { compile } = createRequire(import.meta.resolve("@tailwindcss/vite"))("@tailwindcss/node");
  for (const path of css) {
    paths.add(path);
    await compile(read(path), { base: dirname(path), onDependency: (dependency) => paths.add(dependency) });
  }

  const installed = new Map();
  for (const path of paths) {
    const location = npmModuleLocation(root, modules, path);
    const match = /^((?:.*\/)?node_modules\/(?:@[^/]+\/)?[^/]+)/.exec(location);
    if (!match || location.startsWith("../")) continue;
    const key = match[1];
    if (installed.has(key)) continue;
    const folder = resolve(root, key);
    const { name, version, license } = json(resolve(folder, "package.json"));
    if (packages[key]?.version !== version) throw new Error(`npm ${name}@${version} differs from package-lock.json`);
    installed.set(key, { name, version, license, folder });
  }
  return [...installed.values()];
}

export function npmModuleLocation(projectRoot, modules, path) {
  const physicalPath = path.replace(/^\0/, "");
  const modulePath = relative(modules, physicalPath).replaceAll("\\", "/");
  if (modulePath && modulePath !== ".." && !modulePath.startsWith("../") && !isAbsolute(modulePath)) {
    return `node_modules/${modulePath}`;
  }
  return relative(projectRoot, physicalPath).replaceAll("\\", "/");
}

/** Package names from `cargo tree`, which colors its "(*)" marks when CARGO_TERM_COLOR=always (as in CI). */
export function linkedCrates(tree) {
  return new Set(
    stripVTControlCharacters(tree)
      .trim()
      .split(/\r?\n/)
      .slice(1)
      .map((line) => line.replace(/ \(\*\)$/, "")),
  );
}

function rustPackages() {
  const args = [
    "--locked",
    "--offline",
    "--manifest-path",
    "src-tauri/Cargo.toml",
    "--features",
    "tauri/custom-protocol",
  ];
  const cargo = (...cmd) =>
    execFileSync("cargo", [...cmd, ...args], { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
  const { packages } = JSON.parse(cargo("metadata", "--format-version", "1", "--filter-platform", target));
  const linked = linkedCrates(
    cargo("tree", "--target", target, "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"),
  );
  const crates = packages.map((pkg) => ({ ...pkg, folder: dirname(pkg.manifest_path) }));
  const runtime = crates.filter(({ name, version }) => linked.delete(`${name} v${version}`));
  if (linked.size) throw new Error(`Unresolved Windows dependencies: ${[...linked].join(", ")}`);
  return { runtime, crates };
}

const noticeName = /^(licen[sc]e|copying|copyright|notice|unlicense|ofl)(?:$|[._-])/i;
const noticeFiles = (folder) =>
  readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && noticeName.test(entry.name) && !entry.name.endsWith(".spdx"))
    .map(({ name }) => resolve(folder, name));

export function noticeTexts(pkg, crates = []) {
  const files = noticeFiles(pkg.folder);
  const licenses = resolve(pkg.folder, "LICENSES");
  if (existsSync(licenses)) {
    for (const entry of readdirSync(licenses, { withFileTypes: true })) {
      if (entry.isFile()) files.push(resolve(licenses, entry.name));
    }
  }
  if (pkg.license_file) files.push(resolve(pkg.folder, pkg.license_file));

  // These crates omit the shared license from their crate archives.
  const shared = {
    "alloc-stdlib@0.3.0": ["alloc-no-stdlib", "3.0.0"],
    "rust-i18n-support@3.1.5": ["rust-i18n", "3.1.5"],
  }[`${pkg.name}@${pkg.version}`];
  if (!files.length && shared) {
    const sibling = crates.find(({ name, version }) => name === shared[0] && version === shared[1]);
    if (sibling?.repository === pkg.repository && sibling.license === pkg.license) {
      files.push(resolve(sibling.folder, "LICENSE"));
    }
  }

  if (!files.length && ["@tauri-apps/plugin-process", "@tauri-apps/plugin-updater"].includes(pkg.name)) {
    const sibling = crates.find(
      ({ name, version }) => name === `tauri-${pkg.name.split("/")[1]}` && version === pkg.version,
    );
    if (
      sibling?.repository === "https://github.com/tauri-apps/plugins-workspace" &&
      pkg.license === "MIT OR Apache-2.0"
    ) {
      files.push(resolve(sibling.folder, "LICENSE_MIT"), resolve(sibling.folder, "LICENSE_APACHE-2.0"));
    }
  }

  const texts = [...new Set(files.sort().map(read).filter(Boolean))];
  if (!texts.length && pkg.name === "ogl" && pkg.license === "Unlicense") {
    const unlicense = read(resolve(pkg.folder, "README.md")).match(
      /^## Unlicense\n([\s\S]*?)(?=^## |$(?![\s\S]))/m,
    )?.[1];
    if (unlicense?.includes("This is free and unencumbered software")) texts.push(unlicense.trim());
  }
  // The 0.39.1 webview2-rs archives declare MIT but omit the license file.
  // Carry the declared terms and repository attribution for these exact crates.
  if (
    !texts.length &&
    ["webview2-com", "webview2-com-sys"].includes(pkg.name) &&
    pkg.version === "0.39.1" &&
    pkg.license === "MIT" &&
    pkg.repository === "https://github.com/wravery/webview2-rs"
  ) {
    const template = noticeTexts(crates.find(({ name }) => name === "rust-i18n"));
    const terms = template[0].slice(template[0].indexOf("Permission is hereby granted"));
    const commit = json(resolve(pkg.folder, ".cargo_vcs_info.json")).git.sha1;
    texts.push(`MIT License — webview2-rs contributors\nUpstream: ${pkg.repository}/tree/${commit}\n\n${terms}`);
  }
  if (!pkg.license || !texts.length) throw new Error(`No license notice for ${pkg.name}@${pkg.version}`);
  if (pkg.name === "webview2-com-sys") {
    if (pkg.version !== "0.39.1") throw new Error("Review the WebView2 SDK loader license for this crate version");
    texts.push(webview2LoaderNotice);
  }
  return texts;
}

async function main() {
  const { runtime, crates } = rustPackages();
  const sections = [
    ["npm", await frontendPackages()],
    ["Rust (Windows x64)", runtime],
  ];
  const notices = new Map();
  const index = sections.map(([title, packages]) => {
    const lines = packages
      .sort((a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version, "en"))
      .map((pkg) => {
        const references = noticeTexts(pkg, crates).map((notice) => {
          if (!notices.has(notice)) notices.set(notice, notices.size + 1);
          return notices.get(notice);
        });
        return `${pkg.name} ${pkg.version} | ${pkg.license} | notices ${references.join(", ")}`;
      });
    return `${title}\n${lines.join("\n")}`;
  });

  const output =
    [
      "FreeBoost third-party notices / Avisos de terceiros",
      "CS2 preview images belong to Valve and are outside FreeBoost’s GPL-3.0-only license.\n" +
        "As imagens da prévia do CS2 pertencem à Valve e não estão sob a licença GPL-3.0-only do FreeBoost.\n" +
        "https://github.com/PedroNeto05/freeboost/blob/main/docs/cs2-preview-art.md",
      ...index,
      ...[...notices].map(([notice, id]) => `===== Notice ${id} =====\n\n${notice}`),
    ].join("\n\n") + "\n";
  if (process.argv.includes("--write")) writeFileSync(noticeFile, output);
  else if (!existsSync(noticeFile) || readFileSync(noticeFile, "utf8") !== output) {
    throw new Error("THIRD-PARTY-NOTICES.txt is stale. Run npm run notices:generate and review the diff.");
  }
  console.log(
    `Verified notices for ${sections.map(([title, packages]) => `${packages.length} ${title}`).join(" and ")}.`,
  );
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
