import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import {
  appendFileSync,
  closeSync,
  mkdtempSync,
  openSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LANGUAGE_MARKER } from "./changelog-languages.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const read = (path) => readFileSync(resolve(root, path), "utf8");
const normalized = (text = "") => text.replaceAll("\r\n", "\n").trim();
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
const gh = (...args) => execFileSync("gh", ["api", "--hostname", "github.com", ...args], { encoding: "utf8" });

export function checkTag(ref, version) {
  assert.equal(ref, `refs/tags/v${version}`, `Run from the existing v${version} tag`);
}

function decodeMinisign(value, label) {
  const decoded = Buffer.from(value, "base64");
  assert.ok(decoded.length > 0 && decoded.toString("base64") === value, `Invalid base64 ${label}`);
  return decoded.toString("utf8");
}

export function checkConfig(config, version, repo) {
  const bundleVersion = config.version === "../package.json" ? version : config.version;
  assert.equal(bundleVersion, version, "Tauri version must match package.json");
  assert.equal(config.productName, "FreeBoost");
  assert.deepEqual(config.bundle.targets, ["nsis"]);
  assert.equal(config.bundle.createUpdaterArtifacts, true);
  const { endpoints, pubkey, requireSignedVersion } = config.plugins.updater;
  assert.deepEqual(endpoints, [`https://github.com/${repo}/releases/latest/download/latest.json`]);
  assert.equal(requireSignedVersion, true, "The updater must require a signed version");
  const key = decodeMinisign(pubkey ?? "", "updater public key");
  assert.match(key, /^untrusted comment: minisign public key:/i);
  return key;
}

export function checkSignedVersion(signature, version) {
  const comment = decodeMinisign(signature, "installer signature").split(/\r?\n/)[2];
  assert.match(comment ?? "", /^trusted comment: /, "Missing trusted signature comment");
  const signed = comment
    .slice("trusted comment: ".length)
    .split("\t")
    .find((field) => field.startsWith("version:"));
  assert.equal(signed, `version:${version}`, "Installer signature must bind the release version");
}

export function checkLanguages(notes) {
  const markers = [...notes.matchAll(LANGUAGE_MARKER)];
  assert.deepEqual(
    markers.map((marker) => marker[1]),
    ["en", "pt-BR"],
    "Expected English and Portuguese notes",
  );
  for (const [index, marker] of markers.entries()) {
    assert.ok(
      notes.slice(marker.index + marker[0].length, markers[index + 1]?.index).trim(),
      `Empty ${marker[1]} notes`,
    );
  }
}

