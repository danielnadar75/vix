use super::protocol::RpcMessage;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

pub const MAX_LSP_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum TransportEvent {
    Message(RpcMessage),
    Eof,
    Error(String),
}

#[derive(Debug)]
pub enum TransportError {
    SendError(String),
}

pub struct LspTransport {
    sender: mpsc::SyncSender<Vec<u8>>,
    queued_bytes: Arc<AtomicUsize>,
}

impl LspTransport {
    pub fn from_streams(
        mut reader: Box<dyn Read + Send>,
        mut writer: Box<dyn Write + Send>,
    ) -> (Self, mpsc::Receiver<TransportEvent>) {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let (event_tx, event_rx) = mpsc::sync_channel::<TransportEvent>(256);
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let qb_writer = queued_bytes.clone();
        let writer_event_tx = event_tx.clone();

        // Writer thread
        thread::spawn(move || {
            for msg in rx {
                qb_writer.fetch_sub(msg.len(), Ordering::SeqCst);
                if let Err(e) = writer.write_all(&msg) {
                    let _ = writer_event_tx
                        .try_send(TransportEvent::Error(format!("LSP write failed: {}", e)));
                    break;
                }
                if let Err(e) = writer.flush() {
                    let _ = writer_event_tx
                        .try_send(TransportEvent::Error(format!("LSP write failed: {}", e)));
                    break;
                }
            }
        });

        // Reader thread
        thread::spawn(move || {
            let mut buf = [0u8; 1];
            loop {
                let mut content_length: Option<usize> = None;
                let mut header_count = 0;

                // Read headers
                loop {
                    let mut header_bytes = Vec::new();
                    loop {
                        match reader.read_exact(&mut buf) {
                            Ok(_) => {
                                header_bytes.push(buf[0]);
                                if header_bytes.len() > 8192 {
                                    let _ = event_tx.try_send(TransportEvent::Error(
                                        "LSP header too large".to_string(),
                                    ));
                                    return;
                                }
                                if header_bytes.ends_with(b"\r\n") {
                                    break;
                                }
                            }
                            Err(_) => {
                                let _ = event_tx.try_send(TransportEvent::Eof);
                                return;
                            }
                        }
                    }

                    if header_bytes == b"\r\n" {
                        break;
                    }

                    header_count += 1;
                    if header_count > 64 {
                        let _ = event_tx
                            .try_send(TransportEvent::Error("Too many headers".to_string()));
                        return;
                    }

                    if let Ok(header_line) = String::from_utf8(header_bytes) {
                        let header_line = header_line.trim_end();
                        if let Some((name, value)) = header_line.split_once(':') {
                            let is_cl = name.trim().eq_ignore_ascii_case("content-length");
                            if is_cl {
                                content_length = value.trim().parse::<usize>().ok();
                            }
                        }
                    }
                }

                let len = match content_length {
                    Some(len) => len,
                    None => {
                        let _ = event_tx
                            .try_send(TransportEvent::Error("Missing Content-Length".to_string()));
                        break;
                    }
                };

                if len > MAX_LSP_FRAME_BYTES {
                    let _ = event_tx.try_send(TransportEvent::Error(format!(
                        "Content-Length {} exceeds max",
                        len
                    )));
                    break;
                }

                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() {
                    let _ = event_tx.try_send(TransportEvent::Eof);
                    break;
                }

                match serde_json::from_slice::<RpcMessage>(&body) {
                    Ok(msg) => {
                        if event_tx.try_send(TransportEvent::Message(msg)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        if event_tx
                            .try_send(TransportEvent::Error(format!("JSON parse error: {}", e)))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

        (
            LspTransport {
                sender: tx,
                queued_bytes,
            },
            event_rx,
        )
    }

    pub fn send_json(&self, value: &serde_json::Value) -> Result<(), TransportError> {
        let body =
            serde_json::to_string(value).map_err(|e| TransportError::SendError(e.to_string()))?;
        let payload = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        let bytes = payload.into_bytes();
        let len = bytes.len();
        if self.queued_bytes.load(Ordering::SeqCst) + len > MAX_QUEUED_BYTES {
            return Err(TransportError::SendError("Queue full".to_string()));
        }
        self.sender.try_send(bytes).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => TransportError::SendError("Queue full".to_string()),
            mpsc::TrySendError::Disconnected(_) => {
                TransportError::SendError("Channel closed".to_string())
            }
        })?;
        self.queued_bytes.fetch_add(len, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read, Write};

    struct TestPipe {
        _buf: Vec<u8>,
    }

    impl Read for TestPipe {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    impl Write for TestPipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn frames_multiple_messages_and_rejects_oversized_content_length() {
        let payload1 = r#"{"jsonrpc":"2.0","method":"test1"}"#;
        let payload2 = r#"{"jsonrpc":"2.0","method":"test2"}"#;

        let mut data = Vec::new();
        data.extend_from_slice(format!("Content-Length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}", payload1.len(), payload1).as_bytes());
        data.extend_from_slice(
            format!("Content-Length: {}\r\n\r\n{}", payload2.len(), payload2).as_bytes(),
        );
        data.extend_from_slice(b"Content-Length: 16777217\r\n\r\n");

        let reader = Box::new(Cursor::new(data));
        let writer = Box::new(TestPipe { _buf: Vec::new() });

        let (_transport, rx) = LspTransport::from_streams(reader, writer);

        let ev1 = rx.recv().unwrap();
        assert!(matches!(ev1, TransportEvent::Message(_)));
        let ev2 = rx.recv().unwrap();
        assert!(matches!(ev2, TransportEvent::Message(_)));
        let ev3 = rx.recv().unwrap();
        assert!(matches!(ev3, TransportEvent::Error(_)));
    }

    #[test]
    fn rejects_oversized_header() {
        let mut data = Vec::new();
        data.extend_from_slice(b"Content-Length: 10\r\n");
        data.extend_from_slice(b"X-Custom: ");
        data.extend(vec![b'A'; 9000]);
        let reader = Box::new(Cursor::new(data));
        let writer = Box::new(TestPipe { _buf: Vec::new() });
        let (_transport, rx) = LspTransport::from_streams(reader, writer);
        let ev1 = rx.recv().unwrap();
        match ev1 {
            TransportEvent::Error(msg) => assert_eq!(msg, "LSP header too large"),
            _ => panic!("Expected Error"),
        }
    }

    #[test]
    fn send_json_returns_err_when_stalled() {
        let (tx, _rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let qb = Arc::new(AtomicUsize::new(0));
        let transport = LspTransport {
            sender: tx,
            queued_bytes: qb.clone(),
        };
        qb.store(MAX_QUEUED_BYTES - 10, Ordering::SeqCst);
        let value = serde_json::json!({"test": "value"});
        let res = transport.send_json(&value);
        assert!(res.is_err());
        if let Err(TransportError::SendError(msg)) = res {
            assert_eq!(msg, "Queue full");
        } else {
            panic!("Expected Queue full");
        }
    }
}
