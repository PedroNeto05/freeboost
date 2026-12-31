//! Cliente Win32 e UI Automation do assistente, limitado aos processos no escopo.

#[path = "window_assistant_uia.rs"]
mod uia;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_SUCCESS, ERROR_TIMEOUT, GetLastError, HWND, LPARAM, SetLastError, WAIT_TIMEOUT, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::{Controls::PBM_GETPOS, WindowsAndMessaging::*};
use windows::core::{BOOL, Owned, PWSTR};

use super::dialog_policy::{Button, History, Kind, Page, Snapshot, awaits_input};
use super::silent;
use crate::safety;
use crate::util::processes::{self, Descendants, ProcessEntry};
use crate::util::{process_elevation, version::file_version};

const MAX_CONTROLS: usize = 96;
const MAX_WINDOWS: usize = 256;
const MESSAGE_MS: u32 = 80;
const SNAPSHOT_LIMIT: Duration = Duration::from_millis(250);
const IDLE: Duration = Duration::from_secs(20);

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: o parâmetro de saída é gravável.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn hwnd(id: usize) -> HWND {
    HWND(id as *mut _)
}

fn enabled(window: HWND) -> bool {
    // SAFETY: apenas consulta ao HWND, inclusive se já tiver sido destruído.
    unsafe { IsWindow(Some(window)).as_bool() && GetWindowLongW(window, GWL_STYLE) as u32 & WS_DISABLED.0 == 0 }
}

fn enabled_within(mut control: HWND, window: HWND) -> bool {
    while control != window {
        if !enabled(control) {
            return false;
        }
        // SAFETY: só consulta o pai de um HWND.
        control = unsafe { GetAncestor(control, GA_PARENT) };
    }
    enabled(window)
}

fn message(window: HWND, msg: u32, w: usize, l: isize) -> Result<usize, WIN32_ERROR> {
    let mut result = 0;
    // SAFETY: mensagens Win32 de sistema ou mensagens de controles sem ponteiros.
    // Em WM_GETTEXT o buffer fica vivo até o retorno.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let ok = SendMessageTimeoutW(
            window,
            msg,
            WPARAM(w),
            LPARAM(l),
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            MESSAGE_MS,
            Some(&mut result),
        );
        if ok.0 != 0 { Ok(result) } else { Err(GetLastError()) }
    }
}

fn read_text(window: HWND, pid: u32) -> Option<String> {
    if owner(window) != pid {
        return None;
    }
    let mut buffer = [0u16; 2048];
    let len = message(window, WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize).ok()?;
    (len < buffer.len() - 1 && owner(window) == pid)
        .then(|| String::from_utf16(&buffer[..len]).ok())
        .flatten()
}

unsafe extern "system" fn collect_child(child: HWND, data: LPARAM) -> BOOL {
    // SAFETY: EnumChildWindows é síncrono; data aponta para este Vec exclusivo durante a enumeração.
    let children = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    children.push(child);
    BOOL::from(children.len() < MAX_CONTROLS)
}

fn class_name(window: HWND) -> Option<String> {
    let mut class = [0u16; 128];
    // SAFETY: buffer gravável, limitado ao tamanho informado.
    let len = unsafe { GetClassNameW(window, &mut class) } as usize;
    (len > 0 && len < class.len() - 1).then(|| String::from_utf16_lossy(&class[..len]))
}

