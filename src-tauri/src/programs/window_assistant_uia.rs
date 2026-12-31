//! Leitura limitada da árvore de acessibilidade da janela já validada.

use windows::Win32::Foundation::{E_ABORT, E_FAIL};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{TDM_CLICK_BUTTON, TDM_CLICK_VERIFICATION};
use windows::core::{Interface, Result};

use super::*;

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balanceia CoInitializeEx na mesma thread.
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Client {
    automation: IUIAutomation2,
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    _apartment: Apartment,
}

pub(super) struct Target {
    element: IUIAutomationElement,
    action: Action,
}

enum Action {
    TaskButton(i32),
    TaskVerification(bool),
    Invoke(IUIAutomationInvokePattern),
    Toggle(IUIAutomationTogglePattern),
    Select(IUIAutomationSelectionItemPattern),
}

enum Element {
    SkipSubtree,
    ReadChildren,
    Control(Button, Option<Action>),
}

impl Client {
    pub(super) fn new() -> Option<Self> {
        // SAFETY: o assistente roda numa thread de trabalho, sem janelas. As interfaces
        // são liberadas antes de Apartment, inclusive ao sair com erro.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let apartment = Apartment;
            let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            automation.SetConnectionTimeout(MESSAGE_MS).ok()?;
            automation.SetTransactionTimeout(MESSAGE_MS).ok()?;
            let walker = automation.ControlViewWalker().ok()?;
            let cache = automation.CreateCacheRequest().ok()?;
            for property in [
                UIA_ProcessIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_NamePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsKeyboardFocusablePropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
            ] {
                cache.AddProperty(property).ok()?;
            }
            for pattern in [UIA_InvokePatternId, UIA_TogglePatternId, UIA_SelectionItemPatternId] {
                cache.AddPattern(pattern).ok()?;
            }
            Some(Self {
                automation,
                walker,
                cache,
                _apartment: apartment,
            })
        }
    }

    fn neighbor(&self, element: &IUIAutomationElement, child: bool) -> Result<Option<IUIAutomationElement>> {
        let walker = self.walker.vtable();
        let get = if child {
            walker.GetFirstChildElementBuildCache
        } else {
            walker.GetNextSiblingElementBuildCache
        };
        let mut raw = std::ptr::null_mut();
        // SAFETY: o walker devolve uma referência COM ou null no fim da lista.
        unsafe {
            get(self.walker.as_raw(), element.as_raw(), self.cache.as_raw(), &mut raw).ok()?;
            Ok((!raw.is_null()).then(|| IUIAutomationElement::from_raw(raw)))
        }
    }

    pub(super) fn read(&self, native: &Snapshot, task_dialog: Option<HWND>, start: Instant) -> Result<View> {
        check_budget(start)?;
        let mut snapshot = native.clone();
        let page = &mut snapshot.page;
        page.buttons.clear();
        page.unsupported = false;
        let mut targets = Vec::new();
        let mut task_buttons = std::collections::HashSet::new();
        let window = task_dialog.unwrap_or_else(|| hwnd(page.window));
        // SAFETY: consulta somente a árvore da janela selecionada.
        let root = unsafe { self.automation.ElementFromHandleBuildCache(window, &self.cache)? };
        check_budget(start)?;
        if unsafe { root.CachedProcessId()? } as u32 != page.pid {
            return Err(E_FAIL.into());
        }
        let mut stack = Vec::new();
        let mut next = self.neighbor(&root, true)?;
        let mut count = 0;
        while let Some(element) = next.or_else(|| stack.pop()) {
            check_budget(start)?;
            count += 1;
            if count >= MAX_CONTROLS || unsafe { element.CachedProcessId()? } as u32 != page.pid {
                return Err(E_FAIL.into());
            }
            let siblings = self.neighbor(&element, false)?;
            match read_element(page, &element, task_dialog.is_some())? {
                Element::SkipSubtree => {
                    next = siblings;
                    continue;
                }
                Element::ReadChildren => (),
                Element::Control(button, action) => {
                    if let Some(Action::TaskButton(id)) = action.as_ref() {
                        page.unsupported |= !task_buttons.insert(*id);
                    }
                    page.buttons.push(button);
                    targets.push(action.map(|action| Target {
                        element: element.clone(),
                        action,
                    }));
                }
            }
            check_budget(start)?;
            let child = self.neighbor(&element, true)?;
            next = if child.is_some() {
                stack.extend(siblings);
                child
            } else {
                siblings
            };
        }
        check_budget(start)?;
        // Uma árvore vazia ou um proxy parcial não substitui os botões Win32.
        if page.buttons.is_empty() && !native.page.buttons.is_empty() {
            return Err(E_FAIL.into());
        }
        if task_dialog.is_none() {
            // Uma árvore UIA parcial não pode ocultar uma opção de dados já lida pelo Win32.
            page.unsupported |= native.page.buttons.iter().any(|native| {
                matches!(native.kind, Kind::Check(_) | Kind::Radio(_))
                    && !page.buttons.iter().any(|button| {
                        native.kind == button.kind && native.label.replace('&', "") == button.label.replace('&', "")
                    })
            });
        }
        page.drop_captions();
        Ok(View {
            snapshot,
            targets: Some(targets),
        })
    }

    pub(super) fn same_target(&self, old: &Target, new: &Target) -> bool {
        match (&old.action, &new.action) {
            (Action::TaskButton(a), Action::TaskButton(b)) => a == b,
            (Action::TaskVerification(a), Action::TaskVerification(b)) => a == b,
            (Action::Invoke(_), Action::Invoke(_))
            | (Action::Toggle(_), Action::Toggle(_))
            | (Action::Select(_), Action::Select(_)) => {
                // SAFETY: ambas as referências vieram da mesma janela e do mesmo cliente.
                unsafe { self.automation.CompareElements(&old.element, &new.element) }.is_ok_and(BOOL::as_bool)
            }
            _ => false,
        }
    }
}

