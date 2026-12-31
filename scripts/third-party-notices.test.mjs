import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { linkedCrates, noticeTexts, npmModuleLocation } from "./third-party-notices.mjs";

test("dependency paths resolved through a worktree junction still map to package-lock keys", () => {
  const worktree = resolve("checkout", ".claude", "worktrees", "installer");
  const modules = resolve("checkout", "node_modules");
  assert.equal(
    npmModuleLocation(worktree, modules, `\0${resolve(modules, "@scope", "pkg", "index.js")}`),
    "node_modules/@scope/pkg/index.js",
  );
  assert.equal(npmModuleLocation(worktree, modules, resolve(worktree, "src", "main.tsx")), "src/main.tsx");
});

// Regression: CI sets CARGO_TERM_COLOR=always, and the colored "(*)" of repeated crates broke the check there.
test("repeated crates are recognized in colored cargo output", () => {
  const tree =
    "freeboost v0.1.0\nserde v1.0.230\nserde v1.0.230 \u001b[33m\u001b[2m(*)\u001b[39m\u001b[22m\nurl v2.5.9 (*)\n";
  assert.deepEqual([...linkedCrates(tree)], ["serde v1.0.230", "url v2.5.9"]);
});

test("shipped packages require license text even with a declared license", () => {
  assert.throws(
    () => noticeTexts({ name: "missing", version: "1.0.0", license: "MIT", folder: import.meta.dirname }),
    /No license notice for missing@1.0.0/,
  );
  const folder = new URL("../node_modules/@fontsource-variable/geist/", import.meta.url);
  const geist = JSON.parse(readFileSync(new URL("package.json", folder), "utf8"));
  assert.equal(geist.license, "OFL-1.1");
  assert.match(noticeTexts({ ...geist, folder: fileURLToPath(folder) }).join("\n"), /SIL OPEN FONT LICENSE/);
});

test("the installer ships the app license and the full Microsoft loader notice", () => {
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const { resources } = config.bundle;
  assert.equal(resources["../LICENSE"], "LICENSE");
  assert.equal(resources["../THIRD-PARTY-NOTICES.txt"], "THIRD-PARTY-NOTICES.txt");

  // Use an existing license directory to cover the case where the bindings have their own license file.
  const folder = fileURLToPath(new URL("../node_modules/@fontsource-variable/geist/", import.meta.url));
  const loader = noticeTexts({ name: "webview2-com-sys", version: "0.39.1", license: "MIT", folder }).at(-1);
  assert.match(loader, /Microsoft.Web.WebView2 1\.0\.3800\.47.*WebView2LoaderStatic\.lib/);
  assert.match(
    loader,
    /Copyright \(C\) Microsoft Corporation[\s\S]*Redistributions in binary form[\s\S]*endorse or promote/,
  );
  assert.match(loader, /THIS SOFTWARE IS PROVIDED[\s\S]*EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE\.$/);
  const shipped = readFileSync(new URL("../THIRD-PARTY-NOTICES.txt", import.meta.url), "utf8");
  assert.ok(shipped.includes(loader));
});