fn read_native_page(window: HWND, pid: u32, start: Instant) -> Option<(Snapshot, Option<HWND>)> {
    // SAFETY: consultas testam a validade dos HWNDs no Windows.
    if pid == 0 || owner(window) != pid || !enabled(window) || unsafe { !IsWindowVisible(window).as_bool() } {
        return None;
    }
    let mut page = Page {
        window: window.0 as usize,
        pid,
        title: read_text(window, pid)?,
        text: Vec::new(),
        buttons: Vec::new(),
        unsupported: false,
    };
    let mut progress = Vec::new();
    let mut direct_ui = None;
    let mut children = Vec::new();
    // SAFETY: callback válido e Vec vivo até o retorno.
    unsafe {
        let _ = EnumChildWindows(
            Some(window),
            Some(collect_child),
            LPARAM(&mut children as *mut _ as isize),
        );
    };
    if children.len() >= MAX_CONTROLS {
        return None;
    }
    for child in children {
        if start.elapsed() > SNAPSHOT_LIMIT {
            return None;
        }
        // SAFETY: apenas consulta ao controle.
        if !unsafe { IsWindowVisible(child).as_bool() } {
            continue;
        }
        if owner(child) != pid {
            return None;
        }
        let class = class_name(child)?;
        let style = unsafe { GetWindowLongW(child, GWL_STYLE) };
        match class.to_ascii_lowercase().as_str() {
            "button" => {
                let kind = match style & 0xf {
                    0 | 1 => Kind::Push,
                    2 | 3 | 5 | 6 | 4 | 9 => {
                        let check = message(child, BM_GETCHECK, 0, 0).ok()?;
                        match (style & 0xf, check) {
                            (4 | 9, 0 | 1) => Kind::Radio(check == 1),
                            (_, 0 | 1) => Kind::Check(check == 1),
                            _ => Kind::Other,
                        }
                    }
                    7 => {
                        page.text.push(read_text(child, pid)?);
                        continue;
                    }
                    _ => Kind::Other,
                };
                page.unsupported |= kind == Kind::Other;
                page.buttons.push(Button {
                    window: child.0 as usize,
                    label: read_text(child, pid)?,
                    enabled: enabled_within(child, window),
                    kind,
                });
            }
            "static" => match style & 0x1f {
                3 | 4 | 5 | 6 | 7 | 8 | 9 | 14 | 15 | 16 | 17 | 18 => (),
                13 => page.unsupported = true,
                _ => page.text.push(read_text(child, pid)?),
            },
            // Contêineres de diálogo, barras de progresso e logs somente leitura.
            "#32770" => (),
            "msctls_progress32" => progress.push((child.0 as usize, message(child, PBM_GETPOS, 0, 0).ok()?)),
            "edit" if style & ES_READONLY != 0 => page.text.push(read_text(child, pid)?),
            "directuihwnd" => {
                direct_ui = Some(child);
                page.unsupported = true;
            }
            _ => page.unsupported = true,
        }
    }
    let task_dialog = direct_ui.filter(|_| class_name(window).as_deref() == Some("#32770"));
    Some((Snapshot { page, progress }, task_dialog))
}

struct View {
    snapshot: Snapshot,
    targets: Option<Vec<Option<uia::Target>>>,
}

fn read_page(window: HWND, pid: u32, client: &mut Option<Option<uia::Client>>) -> Option<View> {
    let start = Instant::now();
    let (snapshot, task_dialog) = read_native_page(window, pid, start)?;
    let page = &snapshot.page;
    if (page.unsupported || page.buttons.is_empty())
        && let Some(client) = client.get_or_insert_with(uia::Client::new)
        && let Ok(view) = client.read(&snapshot, task_dialog, start)
        && owner(window) == pid
    {
        return Some(view);
    }
    Some(View {
        snapshot,
        targets: None,
    })
}

fn click(page: &Page, target: usize) -> bool {
    let window = hwnd(page.window);
    let button = hwnd(target);
    // SAFETY: consultas Win32, sem ativar janelas nem enviar entrada global.
    if !page.buttons.iter().any(|b| b.window == target && b.enabled)
        || owner(button) != page.pid
        || owner(window) != page.pid
        || unsafe { GetAncestor(button, GA_ROOT) != window || !IsWindowVisible(button).as_bool() }
    {
        return false;
    }
    // Um handler que abre um diálogo modal pode continuar executando depois do timeout.
    enabled_within(button, window)
        && owner(button) == page.pid
        && matches!(message(button, BM_CLICK, 0, 0), Ok(_) | Err(ERROR_TIMEOUT))
}

type Handle = Owned<windows::Win32::Foundation::HANDLE>;

struct ScopedProcess {
    handle: Handle,
    can_click: bool,
}

fn visible_scoped(window: HWND, scope: &HashMap<u32, ScopedProcess>) -> Option<u32> {
    let pid = owner(window);
    let process = scope.get(&pid)?;
    // SAFETY: só consulta a janela e verifica se o processo do handle retido ainda está vivo.
    (enabled(window)
        && unsafe { IsWindowVisible(window).as_bool() && WaitForSingleObject(*process.handle, 0) == WAIT_TIMEOUT })
    .then_some(pid)
}

#[derive(PartialEq, Eq)]
struct SelectedWindow {
    window: HWND,
    pid: u32,
    active: bool,
}

struct WindowSearch<'a> {
    scope: &'a HashMap<u32, ScopedProcess>,
    remaining: usize,
    selected: Option<SelectedWindow>,
}