fn check_budget(start: Instant) -> Result<()> {
    if start.elapsed() >= SNAPSHOT_LIMIT {
        Err(E_ABORT.into())
    } else {
        Ok(())
    }
}

#[allow(non_upper_case_globals)]
fn read_element(page: &mut Page, element: &IUIAutomationElement, task_dialog: bool) -> Result<Element> {
    // SAFETY: propriedades e padrões foram solicitados no cache deste elemento.
    unsafe {
        let control = element.CachedControlType()?;
        let id = String::from_utf16_lossy(&element.CachedAutomationId()?);
        if control == UIA_TitleBarControlTypeId
            || task_dialog && control == UIA_ButtonControlTypeId && id == "ExpandoButton"
        {
            return Ok(Element::SkipSubtree);
        }
        let name = element.CachedName()?;
        if name.len() >= 2047 {
            return Err(E_FAIL.into());
        }
        let name = String::from_utf16_lossy(&name);
        let passive = !element.CachedIsKeyboardFocusable()?.as_bool();
        let (kind, action) = match control {
            UIA_TextControlTypeId | UIA_PaneControlTypeId | UIA_GroupControlTypeId | UIA_DocumentControlTypeId
                if passive =>
            {
                if !name.trim().is_empty() && !page.text.contains(&name) {
                    page.text.push(name);
                }
                return Ok(Element::ReadChildren);
            }
            UIA_ImageControlTypeId | UIA_SeparatorControlTypeId | UIA_ProgressBarControlTypeId if passive => {
                return Ok(Element::ReadChildren);
            }
            UIA_ButtonControlTypeId if task_dialog => {
                // Os dois tipos de botão DirectUI carregam o ID do comando no AutomationId.
                let action = id
                    .strip_prefix("CommandButton_")
                    .or_else(|| id.strip_prefix("CommandLink_"))
                    .and_then(|id| id.parse::<i32>().ok())
                    .filter(|id| *id != 0)
                    .map(Action::TaskButton);
                (Kind::Push, action)
            }
            UIA_ButtonControlTypeId => (
                Kind::Push,
                element.GetCachedPatternAs(UIA_InvokePatternId).ok().map(Action::Invoke),
            ),
            UIA_CheckBoxControlTypeId if !task_dialog || id == "VerificationCheckBox" => {
                match element
                    .GetCachedPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .ok()
                {
                    Some(pattern) => {
                        let state = pattern.CachedToggleState()?;
                        if matches!(state, ToggleState_Off | ToggleState_On) {
                            let checked = state == ToggleState_On;
                            let action = if task_dialog {
                                Action::TaskVerification(!checked)
                            } else {
                                Action::Toggle(pattern)
                            };
                            (Kind::Check(checked), Some(action))
                        } else {
                            (Kind::Other, None)
                        }
                    }
                    None => (Kind::Other, None),
                }
            }
            UIA_RadioButtonControlTypeId if !task_dialog => {
                match element
                    .GetCachedPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                    .ok()
                {
                    Some(pattern) => (
                        Kind::Radio(pattern.CachedIsSelected()?.as_bool()),
                        Some(Action::Select(pattern)),
                    ),
                    None => (Kind::Other, None),
                }
            }
            _ => (Kind::Other, None),
        };
        page.unsupported |= action.is_none() || name.trim().is_empty();
        let mut label = name;
        if task_dialog
            && id.starts_with("CommandLink_")
            && let Some((first, details)) = label.split_once('\n')
        {
            page.text.push(details.trim().to_owned());
            label = first.trim().to_owned();
        }
        let button = Button {
            window: page.buttons.len() + 1,
            label,
            enabled: element.CachedIsEnabled()?.as_bool(),
            kind,
        };
        Ok(Element::Control(button, action))
    }
}

impl Target {
    pub(super) fn click(&self, window: HWND) -> bool {
        match &self.action {
            Action::TaskButton(id) => matches!(
                message(window, TDM_CLICK_BUTTON.0 as u32, *id as usize, 0),
                Ok(_) | Err(ERROR_TIMEOUT)
            ),
            Action::TaskVerification(checked) => matches!(
                message(window, TDM_CLICK_VERIFICATION.0 as u32, usize::from(*checked), 0),
                Ok(_) | Err(ERROR_TIMEOUT)
            ),
            // SAFETY: padrões do elemento revalidado no mesmo tick.
            Action::Invoke(pattern) => unsafe { pattern.Invoke() }.is_ok(),
            Action::Toggle(pattern) => unsafe { pattern.Toggle() }.is_ok(),
            Action::Select(pattern) => unsafe { pattern.Select() }.is_ok(),
        }
    }
}
