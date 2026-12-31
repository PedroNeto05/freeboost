//! Leitura do `SystemProcessInformation` do kernel: PID, pai, sessão, hora de criação, nome e
//! working set privado de todos os processos, sem `OpenProcess` em nenhum deles.
//!
//! O buffer é interpretado byte a byte pelos deslocamentos do `SYSTEM_PROCESS_INFORMATION` de 64 bits.
//! Qualquer incoerência (entrada cortada, deslocamento que volta, nome fora do buffer) recusa o buffer
//! INTEIRO: uma lista parcial nunca é entregue como se fosse completa.

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};

const _: () = assert!(
    std::mem::size_of::<usize>() == 8,
    "os deslocamentos abaixo são de 64 bits"
);

const SYSTEM_PROCESS_INFORMATION_CLASS: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

const NEXT_ENTRY: usize = 0x00;
const PRIVATE_WORKING_SET: usize = 0x08;
const CREATE_TIME: usize = 0x20;
const NAME_LENGTH: usize = 0x38;
const NAME_BUFFER: usize = 0x40;
const PID: usize = 0x50;
const PARENT_PID: usize = 0x58;
const SESSION_ID: usize = 0x64;
/// Parte fixa que precisa existir em cada entrada (até o fim do `SessionId`).
pub(super) const ENTRY_HEADER: usize = 0x68;

const FIRST_BUFFER: usize = 512 * 1024;
const MAX_BUFFER: usize = 64 * 1024 * 1024;
const MAX_ATTEMPTS: usize = 8;

/// Um processo do snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub parent_pid: u32,
    pub session_id: u32,
    /// Hora de criação (FILETIME). Com o PID, identifica o processo mesmo que o PID seja reutilizado.
    pub created: i64,
    pub name: String,
    pub private_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadSnapshot;

fn read<const N: usize>(buf: &[u8], at: usize) -> Result<[u8; N], BadSnapshot> {
    buf.get(at..at + N).and_then(|s| s.try_into().ok()).ok_or(BadSnapshot)
}

/// `base` é o endereço em que o kernel escreveu o buffer: o ponteiro do nome é absoluto.
pub(super) fn parse(buf: &[u8], base: usize) -> Result<Vec<Proc>, BadSnapshot> {
    let mut out = Vec::new();
    let mut at = 0usize;
    loop {
        let entry = buf.get(at..).filter(|e| e.len() >= ENTRY_HEADER).ok_or(BadSnapshot)?;
        let next = u32::from_le_bytes(read(entry, NEXT_ENTRY)?) as usize;
        let name_len = u16::from_le_bytes(read(entry, NAME_LENGTH)?) as usize;
        let name = if name_len == 0 {
            String::new()
        } else {
            let pointer = u64::from_le_bytes(read(entry, NAME_BUFFER)?) as usize;
            let start = pointer.checked_sub(base).ok_or(BadSnapshot)?;
            if !name_len.is_multiple_of(2) {
                return Err(BadSnapshot);
            }
            let raw = start
                .checked_add(name_len)
                .and_then(|end| buf.get(start..end))
                .ok_or(BadSnapshot)?;
            let wide: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&wide)
        };
        out.push(Proc {
            pid: u64::from_le_bytes(read(entry, PID)?) as u32,
            parent_pid: u64::from_le_bytes(read(entry, PARENT_PID)?) as u32,
            session_id: u32::from_le_bytes(read(entry, SESSION_ID)?),
            created: i64::from_le_bytes(read(entry, CREATE_TIME)?),
            name,
            private_bytes: i64::from_le_bytes(read(entry, PRIVATE_WORKING_SET)?).max(0) as u64,
        });
        if next == 0 {
            return Ok(out);
        }
        // Só para a frente e nunca para dentro da parte fixa desta entrada.
        if next < ENTRY_HEADER {
            return Err(BadSnapshot);
        }
        at = at.checked_add(next).ok_or(BadSnapshot)?;
    }
}

/// Pede o buffer ao kernel, crescendo enquanto ele disser que não coube.
/// `query(buffer, &mut necessário)` devolve o NTSTATUS.
fn query_growing(query: impl Fn(&mut [u64], &mut u32) -> i32) -> Result<(Vec<u64>, usize), BadSnapshot> {
    let mut size = FIRST_BUFFER;
    for _ in 0..MAX_ATTEMPTS {
        // `u64` para o alinhamento que o kernel espera.
        let mut buf = vec![0u64; size.div_ceil(8)];
        let mut needed = 0u32;
        let status = query(&mut buf, &mut needed);
        if status >= 0 {
            let written = needed as usize;
            return if written > 0 && written <= buf.len() * 8 {
                Ok((buf, written))
            } else {
                Err(BadSnapshot)
            };
        }
        if status != STATUS_INFO_LENGTH_MISMATCH || size >= MAX_BUFFER {
            return Err(BadSnapshot);
        }
        // Folga: a lista pode crescer entre uma chamada e outra.
        size = (needed as usize + 64 * 1024).max(size * 2).min(MAX_BUFFER);
    }
    Err(BadSnapshot)
}

