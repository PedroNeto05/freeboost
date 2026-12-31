use std::io::{self, Read};
use std::process::{ChildStdout, Command, ExitStatus, Stdio};

use super::{decode_oem, decode_output, decode_utf16, has_utf16_le_pattern};

#[derive(Clone, Copy)]
enum Encoding {
    Bytes,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    fn detect(bytes: &[u8]) -> (Self, usize) {
        if bytes.starts_with(&[0xff, 0xfe]) {
            (Self::Utf16Le, 2)
        } else if bytes.starts_with(&[0xfe, 0xff]) {
            (Self::Utf16Be, 2)
        } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            (Self::Bytes, 3)
        } else if has_utf16_le_pattern(bytes) {
            (Self::Utf16Le, 0)
        } else {
            (Self::Bytes, 0)
        }
    }

    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Bytes => std::str::from_utf8(bytes).map_or_else(|_| decode_oem(bytes), str::to_owned),
            Self::Utf16Le => decode_utf16(bytes, u16::from_le_bytes),
            Self::Utf16Be => decode_utf16(bytes, u16::from_be_bytes),
        }
    }
}

pub(super) fn decode(bytes: &[u8]) -> String {
    let (encoding, start) = Encoding::detect(bytes);
    encoding.decode(&bytes[start..])
}

#[derive(Default)]
struct Records {
    encoding: Option<Encoding>,
    start: usize,
    scanned: usize,
    after_cr: bool,
}

impl Records {
    fn read(&mut self, bytes: &[u8], eof: bool, mut line: impl FnMut(&str, bool)) {
        let encoding = match self.encoding {
            Some(encoding) => encoding,
            None => {
                let (encoding, start) = Encoding::detect(bytes);
                // A lone CR or LF byte can be part of a UTF-16 code unit. Wait for a BOM,
                // a UTF-16 pattern, or a byte-oriented CRLF or progress record.
                if !eof && start == 0 && matches!(encoding, Encoding::Bytes) && !has_byte_records(bytes) {
                    return;
                }
                self.encoding = Some(encoding);
                self.start = start;
                self.scanned = start;
                encoding
            }
        };

        let width = if matches!(encoding, Encoding::Bytes) { 1 } else { 2 };
        let mut cursor = self.scanned;
        while cursor + width <= bytes.len() {
            let unit = &bytes[cursor..cursor + width];
            let ch = match encoding {
                Encoding::Bytes => u16::from(unit[0]),
                Encoding::Utf16Le => u16::from_le_bytes([unit[0], unit[1]]),
                Encoding::Utf16Be => u16::from_be_bytes([unit[0], unit[1]]),
            };
            if ch == 13 || ch == 10 {
                if ch != 10 || !self.after_cr {
                    line(&encoding.decode(&bytes[self.start..cursor]), ch == 13);
                }
                self.start = cursor + width;
            }
            self.after_cr = ch == 13;
            cursor += width;
        }
        if eof && self.start < bytes.len() {
            line(&encoding.decode(&bytes[self.start..]), false);
        }
        self.scanned = cursor;
    }
}

fn has_byte_records(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|pair| pair == b"\r\n")
        || bytes.split_inclusive(|byte| matches!(byte, b'\r' | b'\n')).any(|line| {
            matches!(line.last(), Some(b'\r' | b'\n'))
                && !line.contains(&0)
                && percent(&String::from_utf8_lossy(line)).is_some()
        })
}

pub(crate) fn percent(line: &str) -> Option<f32> {
    fn number_char(ch: char) -> bool {
        ch.is_ascii_digit() || matches!(ch, '.' | ',' | '-')
    }
    let (before, after) = line.split_once(['%', '％'])?;
    let before = before.trim_end();
    let suffix = before.split(|ch| !number_char(ch)).next_back()?;
    // Some locales put the percent sign before the number.
    let token = if suffix.is_empty() {
        after.trim_start().split(|ch| !number_char(ch)).next()?
    } else {
        suffix
    };
    let number: f32 = token.replace(',', ".").parse().ok()?;
    (0.0..=100.0).contains(&number).then_some(number)
}

#[derive(Clone, Copy)]
pub(crate) enum Line {
    Keep,
    Overwrite,
    Discard,
}

#[derive(Default)]
struct Transcript {
    text: String,
    overwritten: Option<String>,
}

