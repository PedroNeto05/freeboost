//! Política do assistente, sem Win32, estado global ou relógio.

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Page {
    pub window: usize,
    pub pid: u32,
    pub title: String,
    pub text: Vec<String>,
    pub buttons: Vec<Button>,
    pub unsupported: bool,
}

impl Page {
    /// Janelas modernas repetem a legenda do controle como texto filho. Ela não é uma pergunta.
    pub fn drop_captions(&mut self) {
        self.text
            .retain(|text| !self.buttons.iter().any(|button| button.label.trim() == text.trim()));
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub page: Page,
    pub progress: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Button {
    pub window: usize,
    pub label: String,
    pub enabled: bool,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Push,
    Check(bool),
    Radio(bool),
    Other,
}

fn label(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            '&' => None,
            'á' | 'à' | 'â' | 'ã' => Some('a'),
            'é' | 'ê' => Some('e'),
            'í' => Some('i'),
            'ó' | 'ô' | 'õ' => Some('o'),
            'ú' => Some('u'),
            'ç' => Some('c'),
            _ => Some(c),
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn words(text: &str, options: &[&str]) -> bool {
    let text = format!(
        " {} ",
        text.replace(|c: char| !c.is_alphanumeric() && !c.is_whitespace(), " ")
    );
    options.iter().any(|term| text.contains(&format!(" {term} ")))
}

const UNINSTALL: &[&str] = &[
    "uninstall",
    "uninstalling",
    "uninstallation",
    "desinstalar",
    "desinstalacao",
    "desinstalando",
];
const REMOVE: &[&str] = &["remove", "delete", "erase", "remover", "apagar", "excluir"];
const DATA_LOSS: &[&str] = &[
    "deleted",
    "removed",
    "erased",
    "lost",
    "apagado",
    "apagados",
    "apagadas",
    "removido",
    "removidos",
    "removidas",
    "excluido",
    "excluidos",
    "excluidas",
    "perdido",
    "perdidos",
    "perdidas",
];
const DATA: &[&str] = &[
    "settings",
    "configuration",
    "preferences",
    "user data",
    "personal data",
    "personal files",
    "skins",
    "configuracoes",
    "preferencias",
    "dados do usuario",
    "dados pessoais",
    "arquivos pessoais",
    "dados",
    "definicoes",
];
const RESTART: &[&str] = &[
    "restart",
    "reboot",
    "reiniciar",
    "reinicie",
    "reinicio",
    "reinicializar",
];
const PC: &[&str] = &["computer", "pc", "system", "windows", "computador", "sistema"];
const EXTERNAL: &[&str] = &[
    "website",
    "web site",
    "survey",
    "feedback",
    "site",
    "pesquisa",
    "questionario",
    "pagina da web",
];
const BLOCKED: &[&str] = &[
    "offer",
    "offers",
    "trial",
    "payment",
    "pay",
    "buy",
    "purchase",
    "subscription",
    "license",
    "licence",
    "agreement",
    "terms",
    "sign in",
    "log in",
    "install now",
    "click install",
    "start installation",
    "oferta",
    "ofertas",
    "pagamento",
    "pagar",
    "comprar",
    "assinatura",
    "licenca",
    "termos",
    "contrato",
    "instalar agora",
    "clique em instalar",
    "iniciar a instalacao",
    "discount",
    "optional software",
    "recommended software",
    "desconto",
    "software adicional",
    "repair",
    "modify",
    "reparar",
    "modificar",
];
const NEGATIVE: &[&str] = &[
    "no",
    "not now",
    "later",
    "no thanks",
    "nao",
    "agora nao",
    "mais tarde",
    "depois",
    "nao obrigado",
];
const RESTART_LATER: &[&str] = &[
    "restart later",
    "reboot later",
    "no, i will restart my computer later",
    "no, i will restart the computer later",
    "reiniciar depois",
    "reiniciar mais tarde",
    "nao, vou reiniciar o computador mais tarde",
    "nao, reiniciarei o computador mais tarde",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prompt {
    Uninstall,
    Data,
    Restart,
}

fn prompt(text: &str) -> Result<Option<Prompt>, ()> {
    let question = text.contains('?')
        || [
            "are you sure",
            "do you want",
            "would you like",
            "tem certeza",
            "voce quer",
            "deseja ",
            "quer ",
        ]
        .iter()
        .any(|start| text.starts_with(start));
    if words(text, RESTART)
        && words(text, PC)
        && !words(text, DATA)
        && !words(text, EXTERNAL)
        && text.matches('?').count() <= 1
    {
        return Ok(Some(Prompt::Restart));
    }
    if words(text, DATA) && (question || words(text, REMOVE) || words(text, DATA_LOSS)) {
        let exact = [
            "do you want to remove ",
            "do you want to delete ",
            "would you like to remove ",
            "delete ",
            "remove ",
            "also remove ",
            "also delete ",
            "deseja apagar ",
            "deseja remover ",
            "quer apagar ",
            "quer remover ",
            "apagar ",
            "apagar tambem ",
            "remover ",
        ];
        let approved = [
            "settings",
            "user data",
            "personal data",
            "settings and data",
            "settings and user data",
            "all settings and data",
            "all user data",
            "all personal data",
            "configuration and user data",
            "as configuracoes",
            "os dados do usuario",
            "configuracoes e dados",
            "as configuracoes e os dados",
            "as configuracoes e os dados do usuario",
            "todos os dados do usuario",
            "todos os dados pessoais",
        ];
        let suffix = text.trim_end_matches(['?', '.', ' ']);
        if exact
            .iter()
            .filter_map(|prefix| suffix.strip_prefix(prefix))
            .any(|tail| approved.contains(&tail))
        {
            return Ok(Some(Prompt::Data));
        }
        return Err(());
    }
    if question {
        let uninstall = [
            "are you sure you want to uninstall ",
            "are you sure you want to completely remove ",
            "do you want to uninstall ",
            "would you like to uninstall ",
            "tem certeza de que deseja desinstalar ",
            "tem certeza que deseja desinstalar ",
            "deseja desinstalar ",
            "quer desinstalar ",
        ];
        if uninstall.iter().any(|prefix| text.starts_with(prefix))
            && !words(
                text,
                &[
                    "or",
                    "ou",
                    "instead",
                    "keep",
                    "preserve",
                    "manter",
                    "preservar",
                    "except",
                    "exceto",
                ],
            )
            && text.matches('?').count() <= 1
        {
            return Ok(Some(Prompt::Uninstall));
        }
        return Err(());
    }
    Ok(None)
}

fn checkbox(label: &str, remove_data: bool) -> Option<bool> {
    let positive = label.strip_prefix("also ").unwrap_or(label);
    let object = [
        "remove ",
        "delete ",
        "erase ",
        "apagar tambem ",
        "remover tambem ",
        "apagar ",
        "remover ",
        "excluir ",
    ]
    .iter()
    .find_map(|verb| positive.strip_prefix(verb));
    let data = [
        "settings",
        "all settings",
        "configuration",
        "preferences",
        "user data",
        "all user data",
        "personal data",
        "settings and data",
        "settings and user data",
        "configuration and user data",
        "all personal skins and settings",
        "configuracoes",
        "as configuracoes",
        "dados do usuario",
        "os dados do usuario",
        "dados pessoais",
        "configuracoes e dados",
        "todas as configuracoes e skins pessoais",
        "todas as skins e configuracoes pessoais",
        "todos os dados do usuario",
        "as configuracoes e os dados",
        "as configuracoes e os dados do usuario",
    ];
    if object.is_some_and(|object| data.contains(&object)) {
        return Some(remove_data);
    }
    (words(positive, EXTERNAL)
        && words(
            positive,
            &[
                "open",
                "visit",
                "take",
                "complete",
                "show",
                "fill",
                "abrir",
                "visitar",
                "responder",
                "mostrar",
            ],
        )
        || words(positive, RESTART)
            && (words(positive, PC) || matches!(positive, "restart now" | "reboot now" | "reiniciar agora")))
    .then_some(false)
}

fn complete(text: &str) -> bool {
    words(
        text,
        &[
            "uninstalled",
            "uninstallation complete",
            "uninstall complete",
            "uninstallation completed",
            "uninstallation is complete",
            "uninstall completed",
            "finished uninstalling",
            "successfully removed",
            "desinstalado",
            "desinstalacao concluida",
            "desinstalacao completa",
            "desinstalacao foi concluida",
            "removido com sucesso",
        ],
    ) && !words(text, &["not", "nao"])
}

fn failed(text: &str) -> bool {
    words(
        text,
        &[
            "failed",
            "failure",
            "error",
            "unsuccessful",
            "incomplete",
            "aborted",
            "canceled",
            "cancelled",
            "could not",
            "unable",
            "not completed",
            "not complete",
            "not uninstalled",
            "not removed",
            "nao foi concluida",
            "nao foi completada",
            "nao foi desinstalado",
            "nao foi removido",
            "falhou",
            "erro",
            "abortada",
            "cancelada",
            "incompleta",
            "sem sucesso",
        ],
    )
}

fn single<'a>(buttons: impl Iterator<Item = &'a Button>) -> Option<&'a Button> {
    let mut buttons = buttons;
    let first = buttons.next()?;
    buttons.next().is_none().then_some(first)
}

pub(super) fn awaits_input(page: &Page) -> bool {
    page.buttons.iter().any(|button| {
        button.enabled
            && matches!(button.kind, Kind::Push | Kind::Other)
            && !matches!(
                label(&button.label).trim_matches([' ', '<', '>']),
                "cancel"
                    | "cancelar"
                    | "abort"
                    | "abortar"
                    | "stop"
                    | "parar"
                    | "back"
                    | "previous"
                    | "voltar"
                    | "anterior"
                    | "help"
                    | "ajuda"
                    | "show details"
                    | "hide details"
                    | "mostrar detalhes"
                    | "ocultar detalhes"
            )
    })
}

pub(super) fn choose(page: &Page, permitted: &[u32], remove_data: bool) -> Option<usize> {
    if !permitted.contains(&page.pid) || page.unsupported {
        return None;
    }
    let texts: Vec<_> = std::iter::once(&page.title)
        .chain(&page.text)
        .map(|s| label(s))
        .collect();
    let buttons: Vec<_> = page
        .buttons
        .iter()
        .map(|button| (button, label(&button.label)))
        .collect();
    if texts
        .iter()
        .chain(buttons.iter().map(|(_, s)| s))
        .any(|s| words(s, BLOCKED))
    {
        return None;
    }
    let mut intent = None;
    for text in &texts {
        if let Some(found) = prompt(text).ok()?
            && intent.replace(found).is_some_and(|previous| previous != found)
        {
            return None;
        }
    }
    let done = texts.iter().any(|s| complete(s)) && !texts.iter().any(|s| failed(s));
    let uninstall_button = |s: &str| matches!(s, "uninstall" | "desinstalar" | "remove" | "remover");
    let context = intent.is_some()
        || done
        || texts.iter().any(|s| words(s, UNINSTALL))
        || buttons
            .iter()
            .any(|(_, s)| matches!(s.as_str(), "uninstall" | "desinstalar"));
    if !context {
        return None;
    }
    let push = |names: &[&str]| {
        single(
            buttons
                .iter()
                .filter(|(b, s)| b.enabled && b.kind == Kind::Push && names.contains(&s.trim_end_matches([' ', '>'])))
                .map(|(b, _)| *b),
        )
        .map(|b| b.window)
    };
    let mut change = None;
    let mut later_selected = false;
    let mut radio = false;
    for (button, caption) in &buttons {
        let desired = match button.kind {
            Kind::Push => continue,
            Kind::Check(checked) => {
                if checked == checkbox(caption, remove_data)? {
                    continue;
                }
                true
            }
            Kind::Radio(checked) if intent == Some(Prompt::Restart) => {
                radio = true;
                if RESTART_LATER.contains(&caption.as_str()) {
                    later_selected |= checked;
                    !checked
                } else if words(caption, RESTART) {
                    false
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        if desired {
            if !button.enabled {
                return None;
            }
            change.get_or_insert(button.window);
        }
    }
    let finish = &["finish", "close", "concluir", "finalizar", "fechar", "ok"];
    let next = &["next", "avancar", "proximo", "continue", "continuar", "seguinte"];
    let yes = &["yes", "sim", "ok", "uninstall", "desinstalar", "remove", "remover"];
    let action = match intent {
        Some(Prompt::Restart) if radio && (later_selected || change.is_some()) => push(finish).or_else(|| push(next)),
        Some(Prompt::Restart) if !radio => push(NEGATIVE).or_else(|| push(RESTART_LATER)),
        Some(Prompt::Restart) => None,
        Some(Prompt::Data) => {
            // Uma resposta negativa explícita confirma que este é um diálogo de escolha, não um aviso de perda.
            let no = push(NEGATIVE)?;
            if remove_data { push(yes) } else { Some(no) }
        }
        Some(Prompt::Uninstall) => push(yes).or_else(|| push(next)),
        None if done => push(finish),
        None => single(
            buttons
                .iter()
                .filter(|(b, s)| b.enabled && b.kind == Kind::Push && uninstall_button(s))
                .map(|(b, _)| *b),
        )
        .map(|b| b.window)
        .or_else(|| push(next)),
    };
    action.map(|action| change.unwrap_or(action))
}

#[derive(Default)]
pub(super) struct History {
    previous: Option<Snapshot>,
    attempted: HashSet<Page>,
    retry_when_active: bool,
}

impl History {
    pub fn observe(
        &mut self,
        current: &Snapshot,
        permitted: &[u32],
        remove_data: bool,
        active: bool,
    ) -> (bool, Option<usize>) {
        let changed = self.previous.as_ref() != Some(current);
        if changed {
            self.retry_when_active = false;
            self.previous = Some(current.clone());
        }
        let page = &current.page;
        let can_attempt = if self.attempted.contains(page) {
            self.retry_when_active && active
        } else {
            self.attempted.len() < 48
        };
        let action = if !changed && can_attempt {
            choose(page, permitted, remove_data)
        } else {
            None
        };
        (changed, action)
    }

    pub fn mark_attempted(&mut self, page: Page, sent_in_background: bool) {
        self.retry_when_active = self.attempted.insert(page) && sent_in_background;
    }

    pub fn clear_observation(&mut self) {
        self.previous = None;
        self.retry_when_active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, text: &str, buttons: &[(&str, Kind)]) -> Page {
        Page {
            window: 1,
            pid: 100,
            title: title.into(),
            text: vec![text.into()],
            buttons: buttons
                .iter()
                .enumerate()
                .map(|(index, (label, kind))| Button {
                    window: index + 2,
                    label: (*label).into(),
                    enabled: true,
                    kind: *kind,
                })
                .collect(),
            unsupported: false,
        }
    }

    #[test]
    fn rainmeter_task_dialogs_follow_the_data_choice_and_close_only_success() {
        use Kind::*;
        for [
            title,
            prompt,
            uninstall,
            cancel,
            verification,
            complete,
            failed,
            details,
        ] in [
            [
                "Desistalar o Rainmeter",
                "Clique em Desinstalar pra iniciar a desinstalação.",
                "Desinstalar",
                "Cancelar",
                "Remover todas as skins e configurações pessoais",
                "Desinstalação Completa",
                "Desinstalação Abortada",
                "A desinstalação não foi completada com sucesso.",
            ],
            [
                "Uninstall Rainmeter",
                "Click Uninstall to start the uninstallation.",
                "Uninstall",
                "Cancel",
                "Remove all personal skins and settings",
                "Uninstallation Complete",
                "Uninstallation Aborted",
                "Uninstall was not completed successfully.",
            ],
        ] {
            for checked in [false, true] {
                for remove_data in [false, true] {
                    let mut page = page(
                        title,
                        prompt,
                        &[(uninstall, Push), (cancel, Push), (verification, Check(checked))],
                    );
                    assert_eq!(
                        choose(&page, &[100], remove_data),
                        Some(if checked == remove_data { 2 } else { 4 })
                    );
                    page.text.push("Também deseja enviar o histórico?".into());
                    assert_eq!(choose(&page, &[100], remove_data), None);
                }
            }
            for close in ["OK", "Fechar", "Close"] {
                let mut result = page(title, complete, &[(close, Push)]);
                assert_eq!(choose(&result, &[100], false), Some(2));
                result.text.push(details.into());
                assert_eq!(choose(&result, &[100], false), None);
                result.text[0] = failed.into();
                assert_eq!(choose(&result, &[100], false), None);
            }
        }
        assert_eq!(
            choose(
                &page("Uninstall Rainmeter", "Rainmeter uninstalled", &[("OK", Push)]),
                &[100],
                false
            ),
            Some(2)
        );
        let mut fallback_error = page("Uninstall Rainmeter", "Uninstall failed", &[("OK", Push)]);
        fallback_error
            .text
            .push("Rainmeter could not be completely removed.".into());
        assert_eq!(choose(&fallback_error, &[100], false), None);
    }

    #[test]
    fn captions_repeated_as_text_are_not_prompts() {
        let captions = ["Remove settings and data", "Uninstall", "Cancel"];
        for (remove_data, expected) in [(true, 2), (false, 3)] {
            let mut page = page(
                "Uninstall Sample",
                "Click Uninstall to remove Sample.",
                &[
                    (captions[0], Kind::Check(false)),
                    (captions[1], Kind::Push),
                    (captions[2], Kind::Push),
                ],
            );
            page.text.extend(captions.map(String::from));
            page.drop_captions();
            assert_eq!(choose(&page, &[100], remove_data), Some(expected));
            page.text.push("Would you like to keep the service running?".into());
            page.drop_captions();
            assert_eq!(choose(&page, &[100], remove_data), None);
        }
    }
    #[test]
    fn only_known_uninstall_actions_and_prompts_are_accepted() {
        use Kind::*;
        for (title, text, captions, remove_data, expected) in [
            ("Uninstall Tool", "", ["&NeXT >", "Cancel"], false, Some(2)),
            ("Desinstalação", "", ["&AVANÇAR >", "Cancelar"], false, Some(2)),
            (
                "Confirmation",
                "Are you sure you want to uninstall Sample Tool?",
                ["&Yes", "No"],
                false,
                Some(2),
            ),
            (
                "Confirmação",
                "Deseja desinstalar o aplicativo?",
                ["&Sim", "Não"],
                false,
                Some(2),
            ),
            (
                "Uninstall",
                "Would you like to restart the computer now?",
                ["Restart now", "Later"],
                false,
                Some(3),
            ),
            (
                "Desinstalação",
                "Deseja reiniciar o computador agora?",
                ["Sim", "&Não"],
                false,
                Some(3),
            ),
            (
                "Desinstalação",
                "É necessário reiniciar o computador.",
                ["Reiniciar agora", "Cancelar"],
                false,
                None,
            ),
            (
                "Uninstall",
                "Do you want to delete settings and user data?",
                ["Yes", "No"],
                true,
                Some(2),
            ),
            (
                "Uninstall",
                "Do you want to delete settings and user data?",
                ["Yes", "No"],
                false,
                Some(3),
            ),
            (
                "Desinstalação",
                "Deseja apagar as configurações e os dados?",
                ["Sim", "Não"],
                true,
                Some(2),
            ),
            (
                "Desinstalação",
                "Deseja apagar as configurações e os dados?",
                ["Sim", "Não"],
                false,
                Some(3),
            ),
            (
                "Uninstall",
                "Do you accept the license agreement?",
                ["Next", "Cancel"],
                false,
                None,
            ),
            (
                "Desinstalação",
                "Oferta com pagamento mensal.",
                ["Avançar", "Cancelar"],
                false,
                None,
            ),
            (
                "Uninstall",
                "Would you like to keep the service running?",
                ["Yes", "No"],
                false,
                None,
            ),
            ("Uninstall", "", ["Repair", "Modify"], false, None),
            ("Uninstall", "", ["Install", "Update"], false, None),
            ("Uninstall", "", ["Close", "Cancel"], false, None),
            (
                "Uninstall",
                "Uninstallation completed.",
                ["Finish", "Cancel"],
                false,
                Some(2),
            ),
            (
                "Desinstalação",
                "Desinstalação concluída.",
                ["Concluir", "Cancelar"],
                false,
                Some(2),
            ),
            ("Welcome", "", ["Next", "Cancel"], false, None),
        ] {
            let page = page(title, text, &captions.map(|caption| (caption, Push)));
            assert_eq!(choose(&page, &[100], remove_data), expected, "{text} {captions:?}");
            assert_eq!(choose(&page, &[99], remove_data), None, "other process");
        }
    }

    #[test]
    fn options_change_only_when_their_meaning_and_the_next_action_are_known() {
        use Kind::*;
        for (caption, checked, remove_data, expected) in [
            ("Remove all personal skins and settings", false, true, Some(2)),
            ("Remove all personal skins and settings", true, false, Some(2)),
            ("Apagar configurações e dados", true, true, Some(3)),
            ("Apagar configurações e dados", false, false, Some(3)),
            ("Open website", true, true, Some(2)),
            ("Responder pesquisa", true, false, Some(2)),
            ("Restart the computer", true, false, Some(2)),
            ("Remove shared records", false, true, None),
        ] {
            let page = page("Uninstall", "", &[(caption, Check(checked)), ("Uninstall", Push)]);
            assert_eq!(choose(&page, &[100], remove_data), expected, "{caption}");
        }
        let mut page = page(
            "Uninstall",
            "Please restart the computer to finish.",
            &[
                ("Restart now", Radio(true)),
                ("Restart later", Radio(false)),
                ("Finish", Push),
            ],
        );
        assert_eq!(choose(&page, &[100], false), Some(3));
        page.buttons[0].kind = Radio(false);
        page.buttons[1].kind = Radio(true);
        assert_eq!(choose(&page, &[100], false), Some(4));
        page.buttons[2].enabled = false;
        assert_eq!(choose(&page, &[100], false), None);
    }

    #[test]
    fn does_not_repeat_a_click_in_the_same_or_a_returning_state() {
        let page = page("Uninstall", "", &[("Next", Kind::Push)]);
        let mut history = History::default();
        let observe = |history: &mut History, page: Page| {
            history.observe(&Snapshot { page, progress: vec![] }, &[100], false, true)
        };
        assert_eq!(observe(&mut history, page.clone()), (true, None));
        assert_eq!(observe(&mut history, page.clone()), (false, Some(2)));
        history.mark_attempted(page.clone(), false);
        assert_eq!(observe(&mut history, page.clone()), (false, None));
        let mut second = page.clone();
        second.text = vec!["A different page".into()];
        assert_eq!(observe(&mut history, second), (true, None));
        assert_eq!(observe(&mut history, page.clone()), (true, None));
        assert_eq!(observe(&mut history, page), (false, None));
    }

    #[test]
    fn retries_an_unchanged_background_click_once_after_activation() {
        let page = page("Uninstall", "", &[("Next", Kind::Push)]);
        let observe = |history: &mut History, active, position| {
            history.observe(
                &Snapshot {
                    page: page.clone(),
                    progress: vec![(3, position)],
                },
                &[100],
                false,
                active,
            )
        };
        let mut history = History::default();
        assert_eq!(observe(&mut history, false, 0), (true, None));
        assert_eq!(observe(&mut history, false, 0), (false, Some(2)));
        history.mark_attempted(page.clone(), true);
        assert_eq!(observe(&mut history, false, 0), (false, None));
        assert_eq!(observe(&mut history, true, 0), (false, Some(2)));
        history.mark_attempted(page.clone(), false);
        assert_eq!(observe(&mut history, true, 0), (false, None));
        assert_eq!(observe(&mut history, false, 0), (false, None));
        assert_eq!(observe(&mut history, true, 0), (false, None));

        let mut history = History::default();
        observe(&mut history, false, 0);
        history.mark_attempted(page.clone(), true);
        assert_eq!(observe(&mut history, false, 1), (true, None));
        assert_eq!(observe(&mut history, true, 1), (false, None));
    }
}
