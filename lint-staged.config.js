// Rodado pelo hook pre-commit do husky. Os ignores (src/components/ui, hooks do shadcn...) vêm do
// .oxlintrc.json / .oxfmtrc.json; --no-error-on-unmatched-pattern evita falhar quando só há arquivos ignorados.
/** @type {import("lint-staged").Configuration} */
export default {
  "*.{ts,tsx,js,mjs,cjs}": ["oxlint --no-error-on-unmatched-pattern", "oxfmt --no-error-on-unmatched-pattern"],
  "*.{css,json,jsonc,md,yml,yaml,html,toml}": "oxfmt --no-error-on-unmatched-pattern",
  // Traduções do front e CHANGELOG bilíngue (o script confere tudo de uma vez; a função ignora a lista).
  "{src/locales/**/*.json,CHANGELOG.md}": () => "node scripts/check-i18n.mjs",
  // rustfmt confere o crate inteiro (a função ignora a lista de arquivos).
  "*.rs": () => "cargo fmt --manifest-path src-tauri/Cargo.toml --check",
};
