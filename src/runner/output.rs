//! Decoding one child's output: UTF-8 first with an incomplete
//! tail carried across reads, falling back to the system ANSI
//! code page the moment a sequence is invalid, then moving
//! decoded chunks to the bounded channel.

use tokio::sync::mpsc;

/// Incremental output decoder: UTF-8 first with an incomplete tail
/// carried to the next read; the moment a sequence is invalid the
/// stream follows the system ANSI code page (a Windows child writes
/// its locale encoding, where the dotless i is a lone byte).
pub(super) struct ChildOutput {
    pending: Vec<u8>,
    ansi: bool,
    code_page: u16,
}

impl ChildOutput {
    pub(super) fn new() -> Self {
        Self {
            pending: Vec::new(),
            ansi: false,
            code_page: system_code_page(),
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        if self.ansi {
            return decode_ansi(std::mem::take(&mut self.pending), self.code_page);
        }
        match std::str::from_utf8(&self.pending) {
            Ok(text) => {
                let owned = text.to_owned();
                self.pending.clear();
                owned
            }
            Err(error) => match error.error_len() {
                Some(_) => {
                    self.ansi = true;
                    decode_ansi(std::mem::take(&mut self.pending), self.code_page)
                }
                None => {
                    let good = error.valid_up_to();
                    let text = String::from_utf8_lossy(&self.pending[..good]).into_owned();
                    self.pending.drain(..good);
                    text
                }
            },
        }
    }

    pub(super) fn finish(&mut self) -> String {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return String::new();
        }
        if self.ansi {
            return decode_ansi(pending, self.code_page);
        }
        String::from_utf8_lossy(&pending).into_owned()
    }
}

fn decode_ansi(bytes: Vec<u8>, code_page: u16) -> String {
    match codepage::to_encoding(code_page) {
        Some(encoding) => encoding.decode_without_bom_handling(&bytes).0.into_owned(),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    }
}

#[cfg(windows)]
fn system_code_page() -> u16 {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Nls\CodePage")
        .and_then(|key| key.get_value::<String, _>("ACP"))
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(65001)
}

#[cfg(not(windows))]
fn system_code_page() -> u16 {
    65001
}

/// One pipe reader task: decoded chunks into the bounded channel,
/// ending at EOF or when the receiver hangs up.
pub(super) fn spawn_reader<R>(
    pipe: Option<R>,
    stream_name: &'static str,
    tx: mpsc::Sender<(&'static str, String)>,
) -> Option<tokio::task::JoinHandle<()>>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let mut pipe = pipe?;
    Some(tokio::spawn(async move {
        use tokio::io::AsyncReadExt;

        let mut decoder = ChildOutput::new();
        let mut buffer = [0u8; 8192];
        loop {
            match pipe.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let text = decoder.push(&buffer[..count]);
                    if !text.is_empty() && tx.send((stream_name, text)).await.is_err() {
                        return;
                    }
                }
            }
        }
        let tail = decoder.finish();
        if !tail.is_empty() {
            let _ = tx.send((stream_name, tail)).await;
        }
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn decoder_carries_a_split_character() {
        let mut decoder = ChildOutput::new();
        let bytes = "a\u{11f}".as_bytes();
        let first = decoder.push(&bytes[..2]);
        let second = decoder.push(&bytes[2..]);
        assert_eq!(first + &second + &decoder.finish(), "a\u{11f}");
    }
}