impl Transcript {
    fn push(&mut self, line: &str, disposition: Line) {
        match disposition {
            Line::Discard => {}
            Line::Overwrite => self.overwritten = Some(line.to_owned()),
            Line::Keep => {
                if let Some(previous) = self.overwritten.take() {
                    self.text.push_str(&previous);
                    self.text.push('\n');
                }
                self.text.push_str(line);
                self.text.push('\n');
            }
        }
    }

    fn finish(mut self) -> String {
        if let Some(previous) = self.overwritten {
            self.text.push_str(&previous);
        }
        super::trim_output(&self.text).to_owned()
    }
}

fn read_stdout(mut input: impl Read, mut observe: impl FnMut(&str, bool)) -> io::Result<Vec<u8>> {
    let mut buffer = [0; 8 * 1024];
    let mut records = Records::default();
    let mut bytes = Vec::new();
    loop {
        let len = match input.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        bytes.extend_from_slice(&buffer[..len]);
        records.read(&bytes, len == 0, &mut observe);
        if len == 0 {
            return Ok(bytes);
        }
    }
}

fn read_transcript(
    input: impl Read,
    mut observe: impl FnMut(&str),
    is_redraw: impl Fn(&str) -> bool,
) -> io::Result<String> {
    let bytes = read_stdout(input, |line, _| observe(line))?;
    let decoded = decode(&bytes);
    let mut records = decoded.split_inclusive(['\r', '\n']).peekable();
    let mut transcript = Transcript::default();
    while let Some(record) = records.next() {
        if let Some(line) = record.strip_suffix('\r') {
            let crlf = records.next_if_eq(&"\n").is_some();
            transcript.push(
                line,
                if !crlf && is_redraw(line) {
                    Line::Overwrite
                } else {
                    Line::Keep
                },
            );
        } else {
            transcript.push(record.strip_suffix('\n').unwrap_or(record), Line::Keep);
        }
    }
    Ok(transcript.finish())
}

pub(crate) struct ToolOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

pub(crate) fn stream(command: &mut Command, mut consume: impl FnMut(&str, bool) -> Line) -> io::Result<ToolOutput> {
    stream_pipes(command, |stdout| {
        let mut transcript = Transcript::default();
        read_stdout(stdout, |line, cr| transcript.push(line, consume(line, cr)))?;
        Ok(transcript.finish())
    })
}

pub(super) fn stream_transcript(
    command: &mut Command,
    observe: impl FnMut(&str),
    is_redraw: impl Fn(&str) -> bool,
) -> io::Result<ToolOutput> {
    stream_pipes(command, |stdout| read_transcript(stdout, observe, is_redraw))
}

