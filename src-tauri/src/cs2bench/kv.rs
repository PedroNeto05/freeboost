//! Edição linha a linha de arquivos KeyValues do CS2 (`cs2_video.txt`, `cs2_machine_convars.vcfg`).
//!
//! Nunca reescreve o arquivo inteiro: troca só o valor das linhas `"chave"  "valor"` pedidas,
//! preservando ordem, tabs, quebras de linha e chaves desconhecidas. O `keyvalues-parser` é usado só
//! para validar (ele renderiza com `BTreeMap` e perderia a ordem).

use rust_i18n::t;

use crate::error::{AppError, AppResult};
use crate::safety::kv_line_key;

/// O texto é KeyValues válido (literal: barras invertidas não são escape).
pub fn validate(text: &str) -> AppResult<()> {
    keyvalues_parser::Parser::new()
        .literal_special_chars(true)
        .parse(text)
        .map(|_| ())
        .map_err(|e| AppError::Msg(t!("cs2bench.invalidFormat", error = e).into_owned()))
}

/// Troca o valor de `key` ou insere no bloco `"convars"` (no único bloco dos arquivos antigos).
pub fn set_or_insert(text: &str, key: &str, value: &str) -> String {
    if get_value(text, key).is_some() {
        return set_values(text, &[(key, value)], false);
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if let Some(open) = lines
        .windows(2)
        .position(|pair| pair[0].trim().eq_ignore_ascii_case("\"convars\"") && pair[1].trim() == "{")
        .map(|name| name + 1)
    {
        let mut depth = 1;
        for close in open + 1..lines.len() {
            match lines[close].trim() {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let brace = &lines[close];
                let indent = &brace[..brace.len() - brace.trim_start().len()];
                let cr = if brace.ends_with('\r') { "\r" } else { "" };
                lines.insert(close, format!("{indent}\t\"{key}\"\t\t\"{value}\"{cr}"));
                return lines.join("\n");
            }
        }
    }
    let Some(last) = lines.iter().rposition(|l| kv_line_key(l).is_some()) else {
        return set_values(text, &[(key, value)], true);
    };
    let template = &lines[last];
    let indent = template[..template.len() - template.trim_start().len()].to_string();
    let cr = if template.ends_with('\r') { "\r" } else { "" };
    lines.insert(last + 1, format!("{indent}\"{key}\"\t\t\"{value}\"{cr}"));
    lines.join("\n")
}

/// Valor da primeira linha com a chave `key` (sem diferenciar maiúsculas).
pub fn get_value(text: &str, key: &str) -> Option<String> {
    values(text, key).next().map(str::to_owned)
}

pub fn values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    text.split('\n').filter_map(move |line| {
        if !kv_line_key(line)?.eq_ignore_ascii_case(key) {
            return None;
        }
        let (_, start, end) = value_span(line)?;
        Some(&line[start..end])
    })
}

