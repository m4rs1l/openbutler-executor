//! The door's byte halves: a buffered frame reader and a frame
//! writer over the local pipe or the registered target's
//! WebSocket. Both carry the same newline frames; the reader
//! owns the byte buffer for the connection's whole life, so
//! coalesced frames survive across reads.

/// The door the dialer speaks: the local pipe, or the registered
/// target's WebSocket. Both carry the same newline frames.
pub(super) enum Door {
    #[cfg(windows)]
    Pipe(Box<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(Box<tokio::net::UnixStream>),
    Ws(
        Box<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
        >,
    ),
}

enum DoorReaderInner {
    #[cfg(windows)]
    Pipe(tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(tokio::io::ReadHalf<tokio::net::UnixStream>),
    Ws(
        futures_util::stream::SplitStream<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
        >,
    ),
}

pub(super) enum DoorWriter {
    #[cfg(windows)]
    Pipe(tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(tokio::io::WriteHalf<tokio::net::UnixStream>),
    Ws(
        futures_util::stream::SplitSink<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
            tokio_tungstenite::tungstenite::Message,
        >,
    ),
}

pub(super) struct DoorReader {
    inner: DoorReaderInner,
    buffer: Vec<u8>,
}

impl DoorReader {
    async fn fill(&mut self) -> bool {
        use tokio::io::AsyncReadExt;
        let mut chunk = [0u8; 8192];
        match &mut self.inner {
            #[cfg(windows)]
            DoorReaderInner::Pipe(half) => match half.read(&mut chunk).await {
                Ok(0) | Err(_) => false,
                Ok(count) => {
                    self.buffer.extend_from_slice(&chunk[..count]);
                    true
                }
            },
            #[cfg(unix)]
            DoorReaderInner::Pipe(half) => match half.read(&mut chunk).await {
                Ok(0) | Err(_) => false,
                Ok(count) => {
                    self.buffer.extend_from_slice(&chunk[..count]);
                    true
                }
            },
            DoorReaderInner::Ws(stream) => {
                use futures_util::StreamExt;
                match stream.next().await {
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text))) => {
                        self.buffer.extend_from_slice(text.as_bytes());
                        true
                    }
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bytes))) => {
                        self.buffer.extend_from_slice(&bytes);
                        true
                    }
                    Some(Ok(_)) => true,
                    _ => false,
                }
            }
        }
    }

    pub(super) async fn recv_frame(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(pos) = self.buffer.iter().position(|byte| *byte == b'\n') {
                return Some(self.buffer.drain(..=pos).collect());
            }
            if !self.fill().await {
                return if self.buffer.is_empty() {
                    None
                } else {
                    Some(std::mem::take(&mut self.buffer))
                };
            }
        }
    }
}

/// Splits a connected door into its read and write halves. The
/// reader owns the byte buffer for the connection's whole life, so
/// coalesced frames survive across reads.
pub(super) fn split_door(door: Door) -> (DoorReader, DoorWriter) {
    match door {
        #[cfg(windows)]
        Door::Pipe(stream) => {
            let (reader, writer) = tokio::io::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Pipe(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Pipe(writer),
            )
        }
        #[cfg(unix)]
        Door::Pipe(stream) => {
            let (reader, writer) = tokio::io::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Pipe(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Pipe(writer),
            )
        }
        Door::Ws(stream) => {
            let (writer, reader) = futures_util::StreamExt::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Ws(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Ws(writer),
            )
        }
    }
}

impl DoorWriter {
    pub(super) async fn send_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        match self {
            #[cfg(windows)]
            DoorWriter::Pipe(writer) => {
                writer
                    .write_all(frame)
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))?;
                writer
                    .flush()
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))
            }
            #[cfg(unix)]
            DoorWriter::Pipe(writer) => {
                writer
                    .write_all(frame)
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))?;
                writer
                    .flush()
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))
            }
            DoorWriter::Ws(writer) => {
                use futures_util::SinkExt;
                writer
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        String::from_utf8_lossy(frame).into_owned().into(),
                    ))
                    .await
                    .map_err(|error| format!("the executor door: {error}"))
            }
        }
    }
}
