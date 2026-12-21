//! The commands of the simulated ADB device: what a command does by its text, the packets of
//! `shell_v2`, and the command line that writes a file (design D7, D8 of the change
//! adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use bytes::{BufMut, BytesMut};

/// What a command does, chosen by its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    /// It waits `delay`, writes its output and error text, and exits with its code. It does not
    /// read its standard input.
    Answer {
        /// What it writes to standard output.
        stdout: Vec<u8>,
        /// What it writes to standard error.
        stderr: Vec<u8>,
        /// Its exit code.
        exit_code: u8,
        /// How long it runs before it writes and exits.
        delay: Duration,
    },
    /// It copies its standard input to its standard output until the input is closed, then
    /// exits with 0, as `cat` does.
    Echo,
    /// It writes the first line at once and each further one after `pause`, then exits with its
    /// code. It does not read its standard input.
    Lines {
        /// The lines, each written as it is (with its line end, if it has one).
        lines: Vec<Vec<u8>>,
        /// The pause before each line after the first.
        pause: Duration,
        /// Its exit code.
        exit_code: u8,
    },
    /// It never ends and never writes; its standard input is taken and dropped.
    Endless,
}

impl Script {
    /// A command that writes `stdout` and exits with 0 at once.
    #[must_use]
    pub fn output(stdout: impl Into<Vec<u8>>) -> Self {
        Self::answer(stdout, Vec::new(), 0)
    }

    /// A command that writes `stdout` and `stderr` and exits with `exit_code` at once.
    #[must_use]
    pub fn answer(stdout: impl Into<Vec<u8>>, stderr: impl Into<Vec<u8>>, exit_code: u8) -> Self {
        Self::Answer {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit_code,
            delay: Duration::ZERO,
        }
    }

    /// Lines of text written with `pause` between them, then exit code 0.
    #[must_use]
    pub fn lines(lines: &[&str], pause: Duration) -> Self {
        Self::Lines {
            lines: lines.iter().map(|line| line.as_bytes().to_vec()).collect(),
            pause,
            exit_code: 0,
        }
    }
}

/// A file in the simulator's store.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// Its content.
    pub content: Vec<u8>,
    /// Its permission bits.
    pub mode: u32,
}

impl fmt::Debug for StoredFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "StoredFile({} bytes, {:o})",
            self.content.len(),
            self.mode
        )
    }
}

/// The permission bits of a file `cat > <file>` creates with the shell's mask.
pub(super) const NEW_FILE_MODE: u32 = 0o644;

/// The kinds of a packet of `shell_v2`.
pub(super) const STDIN: u8 = 0;
pub(super) const STDOUT: u8 = 1;
pub(super) const STDERR: u8 = 2;
pub(super) const EXIT: u8 = 3;
pub(super) const CLOSE_STDIN: u8 = 4;

/// The most data the simulator puts into one packet of output, as `adbd` reads a command's
/// output in pieces.
const PACKET_DATA_MAX: usize = 64 * 1024;

/// Adds the output `data` of channel `kind` to `out` as packets.
pub(super) fn output_packets(kind: u8, data: &[u8], out: &mut BytesMut) {
    for chunk in data.chunks(PACKET_DATA_MAX) {
        packet(kind, chunk, out);
    }
}

/// Adds one packet to `out`.
pub(super) fn packet(kind: u8, data: &[u8], out: &mut BytesMut) {
    out.put_u8(kind);
    out.put_u32_le(u32::try_from(data.len()).unwrap_or(u32::MAX));
    out.put_slice(data);
}

/// Output as a terminal writes it: every `\n` as `\r\n`.
pub(super) fn terminal(data: &[u8], out: &mut BytesMut) {
    for &byte in data {
        if byte == b'\n' {
            out.put_u8(b'\r');
        }
        out.put_u8(byte);
    }
}

/// What the client sent on a stream of `shell_v2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Input {
    Data(Vec<u8>),
    Close,
}

/// Finds the packets of `shell_v2` in the bodies the client sends, however they are cut.
#[derive(Debug, Default)]
pub(super) struct PacketReader {
    buf: Vec<u8>,
}

impl PacketReader {
    /// Takes a body; returns standard input and its close as they complete. Other kinds (the
    /// window size) are dropped; a kind the client must not send is returned as its byte.
    pub(super) fn push(&mut self, body: &[u8]) -> Result<Vec<Input>, u8> {
        self.buf.extend_from_slice(body);
        let mut inputs = Vec::new();
        while let Some(header) = self.buf.get(..5) {
            let kind = header[0];
            let len = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
            if self.buf.len() < 5 + len {
                break;
            }
            let data: Vec<u8> = self.buf.drain(..5 + len).skip(5).collect();
            match kind {
                STDIN => inputs.push(Input::Data(data)),
                CLOSE_STDIN => inputs.push(Input::Close),
                5 => {}
                other => return Err(other),
            }
        }
        Ok(inputs)
    }
}

/// The command line of design D8, as read: the path, the size and the permission bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileCommand {
    pub(super) path: String,
    pub(super) tmp: String,
    pub(super) size: usize,
    pub(super) mode: u32,
}

