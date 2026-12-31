//! Idioma dos textos do backend (rust-i18n). Convenções completas em `docs/i18n.md`.
//!
//! - As traduções ficam em `src-tauri/locales/<área>.yml` (formato `_version: 2`: cada chave com o texto
//!   em `en` e `pt-BR` lado a lado) e são embutidas no binário pelo `i18n!` do `lib.rs`.
//! - `t!("area.chave", nome = valor)` usa o idioma **do momento da chamada** (global do processo). O
//!   frontend chama `set_locale` no boot, antes do `prefetchAll`, e a cada troca de idioma; por isso
//!   nunca guarde em disco/estado um texto já traduzido: guarde o código e traduza na hora de mostrar.
//! - Sem `set_locale` (testes, threads do `setup` antes do frontend abrir) o idioma é `en`.

use rust_i18n::t;

use crate::error::{AppError, AppResult};

/// Idiomas que o app entende (iguais aos do frontend, `src/lib/i18n.ts`).
pub const SUPPORTED_LOCALES: [&str; 2] = ["en", "pt-BR"];

/// Troca o idioma dos textos que o backend gera daqui para frente.
#[tauri::command]
pub fn set_locale(locale: String) -> AppResult<()> {
    if !SUPPORTED_LOCALES.contains(&locale.as_str()) {
        return Err(AppError::Msg(
            t!("common.errors.unsupportedLocale", locale = locale).into_owned(),
        ));
    }
    rust_i18n::set_locale(&locale);
    Ok(())
}

/// Chave de plural no mesmo esquema do i18next: `<base>_zero` (só se existir e `count == 0`),
/// `<base>_one` (`count == 1`) ou `<base>_other`.
///
/// ```ignore
/// t!(plural_key("cleanup.filesRemoved", n), count = n)
/// ```
pub fn plural_key(base: &str, count: u64) -> String {
    if count == 0 {
        let zero = format!("{base}_zero");
        if crate::_rust_i18n_try_translate(&rust_i18n::locale(), &zero).is_some() {
            return zero;
        }
    }
    format!("{base}_{}", if count == 1 { "one" } else { "other" })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use regex::Regex;

    use super::*;

    /// Lê cada `locales/<área>.yml` com o mesmo parser do `i18n!` e devolve `área -> idioma -> chave -> texto`.
    fn load_areas() -> BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let mut areas = BTreeMap::new();
        for entry in std::fs::read_dir(&dir).expect("src-tauri/locales") {
            let path = entry.unwrap().path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            assert!(
                ext == "yml",
                "{}: use só arquivos .yml em src-tauri/locales",
                path.display()
            );
            let area = path.file_stem().unwrap().to_string_lossy().into_owned();
            let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
            let data = rust_i18n_support::load_locales(&dir.to_string_lossy(), |p| {
                Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy() != file_name)
                    .unwrap_or(true)
            });
            areas.insert(area, data);
        }
        areas
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = Regex::new(r"%\{(\w+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn every_key_exists_in_both_languages() {
        let areas = load_areas();
        assert!(areas.contains_key("common"), "falta src-tauri/locales/common.yml");
        for (area, locales) in &areas {
            let found: BTreeSet<&str> = locales.keys().map(String::as_str).collect();
            let expected: BTreeSet<&str> = SUPPORTED_LOCALES.into_iter().collect();
            assert_eq!(
                found, expected,
                "{area}.yml: idiomas encontrados {found:?}. Use `_version: 2` e, em cada chave, só `en:` e `pt-BR:`."
            );
            let en = &locales["en"];
            let pt = &locales["pt-BR"];
            let en_keys: BTreeSet<&String> = en.keys().collect();
            let pt_keys: BTreeSet<&String> = pt.keys().collect();
            assert_eq!(
                en_keys.symmetric_difference(&pt_keys).collect::<Vec<_>>(),
                Vec::<&&String>::new(),
                "{area}.yml: chaves que existem em um idioma só"
            );
            for (key, en_text) in en {
                assert!(
                    key.starts_with(&format!("{area}.")),
                    "{area}.yml: a chave `{key}` tem que começar com `{area}.`"
                );
                let pt_text = &pt[key];
                assert!(
                    !en_text.trim().is_empty() && !pt_text.trim().is_empty(),
                    "{area}.yml: `{key}` está vazia"
                );
                assert_eq!(
                    placeholders(en_text),
                    placeholders(pt_text),
                    "{area}.yml: `{key}` tem variáveis %{{...}} diferentes em en e pt-BR"
                );
            }
        }
    }

    #[test]
    fn embedded_locales_match() {
        assert_eq!(crate::_rust_i18n_available_locales(), vec!["en", "pt-BR"]);
    }

    #[test]
    fn translates_with_explicit_locale() {
        // Nunca chame rust_i18n::set_locale em teste: é global e os testes rodam em paralelo.
        assert_eq!(t!("common.errors.cancelled", locale = "en"), "Operation cancelled");
        assert_eq!(t!("common.errors.cancelled", locale = "pt-BR"), "Operação cancelada");
        assert_eq!(
            t!("common.errors.notFound", locale = "pt-BR", what = "x"),
            "Não encontrado: x"
        );
        // Idioma desconhecido cai no inglês.
        assert_eq!(t!("common.errors.cancelled", locale = "fr"), "Operation cancelled");
    }

    #[test]
    fn rejects_unknown_locale() {
        assert!(set_locale("fr".into()).is_err());
    }

    #[test]
    fn plural_keys() {
        assert_eq!(plural_key("x.files", 1), "x.files_one");
        assert_eq!(plural_key("x.files", 2), "x.files_other");
        // Sem `_zero` traduzido, zero usa `_other`.
        assert_eq!(plural_key("x.files", 0), "x.files_other");
    }
}
