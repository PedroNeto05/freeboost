// Checks the frontend translations (src/locales) and the bilingual CHANGELOG.md. Node only, no deps.
// Run with `npm run i18n:check` (CI, pre-commit when locales/CHANGELOG change). The backend YAML files
// (src-tauri/locales) are checked by the Rust test `i18n::tests::every_key_exists_in_both_languages`.
//
// Rules (see docs/i18n.md):
// - exactly the languages `en` and `pt-BR`, with the same namespace files;
// - the same keys in both (plural forms `_zero/_one/_other/...` count as one key; a plural key must have
//   at least `_one` and `_other` in each language);
// - non-empty string values only;
// - the same `{{variables}}` and `<tags>` (for <Trans>) in both languages;
// - every `## [version]` section of CHANGELOG.md has `<!-- lang:en -->` and `<!-- lang:pt-BR -->`.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { LANGUAGE_MARKER } from "./changelog-languages.mjs";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const LOCALES_DIR = join(ROOT, "src", "locales");
const LANGUAGES = ["en", "pt-BR"];
const PLURAL_SUFFIX = /_(zero|one|two|few|many|other)$/;

const errors = [];
const fail = (msg) => errors.push(msg);

/** { "a.b.c": "text" } from nested JSON; non-string leaves are reported. */
function flatten(obj, file, prefix = "", out = {}) {
  for (const [key, value] of Object.entries(obj)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (value !== null && typeof value === "object" && !Array.isArray(value)) {
      flatten(value, file, path, out);
    } else if (typeof value !== "string") {
      fail(`${file}: "${path}" must be a string`);
    } else if (!value.trim()) {
      fail(`${file}: "${path}" is empty`);
    } else {
      out[path] = value;
    }
  }
  return out;
}

const vars = (text) => [...text.matchAll(/\{\{\s*-?\s*([\w.]+)(?:\s*,[^}]*)?\s*\}\}/g)].map((m) => m[1]);
const tags = (text) => [...text.matchAll(/<\/?([\w-]+)\s*\/?>/g)].map((m) => m[1]);
const sameSet = (a, b) => {
  const sa = new Set(a);
  const sb = new Set(b);
  return sa.size === sb.size && [...sa].every((x) => sb.has(x));
};

/** base key -> { forms: Set<suffix|"">, texts: string[] } */
function group(flat) {
  const groups = new Map();
  for (const [key, text] of Object.entries(flat)) {
    const match = PLURAL_SUFFIX.exec(key);
    const base = match ? key.slice(0, match.index) : key;
    const entry = groups.get(base) ?? { forms: new Set(), texts: [] };
    entry.forms.add(match ? match[1] : "");
    entry.texts.push(text);
    groups.set(base, entry);
  }
  return groups;
}

function checkLocales() {
  const found = existsSync(LOCALES_DIR) ? readdirSync(LOCALES_DIR).sort() : [];
  if (!sameSet(found, LANGUAGES)) fail(`src/locales must contain exactly ${LANGUAGES.join(", ")} (found: ${found})`);

  const namespaces = (lang) =>
    existsSync(join(LOCALES_DIR, lang)) ? readdirSync(join(LOCALES_DIR, lang)).filter((f) => f.endsWith(".json")) : [];
  const all = [...new Set(LANGUAGES.flatMap(namespaces))].sort();

  for (const file of all) {
    const data = {};
    for (const lang of LANGUAGES) {
      const path = join(LOCALES_DIR, lang, file);
      const rel = `src/locales/${lang}/${file}`;
      if (!existsSync(path)) {
        fail(`${rel} is missing`);
        continue;
      }
      try {
        data[lang] = group(flatten(JSON.parse(readFileSync(path, "utf8")), rel));
      } catch (error) {
        fail(`${rel}: invalid JSON (${error.message})`);
      }
    }
    const [en, pt] = LANGUAGES.map((lang) => data[lang]);
    if (!en || !pt) continue;

    for (const [base, a] of en) {
      const b = pt.get(base);
      if (!b) {
        fail(`${file}: "${base}" exists in en but not in pt-BR`);
        continue;
      }
      const plural = a.forms.size > 1 || !a.forms.has("") || b.forms.size > 1 || !b.forms.has("");
      if (plural) {
        for (const [lang, g] of [
          ["en", a],
          ["pt-BR", b],
        ]) {
          if (!g.forms.has("one") || !g.forms.has("other")) {
            fail(`${file}: plural "${base}" needs at least "${base}_one" and "${base}_other" in ${lang}`);
          }
        }
      }
      const varsA = a.texts.flatMap(vars).filter((v) => v !== "count");
      const varsB = b.texts.flatMap(vars).filter((v) => v !== "count");
      if (!sameSet(varsA, varsB)) {
        fail(
          `${file}: "${base}" has different {{variables}} (en: ${[...new Set(varsA)]}, pt-BR: ${[...new Set(varsB)]})`,
        );
      }
      if (!sameSet(a.texts.flatMap(tags), b.texts.flatMap(tags))) {
        fail(`${file}: "${base}" has different <tags> in en and pt-BR`);
      }
    }
    for (const base of pt.keys()) {
      if (!en.has(base)) fail(`${file}: "${base}" exists in pt-BR but not in en`);
    }
  }
}

function checkChangelog() {
  const path = join(ROOT, "CHANGELOG.md");
  if (!existsSync(path)) return;
  const text = readFileSync(path, "utf8").replace(/\r\n/g, "\n");
  const sections = text.split(/^## /m).slice(1);
  for (const section of sections) {
    const title = section.split("\n", 1)[0];
    if (!title.startsWith("[")) continue;
    const marked = [...section.matchAll(LANGUAGE_MARKER)].map((match) => match[1]);
    for (const lang of LANGUAGES) {
      if (!marked.includes(lang)) fail(`CHANGELOG.md: "## ${title}" is missing the "<!-- lang:${lang} -->" half`);
    }
  }
}

checkLocales();
checkChangelog();

if (errors.length) {
  console.error(`i18n check failed (${errors.length}):\n- ${errors.join("\n- ")}`);
  process.exit(1);
}
console.log("i18n check ok");