/// Snapshot real (somente leitura).
pub fn take() -> Result<Vec<Proc>, BadSnapshot> {
    let (buf, written) = query_growing(|buf, needed| {
        // SAFETY: buffer alinhado e do tamanho informado; `needed` é uma saída válida.
        unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION_CLASS,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                needed,
            )
        }
        .0
    })?;
    // SAFETY: `written` <= bytes alocados em `buf`, que vive até o fim da função.
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), written) };
    parse(bytes, buf.as_ptr() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1000_0000;
    const SLOT: usize = 0x100;

    /// Monta um buffer como o do kernel: entradas de `SLOT` bytes, cada uma com o nome logo depois.
    fn buffer(entries: &[(u32, u32, u32, i64, i64, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, (pid, parent, session, created, private, name)) in entries.iter().enumerate() {
            let at = out.len();
            let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let size = (SLOT + wide.len()).next_multiple_of(8);
            out.resize(at + size, 0);
            let mut put = |off: usize, bytes: &[u8]| out[at + off..at + off + bytes.len()].copy_from_slice(bytes);
            let next = if i + 1 == entries.len() { 0 } else { size as u32 };
            put(NEXT_ENTRY, &next.to_le_bytes());
            put(PRIVATE_WORKING_SET, &private.to_le_bytes());
            put(CREATE_TIME, &created.to_le_bytes());
            put(NAME_LENGTH, &(wide.len() as u16).to_le_bytes());
            put(NAME_BUFFER, &((BASE + at + SLOT) as u64).to_le_bytes());
            put(PID, &u64::from(*pid).to_le_bytes());
            put(PARENT_PID, &u64::from(*parent).to_le_bytes());
            put(SESSION_ID, &session.to_le_bytes());
            put(SLOT, &wide);
        }
        out
    }

    fn two() -> Vec<u8> {
        buffer(&[
            (0, 0, 0, 0, 0, ""),
            (4242, 100, 1, 133_000_000_000_000_000, 5 << 20, "chrome.exe"),
        ])
    }

    #[test]
    fn reads_every_field() {
        let all = parse(&two(), BASE).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "");
        assert_eq!(
            all[1],
            Proc {
                pid: 4242,
                parent_pid: 100,
                session_id: 1,
                created: 133_000_000_000_000_000,
                name: "chrome.exe".into(),
                private_bytes: 5 << 20,
            }
        );
    }

    #[test]
    fn truncated_or_inconsistent_buffers_are_refused_whole() {
        let good = two();
        assert_eq!(parse(&[], BASE), Err(BadSnapshot));
        assert_eq!(parse(&good[..ENTRY_HEADER - 1], BASE), Err(BadSnapshot));
        // Cortado no nome da última entrada: nada da primeira é aproveitado.
        assert_eq!(parse(&good[..good.len() - 8], BASE), Err(BadSnapshot));
        // Ponteiro do nome antes do buffer ou depois dele.
        assert_eq!(parse(&good, BASE + 0x10_0000), Err(BadSnapshot));
        assert_eq!(parse(&good, BASE - 0x10_0000), Err(BadSnapshot));
        // Próxima entrada fora do buffer, dentro da parte fixa ou gigante.
        for next in [good.len() as u32, 8, u32::MAX] {
            let mut bad = good.clone();
            bad[..4].copy_from_slice(&next.to_le_bytes());
            assert_eq!(parse(&bad, BASE), Err(BadSnapshot), "{next}");
        }
        // Tamanho de nome ímpar.
        let mut bad = buffer(&[(1, 0, 1, 1, 1, "a.exe")]);
        bad[NAME_LENGTH] = 3;
        assert_eq!(parse(&bad, BASE), Err(BadSnapshot));
    }

    #[test]
    fn negative_working_set_reads_as_zero() {
        let all = parse(&buffer(&[(1, 0, 1, 1, -5, "a.exe")]), BASE).unwrap();
        assert_eq!(all[0].private_bytes, 0);
    }

    #[test]
    fn buffer_grows_until_it_fits() {
        let calls = std::cell::Cell::new(0);
        let (buf, written) = query_growing(|buf, needed| {
            calls.set(calls.get() + 1);
            // A lista cresce a cada chamada nas duas primeiras.
            let want = FIRST_BUFFER * (calls.get() + 1).min(3);
            *needed = want as u32;
            if buf.len() * 8 < want {
                STATUS_INFO_LENGTH_MISMATCH
            } else {
                0
            }
        })
        .unwrap();
        assert!(calls.get() >= 2 && buf.len() * 8 >= written);
    }

    #[test]
    fn query_failures_are_errors() {
        assert!(query_growing(|_, _| 0xC000_0022_u32 as i32).is_err());
        // Nunca cabe: desiste.
        assert!(
            query_growing(|_, needed| {
                *needed = u32::MAX;
                STATUS_INFO_LENGTH_MISMATCH
            })
            .is_err()
        );
        // Sucesso sem nada escrito, ou dizendo que escreveu mais do que o buffer.
        assert!(query_growing(|_, _| 0).is_err());
        assert!(
            query_growing(|buf, needed| {
                *needed = buf.len() as u32 * 8 + 1;
                0
            })
            .is_err()
        );
    }

    /// Snapshot de verdade (só leitura): o próprio teste aparece, com hora de criação e memória.
    #[test]
    fn real_snapshot_contains_this_process() {
        let all = take().expect("snapshot do kernel");
        let me = all
            .iter()
            .find(|p| p.pid == std::process::id())
            .expect("o próprio teste");
        assert!(me.created > 0 && me.private_bytes > 0);
        assert!(me.name.to_ascii_lowercase().ends_with(".exe"), "{}", me.name);
    }
}
