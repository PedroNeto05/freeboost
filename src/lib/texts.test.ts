import { describe, expect, it } from "vitest";

/**
 * Regra do dono: a nota de anti-cheat aparece uma vez no Painel e em Configurações > Sobre, e nenhum texto diz que a
 * prévia é "uma aproximação". Lê todos os arquivos de tradução, então também pega diálogos, erros e estados raros.
 */
const front = import.meta.glob<Record<string, unknown>>("../locales/*/*.json", { eager: true, import: "default" });
const back = import.meta.glob<string>("../../src-tauri/locales/*.yml", {
  eager: true,
  query: "?raw",
  import: "default",
});

function flatten(value: unknown, path: string): [string, string][] {
  if (typeof value === "string") return [[path, value]];
  return Object.entries(value as Record<string, unknown>).flatMap(([key, child]) => flatten(child, `${path}.${key}`));
}

const texts: [string, string][] = [
  ...Object.entries(front).flatMap(([file, content]) =>
    flatten(content, file.replace("../locales/", "").replace(".json", "")),
  ),
  ...Object.entries(back).flatMap(([file, content]) =>
    content
      .split("\n")
      .map((line, index): [string, string] => [`${file}:${index + 1}`, line])
      .filter(([, line]) => !line.trimStart().startsWith("#")),
  ),
];

const APPROXIMATION = /aproximação|palavra final|approximation|last word/i;
const ANTI_CHEAT = /anti-?cheat/i;
const REASSURANCE = /\b(mexe|interfere|altera|toca|tocados|touch(es|ed)?|interferes?|alone)\b/i;
const ALLOWED = ["dashboard.quick.antiCheatNote", "settings.about.anticheatDescription"];

describe("textos do app", () => {
  it("lê as traduções do front e do backend", () => {
    expect(texts.some(([path]) => path === "pt-BR/dashboard.page.title")).toBe(true);
    expect(texts.some(([path]) => path.includes("catalog.yml"))).toBe(true);
  });

  it("não diz que algo é uma aproximação", () => {
    expect(texts.filter(([, text]) => APPROXIMATION.test(text))).toEqual([]);
  });

  it("só tranquiliza sobre anti-cheat no Painel e em Configurações > Sobre", () => {
    const found = texts
      .filter(([, text]) => ANTI_CHEAT.test(text) && REASSURANCE.test(text))
      .map(([path]) => path)
      .sort();

    expect(found).toEqual(["en", "pt-BR"].flatMap((language) => ALLOWED.map((key) => `${language}/${key}`)).sort());
  });
});