fn stream_pipes(command: &mut Command, read: impl FnOnce(ChildStdout) -> io::Result<String>) -> io::Result<ToolOutput> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    std::thread::scope(|scope| {
        let drain = std::thread::Builder::new().spawn_scoped(scope, move || {
            let mut bytes = Vec::new();
            stderr.read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(decode_output(&bytes))
        });
        // Keep draining stdout and reap the child even when a pipe read or thread creation fails.
        let stdout = read(child.stdout.take().expect("piped stdout"));
        let status = child.wait();
        let stderr = drain?
            .join()
            .map_err(|_| io::Error::other("stderr reader panicked"))??;
        Ok(ToolOutput {
            status: status?,
            stdout: stdout?,
            stderr,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(chunks: &[&[u8]]) -> Vec<(String, bool)> {
        let mut decoded = Vec::new();
        let mut records = Records::default();
        let mut bytes = Vec::new();
        for chunk in chunks {
            bytes.extend_from_slice(chunk);
            records.read(&bytes, false, |text, cr| decoded.push((text.to_owned(), cr)));
        }
        records.read(&bytes, true, |text, cr| decoded.push((text.to_owned(), cr)));
        decoded
    }

    #[test]
    fn decodes_redirected_output_across_every_byte_boundary() {
        let text = "検証開始 🛠\r\nVerificação 12% concluída.\r修復 29 %\rFinal";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let utf16_be: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let expected = vec![
            ("検証開始 🛠".into(), true),
            ("Verificação 12% concluída.".into(), true),
            ("修復 29 %".into(), true),
            ("Final".into(), false),
        ];
        for bytes in [
            text.as_bytes().to_vec(),
            [&[0xef, 0xbb, 0xbf], text.as_bytes()].concat(),
            utf16.clone(),
            [&[0xff, 0xfe], utf16.as_slice()].concat(),
            [&[0xfe, 0xff], utf16_be.as_slice()].concat(),
        ] {
            for at in 0..=bytes.len() {
                assert_eq!(frames(&[&bytes[..at], &bytes[at..]]), expected, "split at {at}");
            }
            assert_eq!(frames(&bytes.chunks(1).collect::<Vec<_>>()), expected);
        }
    }

    #[test]
    fn parses_numbers_independent_of_language() {
        for (line, expected) in [
            ("[=====   12.3%   ]", Some(12.3)),
            ("[=====   12,3%   ]", Some(12.3)),
            ("Verification 12% complete.", Some(12.0)),
            ("Verificação 12 % concluída.", Some(12.0)),
            ("Doğrulama %12 tamamlandı.", Some(12.0)),
            ("検証 100％", Some(100.0)),
            ("-9%", None),
            ("101%", None),
            ("Complete", None),
        ] {
            assert_eq!(percent(line), expected);
        }
    }

    #[test]
    fn waits_for_utf16_evidence_after_false_delimiters_and_a_long_prefix() {
        let greeting = format!("复夊{}", "検".repeat(300));
        let text = format!("{greeting}\r\n45%\r");
        let bytes: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut records = Records::default();
        for end in [2, 4, greeting.encode_utf16().count() * 2 + 1] {
            records.read(&bytes[..end], false, |_, _| {
                panic!("emitted before a complete delimiter")
            });
            assert!(records.encoding.is_none());
        }
        let mut live = Vec::new();
        records.read(&bytes, false, |line, _| live.push(line.to_owned()));
        assert_eq!(live, [greeting, "45%".to_owned()]);
    }

    #[test]
    fn byte_progress_is_emitted_before_eof_without_a_crlf() {
        let mut records = Records::default();
        let mut live = Vec::new();
        records.read(b"[==== 80% ]\r", false, |line, _| live.push(percent(line)));
        assert_eq!(live, [Some(80.0)]);
    }

    #[test]
    fn transcript_decodes_the_entire_stream_as_oem_when_utf8_is_invalid() {
        let bytes = b"\xc3\xa9 12%\r\n\x82 done\r\n";
        let mut live = Vec::new();
        let transcript = read_transcript(&bytes[..], |line| live.extend(percent(line)), |_| false).unwrap();
        assert_eq!(live, [12.0]);
        assert_eq!(transcript, super::super::decode_output(bytes));
    }

    #[test]
    fn transcript_keeps_crlf_percent_lines_and_collapses_bare_cr_redraws() {
        let text = "Starting\r\n10% complete\r\n11% complete\r\n20%\r80%\rComplete\r\n";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [text.as_bytes(), &utf16] {
            let mut live = Vec::new();
            let stdout =
                read_transcript(bytes, |line| live.extend(percent(line)), |line| percent(line).is_some()).unwrap();
            assert_eq!(stdout, "Starting\n10% complete\n11% complete\n80%\nComplete");
            assert_eq!(live, [10.0, 11.0, 20.0, 80.0]);
        }
    }

    #[test]
    fn drains_both_windows_pipes_and_reaps_the_child() {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut command = crate::util::powershell_command(
                r#"
                    $payload = 'x' * (1024 * 1024)
                    [Console]::WriteLine("stdout start")
                    [Console]::WriteLine($payload)
                    [Console]::Error.WriteLine($payload)
                    [Console]::WriteLine("stdout done")
                    [Console]::Error.WriteLine("stderr done")
                    exit 7
                "#,
                &[],
            );
            send.send(stream(&mut command, |_, _| Line::Keep)).unwrap();
        });
        let output = receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("child blocked on a full pipe")
            .unwrap();
        assert_eq!(output.status.code(), Some(7));
        assert_eq!(output.stdout.len(), 1024 * 1024 + "stdout start\n\nstdout done".len());
        assert_eq!(output.stderr.len(), 1024 * 1024 + "\nstderr done".len());
        assert!(output.stdout.ends_with("stdout done"));
        assert!(output.stderr.ends_with("stderr done"));
    }
}