/// Desfaz só os valores que ainda correspondem à gravação. Duplicatas com valores antigos
/// diferentes não podem ser desfeitas com segurança após uma regravação do arquivo.
pub fn undo_values(current: &str, before: &str, written: &str, keys: &[&str]) -> Option<String> {
    let mut restored = current.to_owned();
    for &key in keys {
        if values(before, key).eq(values(written, key)) {
            continue;
        }
        let value_written = values(written, key).next()?;
        if !values(current, key).any(|value| value == value_written) {
            continue;
        }
        let mut originals = values(before, key);
        let original = originals.next();
        if originals.any(|value| Some(value) != original) {
            return None;
        }
        restored = restored
            .split('\n')
            .filter_map(|line| {
                if kv_line_key(line).is_some_and(|k| k.eq_ignore_ascii_case(key))
                    && let Some((_, start, end)) = value_span(line)
                    && line[start..end] == *value_written
                {
                    let mut line = line.to_owned();
                    line.replace_range(start..end, original?);
                    return Some(line);
                }
                Some(line.to_owned())
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    Some(restored)
}

/// (fim da chave, início do valor, fim do valor) em bytes.
fn value_span(line: &str) -> Option<(usize, usize, usize)> {
    let key_open = line.find('"')?;
    let key_close = key_open + 1 + line[key_open + 1..].find('"')?;
    let value_open = key_close + 1 + line[key_close + 1..].find('"')?;
    let value_close = value_open + 1 + line[value_open + 1..].find('"')?;
    Some((key_close, value_open + 1, value_close))
}

/// Troca o valor de cada chave em todas as linhas onde ela aparece. Chaves que não existem são
/// inseridas antes do `}` final quando `insert_missing` (com a mesma indentação e quebra de linha
/// da linha anterior); senão ficam de fora.
pub fn set_values(text: &str, edits: &[(&str, &str)], insert_missing: bool) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut seen = vec![false; edits.len()];
    for line in &mut lines {
        let Some(key) = kv_line_key(line) else { continue };
        let Some(i) = edits.iter().position(|(k, _)| k.eq_ignore_ascii_case(key)) else {
            continue;
        };
        seen[i] = true;
        if let Some((_, start, end)) = value_span(line) {
            line.replace_range(start..end, edits[i].1);
        }
    }
    if insert_missing && let Some(close) = lines.iter().rposition(|l| l.trim() == "}") {
        let template = lines[..close].iter().rev().find(|l| kv_line_key(l).is_some()).cloned();
        let (indent, cr) = match &template {
            Some(t) => (t[..t.len() - t.trim_start().len()].to_string(), t.ends_with('\r')),
            None => ("\t".to_string(), lines[close].ends_with('\r')),
        };
        let new_lines: Vec<String> = edits
            .iter()
            .zip(&seen)
            .filter(|(_, s)| !**s)
            .map(|((k, v), _)| format!("{indent}\"{k}\"\t\t\"{v}\"{}", if cr { "\r" } else { "" }))
            .collect();
        lines.splice(close..close, new_lines);
    }
    lines.join("\n")
}

/// Remove as linhas com a chave `key` (ex.: `fps_max` que não existia antes do benchmark).
pub fn remove_key(text: &str, key: &str) -> String {
    text.split('\n')
        .filter(|l| !kv_line_key(l).is_some_and(|k| k.eq_ignore_ascii_case(key)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::{CS2_MACHINE_CONVARS_KEYS, CS2_VIDEO_KEYS, only_keys_changed};

    const VIDEO: &str = "\"video.cfg\"\n{\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.mat_vsync\"\t\t\"0\"\n\t\"Version\"\t\t\"17\"\n\t\"VendorID\"\t\t\"4318\"\n\t\"setting.msaa_samples\"\t\t\"0\"\n\t\"setting.videocfg_hdr_detail\"\t\t\"-1\"\n}\n";
    const CONVARS: &str = "\"config\"\r\n{\r\n\t\"convars\"\r\n\t{\r\n\t\t\"c_maxpitch\"\t\t\"90\"\r\n\t\t\"fps_max\"\t\t\"0\"\r\n\t\t\"fps_max_ui$2\"\t\t\"60\"\r\n\t}\r\n}\r\n";

    #[test]
    fn reads_values() {
        assert_eq!(get_value(VIDEO, "setting.msaa_samples").as_deref(), Some("0"));
        assert_eq!(get_value(VIDEO, "SETTING.MSAA_SAMPLES").as_deref(), Some("0"));
        assert_eq!(get_value(VIDEO, "VendorID").as_deref(), Some("4318"));
        assert_eq!(get_value(VIDEO, "nao.existe"), None);
        assert_eq!(get_value(CONVARS, "fps_max").as_deref(), Some("0"));
        assert_eq!(get_value(CONVARS, "fps_max_ui$2").as_deref(), Some("60"));
    }

    #[test]
    fn edits_in_place_and_inserts_missing_before_closing_brace() {
        let out = set_values(
            VIDEO,
            &[("setting.msaa_samples", "4"), ("setting.shaderquality", "0")],
            true,
        );
        assert_eq!(get_value(&out, "setting.msaa_samples").as_deref(), Some("4"));
        assert_eq!(get_value(&out, "setting.shaderquality").as_deref(), Some("0"));
        // Ordem preservada: a linha nova entra no fim do bloco, o resto fica igual.
        let lines: Vec<&str> = out.split('\n').collect();
        assert_eq!(lines[lines.len() - 3], "\t\"setting.shaderquality\"\t\t\"0\"");
        assert_eq!(lines[lines.len() - 2], "}");
        assert!(only_keys_changed(VIDEO, &out, CS2_VIDEO_KEYS));
        validate(&out).unwrap();
        // Sem inserir: só troca o que existe.
        let out = set_values(VIDEO, &[("setting.shaderquality", "0")], false);
        assert_eq!(out, VIDEO);
    }

    #[test]
    fn keeps_crlf_and_touches_only_fps_max() {
        let out = set_values(CONVARS, &[("fps_max", "400")], false);
        assert_eq!(out, CONVARS.replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"400\""));
        assert!(only_keys_changed(CONVARS, &out, CS2_MACHINE_CONVARS_KEYS));
        assert_eq!(get_value(&out, "fps_max_ui$2").as_deref(), Some("60"));
        validate(&out).unwrap();
        let removed = remove_key(CONVARS, "fps_max");
        assert_eq!(get_value(&removed, "fps_max"), None);
        assert_eq!(get_value(&removed, "fps_max_ui$2").as_deref(), Some("60"));
        assert!(only_keys_changed(CONVARS, &removed, CS2_MACHINE_CONVARS_KEYS));
        // Inserção com CRLF usa CRLF.
        let ins = set_values("\"a\"\r\n{\r\n\t\"x\"\t\"1\"\r\n}\r\n", &[("y", "2")], true);
        assert_eq!(ins, "\"a\"\r\n{\r\n\t\"x\"\t\"1\"\r\n\t\"y\"\t\t\"2\"\r\n}\r\n");
    }

    #[test]
    fn inserts_a_missing_fps_max_inside_the_convars_block() {
        let without = remove_key(CONVARS, "fps_max");
        let out = set_or_insert(&without, "fps_max", "400");
        assert_eq!(
            out,
            "\"config\"\r\n{\r\n\t\"convars\"\r\n\t{\r\n\t\t\"c_maxpitch\"\t\t\"90\"\r\n\t\t\"fps_max_ui$2\"\t\t\"60\"\r\n\t\t\"fps_max\"\t\t\"400\"\r\n\t}\r\n}\r\n"
        );
        validate(&out).unwrap();
        // Só a linha fps_max muda: a checagem do safety.rs aceita.
        assert!(only_keys_changed(&without, &out, CS2_MACHINE_CONVARS_KEYS));
        // Já existe: só troca o valor.
        let out = set_or_insert(CONVARS, "fps_max", "240");
        assert_eq!(out, CONVARS.replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"240\""));
        // Arquivo sem nenhum par: entra antes do último `}`.
        let empty = "\"config\"\n{\n}\n";
        assert_eq!(
            set_or_insert(empty, "fps_max", "1"),
            "\"config\"\n{\n\t\"fps_max\"\t\t\"1\"\n}\n"
        );
    }

    #[test]
    fn rejects_broken_files() {
        assert!(validate(VIDEO).is_ok());
        assert!(validate(CONVARS).is_ok());
        assert!(validate("\"video.cfg\"\n{\n\t\"a\" \"1\"\n").is_err());
    }
}