unsafe extern "system" fn find_window(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: EnumWindows é síncrono e data aponta para a busca exclusiva até o retorno.
    let search = unsafe { &mut *(data.0 as *mut WindowSearch<'_>) };
    search.remaining -= 1;
    if let Some(pid) = visible_scoped(window, search.scope) {
        // Um modal nativo fica habilitado enquanto seu dono está desabilitado.
        // SAFETY: só consulta o dono da janela, sem mudar sua ordem ou foco.
        let modal = unsafe { GetWindow(window, GW_OWNER) }
            .is_ok_and(|parent| search.scope.contains_key(&owner(parent)) && !enabled(parent));
        if modal || search.selected.is_none() {
            search.selected = Some(SelectedWindow {
                window,
                pid,
                active: false,
            });
        }
        if modal {
            return BOOL::from(false);
        }
    }
    BOOL::from(search.remaining != 0)
}

fn select_window(scope: &HashMap<u32, ScopedProcess>) -> Option<SelectedWindow> {
    if scope.is_empty() {
        return None;
    }
    // SAFETY: apenas consulta a janela em primeiro plano do desktop atual.
    let foreground = unsafe { GetForegroundWindow() };
    if let Some(pid) = visible_scoped(foreground, scope) {
        return Some(SelectedWindow {
            window: foreground,
            pid,
            active: true,
        });
    }
    let mut search = WindowSearch {
        scope,
        remaining: MAX_WINDOWS,
        selected: None,
    };
    // SAFETY: callback válido e busca viva até o retorno.
    let _ = unsafe { EnumWindows(Some(find_window), LPARAM(&mut search as *mut _ as isize)) };
    search.selected
}

fn identify(pid: u32, name: &str, elevated: bool, expected: Option<&str>) -> Option<ScopedProcess> {
    if pid == 0 || pid == std::process::id() || !processes::installer_window_process(name) {
        return None;
    }
    // SAFETY: só abre o PID rastreado e só com direitos de consulta e espera. Sem acesso à memória.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }.ok()?;
    let handle = unsafe { Owned::new(handle) };
    let mut path = [0u16; 4096];
    let mut len = path.len() as u32;
    // SAFETY: buffer de tamanho informado e handle mantido vivo.
    unsafe { QueryFullProcessImageNameW(*handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }.ok()?;
    let path = String::from_utf16(path.get(..len as usize)?).ok()?;
    if !Path::new(&path)
        .file_name()
        .is_some_and(|exe| exe.eq_ignore_ascii_case(name))
        || expected.is_some_and(|exe| !path.eq_ignore_ascii_case(exe))
        || !silent::local_exe(&path)
    {
        return None;
    }
    let info = file_version(&path);
    let publisher = info.company.as_deref().unwrap_or_default();
    let product = info.product.as_deref().unwrap_or_default();
    if safety::program_block(
        product,
        publisher,
        Some(name),
        Path::new(&path).parent().and_then(Path::to_str),
    )
    .is_some()
        || super::classify(product) != super::ProgramKind::App
        || !processes::installer_window_process(product)
    {
        return None;
    }
    let can_click = elevated || process_elevation(*handle) == Some(false);
    Some(ScopedProcess { handle, can_click })
}

pub(super) struct Assistant {
    root: u32,
    scope: HashMap<u32, ScopedProcess>,
    history: History,
    last_progress: Instant,
    elevated: bool,
    uia: Option<Option<uia::Client>>,
    pending: Option<Page>,
}

impl Assistant {
    pub fn new(root: u32, name: &str, exe: &str) -> Self {
        let elevated = crate::util::is_elevated();
        let scope = identify(root, name, elevated, Some(exe))
            .map_or_else(HashMap::new, |process| HashMap::from([(root, process)]));
        // O handle de ShellExecute mantém o PID raiz reservado mesmo se o wrapper já saiu.
        let root = if processes::installer_window_process(name) && silent::local_exe(exe) {
            root
        } else {
            0
        };
        Self {
            root,
            scope,
            history: History::default(),
            last_progress: Instant::now(),
            elevated,
            uia: None,
            pending: None,
        }
    }

    fn follow(&mut self, snapshot: &[ProcessEntry], family: &Descendants) {
        // Manter os handles dos pais já confirmados impede que um PID reaproveitado adote outro programa.
        for _ in 0..snapshot.len().min(32) {
            let size = self.scope.len();
            for process in family.observed() {
                if self.scope.len() >= 32 {
                    return;
                }
                if (self.scope.contains_key(&process.parent_pid)
                    || process.parent_pid == self.root && !snapshot.iter().any(|p| p.pid == self.root))
                    && !self.scope.contains_key(&process.pid)
                    && let Some(entry) = identify(process.pid, &process.name, self.elevated, None)
                    && processes::list().contains(process)
                {
                    self.scope.insert(process.pid, entry);
                }
            }
            if self.scope.len() == size {
                break;
            }
        }
    }

    /// Retorna se a janela atual precisa de intervenção. O limite é o da espera externa.
    pub fn tick(
        &mut self,
        snapshot: &[ProcessEntry],
        family: &Descendants,
        remove_data: bool,
        stopped: &AtomicBool,
        now: Instant,
    ) -> bool {
        if stopped.load(Ordering::Acquire) || self.root == 0 || snapshot.is_empty() {
            return false;
        }
        self.follow(snapshot, family);
        let Some(selected) = select_window(&self.scope) else {
            self.history.clear_observation();
            return false;
        };
        let SelectedWindow { window, pid, active } = selected;
        if !self.scope[&pid].can_click {
            self.history.clear_observation();
            return true;
        }
        let Some(View { snapshot, targets }) = read_page(window, pid, &mut self.uia) else {
            self.history.clear_observation();
            return false;
        };
        let (changed, action) = self.history.observe(&snapshot, &[pid], remove_data, active);
        let waiting = awaits_input(&snapshot.page);
        if self.pending.as_ref().is_some_and(|page| *page != snapshot.page) {
            self.pending = None;
        }
        // Só um descendente confirmado, com o handle ainda vivo, prolonga a espera.
        let working = self.pending.is_some()
            && family.observed().iter().any(|child| {
                child.parent_pid == pid
                    && self.scope.get(&child.pid).is_some_and(|process| {
                        // SAFETY: consulta o estado do processo pelo handle retido.
                        unsafe { WaitForSingleObject(*process.handle, 0) == WAIT_TIMEOUT }
                    })
            });
        if changed || !waiting || working {
            self.last_progress = now;
        }
        if working {
            return false;
        }
        let Some(button) = action else {
            return waiting && now.saturating_duration_since(self.last_progress) >= IDLE;
        };
        // Nova leitura para não usar uma decisão anterior depois de o usuário mudar de página.
        let Some(current) = read_page(window, pid, &mut self.uia).filter(|view| view.snapshot == snapshot) else {
            self.history.clear_observation();
            return false;
        };
        let target = match (&targets, &current.targets) {
            (None, None) => None,
            (Some(old), Some(new)) => {
                let (Some(Some(old)), Some(Some(new))) = (old.get(button - 1), new.get(button - 1)) else {
                    return false;
                };
                let Some(client) = self.uia.as_ref().and_then(Option::as_ref) else {
                    return false;
                };
                if !client.same_target(old, new) {
                    return false;
                }
                Some(new)
            }
            _ => return false,
        };
        if select_window(&self.scope).as_ref() != Some(&selected) || stopped.load(Ordering::Acquire) {
            return false;
        }
        let sent = match target {
            Some(target) => target.click(window),
            None => click(&snapshot.page, button),
        };
        if sent
            && snapshot
                .page
                .buttons
                .iter()
                .any(|b| b.window == button && b.kind == Kind::Push)
        {
            self.pending = Some(snapshot.page.clone());
        }
        self.history
            .mark_attempted(snapshot.page, sent && !active && target.is_none());
        if sent {
            self.last_progress = now;
        }
        waiting && now.saturating_duration_since(self.last_progress) >= IDLE
    }
}

#[cfg(test)]
mod tests {
    use super::super::dialog_policy::choose;
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex, MutexGuard, mpsc};
    use windows::Win32::Foundation::{HINSTANCE, LRESULT, POINT, S_FALSE, S_OK};
    use windows::Win32::System::ApplicationInstallationAndServicing::{
        ACTCTXW, ActivateActCtx, CreateActCtxW, DeactivateActCtx, ReleaseActCtx,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Controls::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::core::{HRESULT, PCWSTR, s, w};

    // Todos os fixtures pertencem ao PID do teste, inclusive durante a enumeração.
    static FIXTURE: Mutex<()> = Mutex::new(());

    fn read_page(window: HWND, pid: u32) -> Option<Snapshot> {
        read_native_page(window, pid, Instant::now()).map(|(snapshot, _)| snapshot)
    }

    unsafe extern "system" fn fixture_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_COMMAND && w.0 == 3 {
            // SAFETY: 3 é o ID do botão criado neste teste.
            let delay = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) };
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay as u64));
            }
            let _ = unsafe { SetWindowTextW(window, w!("Uninstallation complete")) };
        } else if msg == WM_DESTROY {
            // SAFETY: termina só a fila de mensagens da thread do teste.
            unsafe { PostQuitMessage(0) };
        }
        unsafe { DefWindowProcW(window, msg, w, l) }
    }

    struct Window {
        id: usize,
        thread: Option<std::thread::JoinHandle<()>>,
        _guard: MutexGuard<'static, ()>,
    }

    impl Window {
        fn handle(&self) -> HWND {
            hwnd(self.id)
        }

        fn control(&self, id: i32) -> HWND {
            // SAFETY: consulta apenas os controles da janela do teste.
            unsafe { GetDlgItem(Some(self.handle()), id) }.unwrap()
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: esta janela pertence à thread de teste.
            if unsafe { IsWindow(Some(self.handle())).as_bool() } {
                let _ = unsafe { PostMessageW(Some(self.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            self.thread.take().unwrap().join().unwrap();
        }
    }

    fn fixture(delay_ms: u32) -> Window {
        let guard = FIXTURE.lock().unwrap_or_else(|err| err.into_inner());
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: cria uma janela Win32 local, em uma thread com sua própria fila de mensagens.
            unsafe {
                let class = w!("FreeBoostUninstallAssistantTest");
                let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
                assert!(
                    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                        dwICC: ICC_PROGRESS_CLASS,
                    })
                    .as_bool()
                );
                let atom = RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(fixture_proc),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                });
                assert_ne!(atom, 0);
                let window = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    class,
                    w!("Uninstall Sample"),
                    WS_POPUP | WS_VISIBLE,
                    -32000,
                    -32000,
                    300,
                    200,
                    None,
                    None,
                    Some(instance),
                    None,
                )
                .unwrap();
                SetWindowLongPtrW(window, GWLP_USERDATA, delay_ms as isize);
                let child = |class, text, id, style, y| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        class,
                        text,
                        WS_CHILD | WS_VISIBLE | style,
                        0,
                        y,
                        250,
                        25,
                        Some(window),
                        Some(HMENU(id as *mut _)),
                        Some(instance),
                        None,
                    )
                    .unwrap()
                };
                child(
                    w!("Static"),
                    w!("Click Uninstall to begin."),
                    1usize,
                    WINDOW_STYLE(0),
                    10,
                );
                child(
                    w!("Button"),
                    w!("Remove settings and data"),
                    2,
                    WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                    40,
                );
                child(
                    w!("Button"),
                    w!("&Uninstall"),
                    3,
                    WINDOW_STYLE(BS_PUSHBUTTON as u32),
                    70,
                );
                child(w!("Button"), w!("Uninstall"), 4, WS_DISABLED, 100);
                child(w!("Button"), w!("Cancel"), 5, WINDOW_STYLE(0), 130);
                child(PROGRESS_CLASSW, w!(""), 6, WINDOW_STYLE(0), 160);
                send.send(window.0 as usize).unwrap();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
                UnregisterClassW(PCWSTR(class.as_ptr()), Some(instance)).unwrap();
            }
        });
        Window {
            id: receive.recv_timeout(Duration::from_secs(5)).unwrap(),
            thread: Some(thread),
            _guard: guard,
        }
    }

    struct TaskFixture {
        ready: Option<mpsc::Sender<usize>>,
        startup_hook: Option<Owned<HHOOK>>,
        result: TASKDIALOGCONFIG,
        initially_checked: bool,
        checked: bool,
        uninstall_id: i32,
        clicked: Option<bool>,
        actions: Arc<AtomicUsize>,
    }

    struct TaskWindow {
        window: Window,
        result: mpsc::Receiver<(Option<bool>, i32)>,
        actions: Arc<AtomicUsize>,
    }

    unsafe extern "system" fn task_startup_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HCBT_ACTIVATE as i32 {
            return LRESULT(1);
        }
        // SAFETY: passa o evento original adiante na própria thread do fixture.
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    fn keep_fixture_in_background() -> windows::core::Result<Owned<HHOOK>> {
        // SAFETY: o hook de ativação vale apenas na thread dona da janela de teste.
        unsafe {
            SetWindowsHookExW(WH_CBT, Some(task_startup_hook), None, GetCurrentThreadId()).map(|hook| Owned::new(hook))
        }
    }

    unsafe extern "system" fn task_proc(window: HWND, msg: u32, w: WPARAM, _: LPARAM, data: isize) -> HRESULT {
        // SAFETY: as duas páginas só usam o contexto local enquanto TaskDialogIndirect está na pilha.
        let fixture = unsafe { &mut *(data as *mut TaskFixture) };
        match TASKDIALOG_NOTIFICATIONS(msg as i32) {
            TDN_CREATED | TDN_NAVIGATED => {
                // SAFETY: posiciona apenas a janela do fixture, sem ativação.
                unsafe {
                    let style = GetWindowLongW(window, GWL_EXSTYLE);
                    SetWindowLongW(window, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as i32);
                    let _ = SetWindowPos(
                        window,
                        None,
                        -32000,
                        -32000,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                    );
                }
            }
            TDN_VERIFICATION_CLICKED => {
                fixture.checked = w.0 != 0;
                fixture.actions.fetch_add(1, Ordering::Relaxed);
            }
            TDN_BUTTON_CLICKED if fixture.clicked.is_none() && w.0 == fixture.uninstall_id as usize => {
                fixture.clicked = Some(fixture.checked);
                fixture.actions.fetch_add(1, Ordering::Relaxed);
                let result = fixture.result;
                // A navegação feita pelo fixture pode ativar a janela ao trocar de página.
                // A proteção acaba antes de o assistente poder acionar o OK.
                let _background = keep_fixture_in_background().ok();
                // TDM_NAVIGATE_PAGE recebe um ponteiro apenas dentro do próprio fixture.
                unsafe {
                    SendMessageW(
                        window,
                        TDM_NAVIGATE_PAGE.0 as u32,
                        None,
                        Some(LPARAM(&result as *const _ as isize)),
                    );
                }
                return S_FALSE;
            }
            TDN_BUTTON_CLICKED => {
                fixture.actions.fetch_add(1, Ordering::Relaxed);
            }
            TDN_TIMER => {
                if let Some(ready) = fixture.ready.take() {
                    let hook = fixture.startup_hook.take();
                    if fixture.initially_checked {
                        // Ajusta o estado inicial na própria janela, como uma seleção anterior do usuário.
                        unsafe {
                            SendMessageW(
                                window,
                                TDM_CLICK_VERIFICATION.0 as u32,
                                Some(WPARAM(1)),
                                Some(LPARAM(0)),
                            )
                        };
                    }
                    // O primeiro tick já encontra a janela sem esta proteção de criação.
                    drop(hook);
                    let _ = ready.send(window.0 as usize);
                }
                if w.0 >= 8_000 {
                    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
            _ => (),
        }
        S_OK
    }

    fn task_fixture(checked: bool, command_link: bool) -> TaskWindow {
        use std::os::windows::ffi::OsStrExt;
        let guard = FIXTURE.lock().unwrap_or_else(|err| err.into_inner());
        let (ready, receive) = mpsc::channel();
        let (finished, result) = mpsc::channel();
        let actions = Arc::new(AtomicUsize::new(0));
        let action_count = actions.clone();
        let thread = std::thread::spawn(move || {
            let manifest = std::env::current_exe()
                .unwrap()
                .with_file_name(format!("task-dialog-{}.manifest", std::process::id()));
            std::fs::write(
                &manifest,
                r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
  </dependentAssembly></dependency>
</assembly>"#,
            )
            .unwrap();
            let path: Vec<_> = manifest.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: manifesto local do teste, contexto e buffers vivos durante a chamada.
            unsafe {
                let context = CreateActCtxW(&ACTCTXW {
                    cbSize: size_of::<ACTCTXW>() as u32,
                    lpSource: PCWSTR(path.as_ptr()),
                    ..Default::default()
                });
                std::fs::remove_file(manifest).unwrap();
                let context = context.unwrap();
                let mut cookie = 0;
                ActivateActCtx(Some(context), &mut cookie).unwrap();
                let library = Owned::new(LoadLibraryW(w!("comctl32.dll")).unwrap());
                let task_dialog: unsafe extern "system" fn(
                    *const TASKDIALOGCONFIG,
                    *mut i32,
                    *mut i32,
                    *mut BOOL,
                ) -> HRESULT = std::mem::transmute(GetProcAddress(*library, s!("TaskDialogIndirect")).unwrap());
                let mut fixture = TaskFixture {
                    ready: Some(ready),
                    startup_hook: Some(keep_fixture_in_background().unwrap()),
                    result: TASKDIALOGCONFIG::default(),
                    initially_checked: checked,
                    checked: false,
                    uninstall_id: if command_link { 317 } else { IDOK.0 },
                    clicked: None,
                    actions: action_count,
                };
                let buttons = [TASKDIALOG_BUTTON {
                    nButtonID: fixture.uninstall_id,
                    pszButtonText: w!("Desinstalar"),
                }];
                let config = TASKDIALOGCONFIG {
                    cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
                    dwFlags: TDF_NO_SET_FOREGROUND | TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER,
                    dwCommonButtons: TDCBF_CANCEL_BUTTON,
                    pszWindowTitle: w!("Desistalar o Rainmeter"),
                    pfCallback: Some(task_proc),
                    lpCallbackData: &mut fixture as *mut _ as isize,
                    ..Default::default()
                };
                fixture.result = TASKDIALOGCONFIG {
                    pszMainInstruction: w!("Desinstalação Completa"),
                    dwCommonButtons: TDCBF_OK_BUTTON,
                    ..config
                };
                let mut flags = config.dwFlags;
                if command_link {
                    flags |= TDF_USE_COMMAND_LINKS;
                }
                let first = TASKDIALOGCONFIG {
                    dwFlags: flags,
                    pszMainInstruction: config.pszWindowTitle,
                    pszContent: w!("Clique em Desinstalar pra iniciar a desinstalação."),
                    pszVerificationText: w!("Remover todas as skins e configurações pessoais"),
                    pszExpandedInformation: w!(" "),
                    pszExpandedControlText: w!("Opções da Desinstalação"),
                    pszCollapsedControlText: w!("Opções da Desinstalação"),
                    cButtons: buttons.len() as u32,
                    pButtons: buttons.as_ptr(),
                    nDefaultButton: IDCANCEL.0,
                    ..config
                };
                let mut pressed = 0;
                // TaskDialogIndirect desabilita a caixa se o parâmetro de saída for nulo.
                let mut verification = BOOL::from(false);
                let status = task_dialog(&first, &mut pressed, std::ptr::null_mut(), &mut verification);
                drop(library);
                let deactivated = DeactivateActCtx(0, cookie);
                ReleaseActCtx(context);
                deactivated.unwrap();
                status.ok().unwrap();
                let _ = finished.send((fixture.clicked, pressed));
            }
        });
        TaskWindow {
            window: Window {
                id: receive.recv_timeout(Duration::from_secs(5)).unwrap(),
                thread: Some(thread),
                _guard: guard,
            },
            result,
            actions,
        }
    }

    #[test]
    fn advances_real_task_dialogs_without_moving_cursor_or_activating_window() {
        for (remove_data, command_link) in [(true, false), (false, false), (true, true)] {
            let TaskWindow {
                window,
                result,
                actions,
            } = task_fixture(!remove_data, command_link);
            let initial_actions = actions.load(Ordering::Relaxed);
            let (mut assistant, processes, family) = test_assistant();
            let stopped = AtomicBool::new(false);
            let desktop = || {
                let mut cursor = POINT::default();
                let mut input = LASTINPUTINFO {
                    cbSize: size_of::<LASTINPUTINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: só consulta a posição, o primeiro plano e o horário da última entrada na sessão.
                unsafe {
                    assert!(GetLastInputInfo(&mut input).as_bool());
                    let before = input.dwTime;
                    GetCursorPos(&mut cursor).unwrap();
                    let foreground = GetForegroundWindow();
                    assert!(GetLastInputInfo(&mut input).as_bool());
                    ((cursor.x, cursor.y, foreground), (before, input.dwTime))
                }
            };
            let ((_, _, foreground), (initial_input, _)) = desktop();
            assert_ne!(foreground, window.handle());
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut unchanged = 0;
            loop {
                let (original, last_input) = desktop();
                let count = actions.load(Ordering::Relaxed);
                assert!(!assistant.tick(&processes, &family, remove_data, &stopped, Instant::now()));
                let (after, latest_input) = desktop();
                assert_ne!(after.2, window.handle());
                if count != actions.load(Ordering::Relaxed)
                    && last_input.0 == last_input.1
                    && last_input == latest_input
                {
                    assert_eq!(after, original);
                    unchanged += 1;
                }
                if let Ok(outcome) = result.recv_timeout(Duration::from_millis(35)) {
                    assert_eq!(outcome, (Some(remove_data), IDOK.0));
                    assert_eq!(actions.load(Ordering::Relaxed) - initial_actions, 3);
                    if unchanged == 0 {
                        let (_, (_, final_input)) = desktop();
                        assert_ne!(final_input, initial_input, "no action was checked without user input");
                    }
                    break;
                }
                if Instant::now() >= deadline {
                    let (native, direct) = read_native_page(window.handle(), assistant.root, Instant::now()).unwrap();
                    eprintln!("native: {native:?}, direct: {direct:?}");
                    match uia::Client::new().unwrap().read(&native, direct, Instant::now()) {
                        Ok(view) => eprintln!("uia: {:?}", view.snapshot),
                        Err(error) => eprintln!("uia: {error:?}"),
                    }
                    panic!("a TaskDialog não avançou");
                }
            }
        }
    }

    #[test]
    fn indeterminate_checkbox_stays_unsupported_in_uia() {
        let window = fixture(0);
        let check = window.control(2);
        // SAFETY: altera apenas o botão criado pelo fixture.
        unsafe {
            let style = GetWindowLongW(check, GWL_STYLE);
            SetWindowLongW(check, GWL_STYLE, style & !0xf | BS_AUTO3STATE);
        }
        message(check, BM_SETCHECK, BST_INDETERMINATE.0 as usize, 0).unwrap();
        let (native, direct) = read_native_page(window.handle(), std::process::id(), Instant::now()).unwrap();
        let view = uia::Client::new()
            .unwrap()
            .read(&native, direct, Instant::now())
            .unwrap();
        assert!(view.snapshot.page.unsupported);
        assert!(
            view.snapshot
                .page
                .buttons
                .iter()
                .any(|button| { button.label == "Remove settings and data" && button.kind == Kind::Other })
        );
        assert_eq!(choose(&view.snapshot.page, &[std::process::id()], true), None);
    }

    fn test_assistant() -> (Assistant, [ProcessEntry; 1], Descendants) {
        let pid = std::process::id();
        // SAFETY: só abre o próprio processo do teste para a verificação de vida em select_window.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.unwrap();
        let process = ScopedProcess {
            handle: unsafe { Owned::new(handle) },
            can_click: true,
        };
        let assistant = Assistant {
            root: pid,
            scope: HashMap::from([(pid, process)]),
            history: History::default(),
            last_progress: Instant::now(),
            elevated: false,
            uia: None,
            pending: None,
        };
        let snapshot = [ProcessEntry {
            pid,
            parent_pid: 0,
            name: "fixture.exe".into(),
        }];
        let family = Descendants::new(pid, vec![], "fixture.exe");
        (assistant, snapshot, family)
    }

    #[test]
    fn reads_and_clicks_only_matching_native_controls_in_a_test_window() {
        let window = fixture(0);
        let handle = window.handle();
        let pid = std::process::id();
        let page = read_page(handle, pid).unwrap().page;
        assert_eq!(owner(handle), pid);
        assert!(read_page(handle, pid.wrapping_add(1)).is_none());
        assert_eq!(choose(&page, &[pid.wrapping_add(1)], true), None);
        let disabled = page.buttons.iter().find(|b| !b.enabled).unwrap();
        assert!(!click(&page, disabled.window));

        let check = choose(&page, &[pid], true).unwrap();
        assert!(click(&page, check));
        let checked = read_page(handle, pid).unwrap().page;
        assert!(
            checked
                .buttons
                .iter()
                .any(|b| b.window == check && b.kind == Kind::Check(true))
        );
        assert_eq!(choose(&checked, &[pid], false), Some(check));
        let uninstall = choose(&checked, &[pid], true).unwrap();
        assert_ne!(uninstall, check);
        assert!(click(&checked, uninstall));
        assert_eq!(read_page(handle, pid).unwrap().page.title, "Uninstallation complete");
    }

    #[test]
    fn slow_click_is_delivered_even_when_send_message_times_out() {
        let window = fixture(MESSAGE_MS * 4);
        let pid = std::process::id();
        let page = read_page(window.handle(), pid).unwrap().page;
        let action = choose(&page, &[pid], false).unwrap();

        assert!(click(&page, action));
        let deadline = Instant::now() + Duration::from_secs(5);
        while message(window.handle(), WM_NULL, 0, 0).is_err() {
            assert!(
                Instant::now() < deadline,
                "fixture button did not finish processing its click"
            );
        }
        assert_eq!(
            read_page(window.handle(), pid).unwrap().page.title,
            "Uninstallation complete"
        );
    }

    #[test]
    fn advances_a_scoped_window_in_the_background_without_activating_it() {
        let window = fixture(0);
        let (mut assistant, snapshot, family) = test_assistant();
        let stopped = AtomicBool::new(false);
        let now = Instant::now();
        let selected = select_window(&assistant.scope).expect("background window should be found");
        assert_eq!(selected.window, window.handle());
        assert!(!selected.active);
        assert!(!assistant.tick(&snapshot, &family, false, &stopped, now));
        assert!(!assistant.tick(&snapshot, &family, false, &stopped, now + Duration::from_secs(1)));
        assert_eq!(
            read_text(window.handle(), assistant.root).unwrap(),
            "Uninstallation complete"
        );
        // SAFETY: apenas consulta o foco após o clique no fixture.
        assert_ne!(unsafe { GetForegroundWindow() }, window.handle());
    }

    #[test]
    fn keeps_assisting_through_long_work_and_can_clear_a_manual_notice() {
        let window = fixture(0);
        let (mut assistant, snapshot, family) = test_assistant();
        let stopped = AtomicBool::new(false);
        let now = Instant::now();
        let mut poll =
            |seconds| assistant.tick(&snapshot, &family, false, &stopped, now + Duration::from_secs(seconds));
        let handle = window.handle();
        let button = window.control(3);
        let text = window.control(1);
        // SAFETY: modifica só as janelas e controles do teste.
        unsafe {
            let _ = ShowWindow(handle, SW_HIDE);
            assert!(!poll(180));
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            let style = GetWindowLongW(button, GWL_STYLE);
            SetWindowLongW(button, GWL_STYLE, style | WS_DISABLED.0 as i32);
            SetWindowTextW(text, w!("Uninstalling…")).unwrap();
            SetWindowTextW(window.control(5), w!("Show details")).unwrap();
            assert!(!poll(181));
            assert!(!poll(600));

            SetWindowLongW(button, GWL_STYLE, style);
            SetWindowTextW(text, w!("Would you like to keep the service running?")).unwrap();
            assert!(!poll(601));
            message(window.control(6), PBM_SETPOS, 50, 0).unwrap();
            assert!(!poll(619));
            assert!(!poll(621));
            SetWindowTextW(text, w!("Would you like to keep the helper running?")).unwrap();
            assert!(!poll(638));
            assert!(!poll(639));
            assert!(poll(658));

            SetWindowLongW(button, GWL_STYLE, style | WS_DISABLED.0 as i32);
            assert!(!poll(659));
            assert!(!poll(700));
            SetWindowLongW(button, GWL_STYLE, style);
            assert!(!poll(701));
            assert!(poll(721));

            let _ = ShowWindow(handle, SW_HIDE);
            assert!(!poll(722));
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            assert!(!poll(723));
            assert!(poll(743));
            SetWindowTextW(text, w!("Uninstallation completed.")).unwrap();
            SetWindowTextW(button, w!("Finish")).unwrap();
            assert!(!poll(744));
            assert!(!poll(745));
            assert_eq!(
                read_text(handle, std::process::id()).unwrap(),
                "Uninstallation complete"
            );
            SetWindowTextW(handle, w!("Uninstall Another Sample")).unwrap();
            stopped.store(true, Ordering::Release);
            assert!(!poll(746));
            assert!(!poll(747));
        }
        assert_eq!(read_text(handle, assistant.root).unwrap(), "Uninstall Another Sample");
    }
}
