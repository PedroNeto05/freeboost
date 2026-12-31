//! Lista de processos sem abrir handle em processo nenhum (regra 1: anti-cheat safe).
//!
//! `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` + `Process32FirstW/Process32NextW` devolvem nome do
//! executável, PID e PID pai direto do snapshot do kernel: nenhum `OpenProcess`, nada de ler memória,
//! linha de comando, caminho ou uso de CPU de outro processo. Por isso NUNCA use o `sysinfo` para
//! listar processos (o refresh de processos dele abre `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`
//! em cada processo, inclusive no `cs2.exe` e nos anti-cheats); há um teste que recusa isso no código.
//! A tela de memória usa o `NtQuerySystemInformation` (`memory/snapshot.rs`), também sem abrir processo.

use std::collections::HashSet;

use windows::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Um processo do snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    /// Nome do executável como o Windows reporta (ex.: `cs2.exe`).
    pub name: String,
}

/// Todos os processos (vazio se o snapshot falhar ou se a lista ficar incompleta).
pub fn list() -> Vec<ProcessEntry> {
    #[cfg(test)]
    if UNREADABLE_SNAPSHOT.get() {
        return Vec::new();
    }
    // SAFETY: snapshot do sistema (não abre processos); o handle é fechado no fim.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    // SAFETY: handle devolvido pelo CreateToolhelp32Snapshot acima, só deste `Owned`.
    let snap = unsafe { windows::core::Owned::new(snap) };
    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` é um PROCESSENTRY32W válido com `dwSize` preenchido.
    let mut next = unsafe { Process32FirstW(*snap, &mut entry) };
    while next.is_ok() {
        out.push(ProcessEntry {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
            name: crate::util::from_wide_nul(&entry.szExeFile),
        });
        next = unsafe { Process32NextW(*snap, &mut entry) };
    }
    if next.is_err_and(|err| err.code() == ERROR_NO_MORE_FILES.to_hresult()) {
        out
    } else {
        Vec::new()
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static UNREADABLE_SNAPSHOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Navegadores abrem pesquisas de saída. O Explorer pode ser reiniciado pelo desinstalador.
const IGNORED_DESCENDANTS: &[&str] = &[
    "arc.exe",
    "brave.exe",
    "browser.exe",
    "chrome.exe",
    "chromium.exe",
    "explorer.exe",
    "firefox.exe",
    "floorp.exe",
    "iexplore.exe",
    "librewolf.exe",
    "maxthon.exe",
    "msedge.exe",
    "msedgewebview2.exe",
    "opera.exe",
    "palemoon.exe",
    "seamonkey.exe",
    "thorium.exe",
    "vivaldi.exe",
    "waterfox.exe",
    "zen.exe",
];

pub(crate) fn installer_window_process(name: &str) -> bool {
    let lower = name.to_lowercase();
    !IGNORED_DESCENDANTS.contains(&lower.as_str())
        && ![
            "consent.exe",
            "credentialuibroker.exe",
            "logonui.exe",
            "freeboost.exe",
            "google chrome",
            "mozilla firefox",
            "microsoft edge",
            "brave browser",
            "opera internet browser",
            "vivaldi",
            "waterfox",
            "chromium",
        ]
        .contains(&lower.as_str())
        && crate::safety::diagnostic_process_block(name).is_none()
}

/// Descendentes de um processo, só pelo pid, pid do pai e nome do snapshot. Acumula os pids já vistos, para
/// achar o neto cujo pai já saiu. Navegadores, Explorer e os processos que eles abrem não contam.
pub(crate) struct Descendants {
    root: u32,
    uninstaller_name: String,
    parents: HashSet<u32>,
    /// Os que rodavam na leitura anterior: o filho direto continua contando sem o PID do processo raiz como pai.
    known: Vec<ProcessEntry>,
    /// Processos que já existiam antes do processo raiz: um PID de pai reaproveitado não os torna filhos.
    before: Vec<ProcessEntry>,
}

impl Descendants {
    pub(crate) fn new(root: u32, before: Vec<ProcessEntry>, uninstaller_name: &str) -> Self {
        Self {
            root,
            uninstaller_name: uninstaller_name.to_lowercase(),
            parents: HashSet::from([root]),
            known: Vec::new(),
            before,
        }
    }

    /// Algum descendente ou cópia do desinstalador está rodando? Na dúvida, sim.
    ///
    /// Chame após fechar o processo raiz, com o handle dele ainda aberto. A primeira leitura válida
    /// deixa de aceitar o PID raiz como pai.
    pub(crate) fn alive(&mut self, snapshot: &[ProcessEntry]) -> bool {
        self.follow(snapshot, true)
            || snapshot
                .iter()
                .any(|p| p.pid != self.root && self.is_uninstaller_copy(&p.name) && !self.before.contains(p))
    }

    /// O pai da cópia pode ter nascido e saído entre duas leituras.
    fn is_uninstaller_copy(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        if name == self.uninstaller_name && name != "msiexec.exe" && !IGNORED_DESCENDANTS.contains(&name.as_str()) {
            return true;
        }
        match name.rsplit_once('.') {
            Some((stem, "exe")) => stem == "au_" || stem.starts_with("un_") || stem.starts_with("unins"),
            Some((stem, "tmp")) => stem.starts_with("_iu") || stem.starts_with("unins") || stem.starts_with("_unins"),
            _ => false,
        }
    }

    /// Guarda os filhos vistos enquanto o processo raiz roda, mesmo que um intermediário saia antes dele.
    pub(crate) fn observe(&mut self, snapshot: &[ProcessEntry]) {
        self.follow(snapshot, false);
    }

    /// Só processos ligados pela árvore, sem as cópias aproximadas que servem para esperar o fechamento.
    pub(crate) fn observed(&self) -> &[ProcessEntry] {
        &self.known
    }

    fn follow(&mut self, snapshot: &[ProcessEntry], root_exited: bool) -> bool {
        if snapshot.is_empty() {
            return true;
        }
        let ignored = |p: &ProcessEntry| IGNORED_DESCENDANTS.iter().any(|name| p.name.eq_ignore_ascii_case(name));
        // Um PID guardado pode agora pertencer ao Explorer ou a um navegador.
        for p in snapshot.iter().filter(|p| p.pid != self.root && ignored(p)) {
            self.parents.remove(&p.pid);
        }
        let mut found: HashSet<u32> = snapshot
            .iter()
            .filter(|p| self.known.contains(p))
            .map(|p| p.pid)
            .collect();
        loop {
            let size = found.len();
            for p in snapshot {
                if p.pid != self.root && self.parents.contains(&p.parent_pid) && !self.before.contains(p) && !ignored(p)
                {
                    found.insert(p.pid);
                    self.parents.insert(p.pid);
                }
            }
            // Repete até não achar mais: o neto pode vir antes do filho na lista.
            if found.len() == size {
                break;
            }
        }
        if root_exited {
            self.parents.remove(&self.root);
        }
        self.known = snapshot.iter().filter(|p| found.contains(&p.pid)).cloned().collect();
        !found.is_empty()
    }
}

/// Nomes em minúsculas, ordenados e sem repetição.
pub fn names_lowercase() -> Vec<String> {
    let mut names: Vec<String> = list().into_iter().map(|p| p.name.to_lowercase()).collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_name_stops_at_nul() {
        use crate::util::from_wide_nul as exe_name;

        let mut raw = [0u16; 260];
        for (i, c) in "cs2.exe".encode_utf16().enumerate() {
            raw[i] = c;
        }
        assert_eq!(exe_name(&raw), "cs2.exe");
        assert_eq!(exe_name(&[0u16; 4]), "");
        let full: Vec<u16> = "abc".encode_utf16().collect();
        assert_eq!(exe_name(&full), "abc");
    }

    fn process(pid: u32, parent_pid: u32) -> ProcessEntry {
        ProcessEntry {
            pid,
            parent_pid,
            name: format!("p{pid}.exe"),
        }
    }

    fn family(before: Vec<ProcessEntry>) -> Descendants {
        Descendants::new(10, before, "Remove Product.exe")
    }

    #[test]
    fn descendants_are_followed_after_their_parents_exit() {
        let mut family = family(vec![process(5, 10)]);
        // 5 já existia: o pid 10 era de outro processo. 30 (neto) vem antes de 20 (filho).
        let first = [process(5, 10), process(30, 20), process(20, 10), process(7, 1)];
        assert!(family.alive(&first));
        assert!(family.alive(&[process(30, 20)]));
        assert!(family.alive(&[process(40, 30)]));
        assert!(!family.alive(&[process(5, 10), process(7, 1)]));
    }

    #[test]
    fn observes_an_intermediate_child_while_the_uninstaller_is_running() {
        let mut family = family(Vec::new());
        family.observe(&[process(20, 10)]);
        family.observe(&[process(30, 10)]);
        assert!(family.alive(&[process(40, 20), process(50, 30), process(30, 10)]));
        assert!(family.alive(&[process(50, 30), process(30, 10)]));
        // O filho observado continua valendo mesmo depois de o PID raiz sair da lista de pais.
        assert!(family.alive(&[process(30, 10)]));
        assert!(!family.alive(&[process(1, 0)]));
    }

    #[test]
    fn uninstall_copies_are_found_without_the_intermediate_process() {
        let existing = ProcessEntry {
            name: "uninsExisting.exe".into(),
            ..process(7, 1)
        };
        for name in [
            "remove product.EXE",
            "Au_.EXE",
            "Un_123.exe",
            "_IU59.tmp",
            "unins000.exe",
            "unins000.tmp",
            "_unins.tmp",
            "_UNINS123.TMP",
        ] {
            let mut family = family(vec![existing.clone()]);
            let copy = ProcessEntry {
                name: name.into(),
                ..process(30, 20)
            };
            assert!(family.alive(&[existing.clone(), copy.clone()]), "{name}");
            assert!(family.alive(&[existing.clone(), copy]), "{name}");
            assert!(!family.alive(std::slice::from_ref(&existing)), "{name}");
        }
    }

    #[test]
    fn only_new_uninstaller_names_can_match_outside_the_family() {
        for name in ["msiexec.exe", "Explorer.EXE", "chrome.exe"] {
            let mut family = Descendants::new(10, Vec::new(), name);
            let outside_family = ProcessEntry {
                name: name.into(),
                ..process(30, 20)
            };
            assert!(!family.alive(&[outside_family]), "{name}");
        }

        let unrelated = ["Au.exe", "Un_123.tmp", "_iu59.exe", "unins.dll", "Other.exe"].map(|name| ProcessEntry {
            name: name.into(),
            ..process(30, 20)
        });
        assert!(!family(Vec::new()).alive(&unrelated));
    }

    #[test]
    fn explorer_and_its_children_are_not_descendants() {
        let explorer = ProcessEntry {
            name: "Explorer.EXE".into(),
            ..process(20, 10)
        };
        let mut family = family(Vec::new());
        family.observe(&[process(20, 10)]);
        family.observe(&[explorer.clone(), process(30, 20), process(40, 30)]);
        // O Explorer e o que ele abriu não contam, mesmo depois que o Explorer sai.
        assert!(family.alive(&[process(30, 20), process(40, 30), process(21, 10)]));
        assert!(!family.alive(&[explorer, process(30, 20), process(40, 30)]));
    }

    /// Regressão: a página de despedida aberta pelo desinstalador segurava o fim por até 15 minutos.
    #[test]
    fn browsers_and_their_children_are_not_descendants() {
        let named = |pid, parent_pid, name: &str| ProcessEntry {
            name: name.into(),
            ..process(pid, parent_pid)
        };
        for browser in [
            "chrome.exe",
            "MsEdge.exe",
            "firefox.exe",
            "brave.exe",
            "opera.exe",
            "vivaldi.exe",
        ] {
            let mut family = family(Vec::new());
            let tab = [named(20, 10, browser), named(30, 20, browser), process(40, 30)];
            assert!(!family.alive(&tab), "{browser}");
        }
        // A cópia do desinstalador ao lado do navegador continua contando.
        let mut family = family(Vec::new());
        assert!(family.alive(&[named(20, 10, "msedge.exe"), process(21, 10)]));
        assert!(!family.alive(&[named(20, 10, "msedge.exe")]));
    }

    /// Regressão: a cópia do desinstalador do Rainmeter só contava na primeira leitura; na segunda o lote abriu o
    /// desinstalador seguinte com ela ainda aberta.
    #[test]
    fn a_direct_child_counts_until_it_exits() {
        let mut family = family(Vec::new());
        assert!(family.alive(&[process(20, 10), process(30, 20)]));
        // A cópia elevada saiu; a primeira cópia, filha direta, continua aberta.
        for _ in 0..3 {
            assert!(family.alive(&[process(20, 10)]));
        }
        // O pid dela reaproveitado por outro programa não conta.
        assert!(!family.alive(&[process(20, 99)]));
        assert!(!family.alive(&[process(20, 10)]));
    }

    #[test]
    fn a_reused_root_pid_adopts_nobody_after_the_first_read() {
        let mut family = family(Vec::new());
        assert!(!family.alive(&[process(7, 1)]));
        assert!(!family.alive(&[process(10, 1), process(11, 10)]));
    }

    #[test]
    fn an_unreadable_snapshot_counts_as_still_running() {
        let mut family = family(Vec::new());
        assert!(family.alive(&[]));
        // E não gasta a primeira leitura.
        assert!(family.alive(&[process(20, 10)]));
    }

    #[test]
    fn lists_at_least_this_process() {
        let me = std::process::id();
        let all = list();
        assert!(
            all.iter().any(|p| p.pid == me),
            "o próprio processo de teste tem que aparecer"
        );
        assert!(names_lowercase().windows(2).all(|w| w[0] < w[1]));
    }

    /// Nenhum código pode listar processos pelo `sysinfo` (abre handle em todos os processos).
    #[test]
    fn no_code_lists_processes_with_sysinfo() {
        // Padrões montados em partes para este próprio teste não casar com eles.
        let banned = [
            ["refresh_", "processes"].concat(),
            ["Processes", "ToUpdate"].concat(),
            ["Process", "RefreshKind"].concat(),
            [".processes", "()"].concat(),
            ["with_", "processes"].concat(),
            [".processes_", "by_"].concat(),
            // Atalhos que também atualizam (e listam) todos os processos.
            ["System::", "new_all"].concat(),
            ["refresh_", "all("].concat(),
            ["RefreshKind::", "everything"].concat(),
        ];
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src];
        let mut checked = 0;
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    checked += 1;
                    for b in &banned {
                        assert!(!text.contains(b.as_str()), "{} usa `{b}`", p.display());
                    }
                }
            }
        }
        assert!(checked > 10, "achou só {checked} arquivos .rs");
    }

    /// Snapshot real desta máquina (só leitura; não abre processo nenhum).
    /// `cargo test util::processes::tests::live_list -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_list() {
        let t = std::time::Instant::now();
        let all = list();
        println!("{} processos em {:?}", all.len(), t.elapsed());
        for name in ["steam.exe", "cs2.exe", "explorer.exe"] {
            let n = all.iter().filter(|p| p.name.eq_ignore_ascii_case(name)).count();
            println!("{name}: {n}");
        }
        assert!(!all.is_empty());
    }
}