/// Reads `command` as the command line that writes a file, exactly in the form
///
/// ```text
/// cat > '<path>.tmp' && [ $(wc -c < '<path>.tmp') -eq <size> ] && chmod <mode> '<path>.tmp' && mv '<path>.tmp' '<path>' || { rm -f '<path>.tmp'; exit 1; }
/// ```
///
/// with the paths in single quotes and the mode in octal; `None` for every other text.
pub(super) fn file_command(command: &str) -> Option<FileCommand> {
    let mut cursor = Cursor(command);
    cursor.literal("cat > ")?;
    let tmp = cursor.quoted()?;
    cursor.literal(" && [ $(wc -c < ")?;
    cursor.same(&tmp)?;
    cursor.literal(") -eq ")?;
    let size = cursor.number(10)?;
    cursor.literal(" ] && chmod ")?;
    let mode = cursor.number(8)?;
    cursor.literal(" ")?;
    cursor.same(&tmp)?;
    cursor.literal(" && mv ")?;
    cursor.same(&tmp)?;
    cursor.literal(" ")?;
    let path = cursor.quoted()?;
    cursor.literal(" || { rm -f ")?;
    cursor.same(&tmp)?;
    cursor.literal("; exit 1; }")?;
    if !cursor.0.is_empty() || tmp != format!("{path}.tmp") {
        return None;
    }
    Some(FileCommand {
        path,
        tmp,
        size: usize::try_from(size).ok()?,
        mode: u32::try_from(mode).ok()?,
    })
}

/// The rest of a command line being read.
struct Cursor<'a>(&'a str);

impl Cursor<'_> {
    fn literal(&mut self, text: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(text)?;
        Some(())
    }

    /// A word in single quotes, a `'` inside written as `'\''`.
    fn quoted(&mut self) -> Option<String> {
        let mut rest = self.0.strip_prefix('\'')?;
        let mut word = String::new();
        loop {
            let end = rest.find('\'')?;
            word.push_str(&rest[..end]);
            rest = &rest[end + 1..];
            match rest.strip_prefix("\\''") {
                Some(more) => {
                    word.push('\'');
                    rest = more;
                }
                None => break,
            }
        }
        self.0 = rest;
        Some(word)
    }

    /// The quoted word `expected` again.
    fn same(&mut self, expected: &str) -> Option<()> {
        (self.quoted()? == expected).then_some(())
    }

    fn number(&mut self, radix: u32) -> Option<u64> {
        let end = self
            .0
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(self.0.len());
        let number = u64::from_str_radix(&self.0[..end], radix).ok()?;
        self.0 = &self.0[end..];
        Some(number)
    }
}

/// The program of a command, as the shell names it in an error.
pub(super) fn program(command: &str) -> &str {
    command.split_ascii_whitespace().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use adb_client::core::file::command_line;

    use super::*;

    #[test]
    fn the_command_line_of_the_client_is_read() {
        let line = command_line("/data/local/tmp/helper.dex", 0o644, 6000);
        let file = file_command(&line).expect("a file command");
        assert_eq!(
            file,
            FileCommand {
                path: "/data/local/tmp/helper.dex".to_owned(),
                tmp: "/data/local/tmp/helper.dex.tmp".to_owned(),
                size: 6000,
                mode: 0o644,
            }
        );
        let file = file_command(&command_line("/a/b-c_d.e", 0o4755, 0)).expect("a file command");
        assert_eq!((file.size, file.mode), (0, 0o4755));
    }

    #[test]
    fn another_command_line_is_not_a_file() {
        let line = command_line("/data/local/tmp/x", 0o644, 10);
        for other in [
            String::new(),
            "cat > '/data/local/tmp/x.tmp'".to_owned(),
            line.replace("-eq 10", "-eq ten"),
            line.replace("chmod 644", "chmod 9"),
            line.replace("mv '/data/local/tmp/x.tmp'", "mv '/data/local/tmp/y.tmp'"),
            line.replace("'/data/local/tmp/x'", "'/data/local/tmp/y'"),
            format!("{line} ; reboot"),
            line.replace("exit 1", "exit 0"),
        ] {
            assert_eq!(file_command(&other), None, "{other}");
        }
    }

    #[test]
    fn a_quoted_quote_is_read() {
        let mut cursor = Cursor(r"'it'\''s' rest");
        assert_eq!(cursor.quoted().as_deref(), Some("it's"));
        assert_eq!(cursor.0, " rest");
    }

    #[test]
    fn packets_are_found_however_the_bodies_are_cut() {
        let mut stream = BytesMut::new();
        packet(STDIN, b"hello", &mut stream);
        packet(5, &[0; 8], &mut stream);
        packet(STDIN, b"", &mut stream);
        packet(CLOSE_STDIN, b"", &mut stream);
        for cut in 1..stream.len() {
            let mut reader = PacketReader::default();
            let mut inputs = reader.push(&stream[..cut]).expect("packets");
            inputs.extend(reader.push(&stream[cut..]).expect("packets"));
            assert_eq!(
                inputs,
                [
                    Input::Data(b"hello".to_vec()),
                    Input::Data(Vec::new()),
                    Input::Close
                ],
                "cut at {cut}"
            );
        }
        let mut wrong = BytesMut::new();
        packet(STDOUT, b"x", &mut wrong);
        assert_eq!(PacketReader::default().push(&wrong), Err(STDOUT));
    }

    #[test]
    fn a_terminal_writes_line_ends_as_cr_lf() {
        let mut out = BytesMut::new();
        terminal(b"a\nb\n", &mut out);
        assert_eq!(&out[..], b"a\r\nb\r\n");
    }
}