export function versionNotes(changelog, version) {
  const sections = changelog
    .replaceAll("\r\n", "\n")
    .split(/^## \[/m)
    .slice(1);
  const section = sections.find((part) => part.startsWith(`${version}]`));
  assert.ok(section, `No CHANGELOG.md section for ${version}`);
  const notes = normalized(section.slice(section.indexOf("\n") + 1));
  checkLanguages(notes);
  return notes;
}

function releaseBody(notes) {
  const headings = { en: "### English", "pt-BR": "### Português (Brasil)" };
  return (
    notes.replace(LANGUAGE_MARKER, (_, language) => headings[language]) +
    "\n\n---\n\nDownload the `FreeBoost_*_x64-setup.exe` installer below. If you already use FreeBoost, the app offers the update when it opens." +
    "\n\nBaixe o instalador `FreeBoost_*_x64-setup.exe` abaixo. Quem já usa o FreeBoost recebe o aviso de atualização ao abrir o app."
  );
}

export function draftAssets(draft, version) {
  assert.equal(draft.draft, true, "The release must be a draft");
  assert.equal(draft.prerelease, false, "The release must be marked stable");
  assert.equal(draft.tag_name, `v${version}`, "The draft tag must match the app version");
  const installer = `FreeBoost_${version}_x64-setup.exe`;
  return Object.fromEntries(
    Object.entries({ installer, signature: `${installer}.sig`, latest: "latest.json" }).map(([key, name]) => {
      const asset = draft.assets.find((entry) => entry.name === name);
      assert.ok(asset?.state === "uploaded" && asset.size > 0, `Missing or empty release asset: ${name}`);
      return [key, asset];
    }),
  );
}

// GitHub drops the tag of a draft when an edit leaves it out.
export function draftEdit(version, body) {
  return ["--method", "PATCH", "-f", `tag_name=v${version}`, "-f", `body=${body}`];
}

export function checkUpdater(latest, signature, installer, version, repo, notes) {
  assert.equal(latest.version, version, "latest.json version must match the app version");
  // Tauri prefers the installer-specific key and falls back to the generic one.
  const windows = ["windows-x86_64-nsis", "windows-x86_64"]
    .filter((key) => Object.hasOwn(latest.platforms ?? {}, key))
    .map((key) => latest.platforms[key]);
  assert.ok(windows.length, "latest.json is missing the Windows x64 update");
  assert.ok(signature.trim(), "Empty installer signature");
  for (const entry of windows) {
    const publicUrl = `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(installer.name)}`;
    // tauri-action v1 uses the asset API. The updater requests application/octet-stream.
    const assetUrl = `https://api.github.com/repos/${repo}/releases/assets/${installer.id}`;
    assert.ok(
      entry?.url === publicUrl || (Number.isSafeInteger(installer.id) && entry?.url === assetUrl),
      "latest.json must point to this draft's NSIS installer",
    );
    assert.equal(entry.signature, signature.trim(), "latest.json signature must match the installer .sig");
  }
  checkLanguages(normalized(latest.notes));
  assert.equal(normalized(latest.notes), notes, "latest.json notes must match CHANGELOG.md");
}

function main() {
  const { version } = JSON.parse(read("package.json"));
  const notes = versionNotes(read("CHANGELOG.md"), version);
  const { GITHUB_REPOSITORY: repo } = process.env;
  assert.match(repo ?? "", /^[\w.-]+\/[\w.-]+$/, "Missing repository");
  const publicKey = checkConfig(JSON.parse(read("src-tauri/tauri.conf.json")), version, repo);
  if (process.argv[2] === "prepare") {
    const cargoVersion = read("src-tauri/Cargo.toml").match(/^\[package\][^[]*?^version\s*=\s*"([^"]+)"/m)?.[1];
    const { GITHUB_REF: ref, GITHUB_OUTPUT: output } = process.env;
    checkTag(ref, version);
    assert.equal(cargoVersion, version, "Cargo.toml version must match package.json");
    const lockedCargoVersion = read("src-tauri/Cargo.lock").match(
      /^\[\[package\]\]\r?\nname = "freeboost"\r?\nversion = "([^"]+)"/m,
    )?.[1];
    assert.equal(lockedCargoVersion, version, "Cargo.lock version must match package.json");
    const lock = JSON.parse(read("package-lock.json"));
    assert.equal(lock.version, version, "package-lock.json version must match package.json");
    assert.equal(lock.packages[""].version, version, "package-lock.json root version must match package.json");
    assert.equal(
      git("rev-parse", "--verify", `${ref}^{commit}`),
      git("rev-parse", "HEAD"),
      "Checkout must match the tag",
    );
    const delimiter = `NOTES_${randomUUID()}`;
    appendFileSync(output, `tag=v${version}\nnotes<<${delimiter}\n${notes}\n${delimiter}\n`);
    return;
  }

  assert.equal(process.argv[2], "verify", "Expected prepare or verify");
  const { RELEASE_ID: id } = process.env;
  assert.match(id ?? "", /^\d+$/, "Missing release ID");
  const endpoint = `repos/${repo}/releases/${id}`;
  const { installer, signature, latest } = draftAssets(JSON.parse(gh(endpoint)), version);
  const assetArgs = (asset) => [`repos/${repo}/releases/assets/${asset.id}`, "-H", "Accept: application/octet-stream"];
  const signatureText = gh(...assetArgs(signature)).trim();
  checkUpdater(JSON.parse(gh(...assetArgs(latest))), signatureText, installer, version, repo, notes);

  const dir = mkdtempSync(join(tmpdir(), "freeboost-release-"));
  try {
    const binary = join(dir, installer.name);
    const sig = join(dir, "installer.minisig");
    const key = join(dir, "updater.pub");
    const fd = openSync(binary, "w");
    try {
      execFileSync("gh", ["api", "--hostname", "github.com", ...assetArgs(installer)], {
        stdio: ["ignore", fd, "inherit"],
      });
    } finally {
      closeSync(fd);
    }
    assert.equal(statSync(binary).size, installer.size, "Downloaded installer size differs from the uploaded asset");
    writeFileSync(sig, decodeMinisign(signatureText, "installer signature"));
    writeFileSync(key, publicKey);
    execFileSync("minisign", ["-Vm", binary, "-x", sig, "-p", key], { stdio: "inherit" });
    checkSignedVersion(signatureText, version);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }

  const body = releaseBody(notes);
  const updated = JSON.parse(gh(endpoint, ...draftEdit(version, body)));
  assert.equal(updated.tag_name, `v${version}`, "The draft must keep its tag");
  assert.equal(updated.draft, true, "The release must stay a draft");
  assert.equal(normalized(updated.body), body, "GitHub draft body must contain the two language sections");
  console.log(`Verified draft v${version} and its three release assets.`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
