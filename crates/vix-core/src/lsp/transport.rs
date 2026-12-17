use super::protocol::RpcMessage;
use std::io::{Read, Write};
use std::sync::mpsc;
use std::thread;

pub const MAX_LSP_FRAME_BYTES: usize = 16 * 1024 * 1024;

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
}

impl LspTransport {
    pub fn from_streams(
        mut reader: Box<dyn Read + Send>,
        mut writer: Box<dyn Write + Send>,
    ) -> (Self, mpsc::Receiver<TransportEvent>) {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let (event_tx, event_rx) = mpsc::channel();

        // Writer thread
        thread::spawn(move || {
            for msg in rx {
                if writer.write_all(&msg).is_err() {
                    break;
                }
                if writer.flush().is_err() {
                    break;
                }
            }
        });

        // Reader thread
        thread::spawn(move || {
            let mut buf = [0u8; 1];
            loop {
                let mut content_length: Option<usize> = None;

                // Read headers
                loop {
                    let mut header_line = String::new();
                    loop {
                        match reader.read_exact(&mut buf) {
                            Ok(_) => {
                                header_line.push(buf[0] as char);
                                if header_line.ends_with("\r\n") {
                                    break;
                                }
                            }
                            Err(_) => {
                                let _ = event_tx.send(TransportEvent::Eof);
                                return;
                            }
                        }
                    }

                    if header_line == "\r\n" {
                        break;
                    }

                    let header_line = header_line.trim_end();
                    if let Some((name, value)) = header_line.split_once(':') {
                        let is_cl = name.trim().eq_ignore_ascii_case("content-length");
                        if is_cl {
                            content_length = value.trim().parse::<usize>().ok();
                        }
                    }
                }

                let len = match content_length {
                    Some(len) => len,
                    None => {
                        let _ = event_tx
                            .send(TransportEvent::Error("Missing Content-Length".to_string()));
                        break;
                    }
                };

                if len > MAX_LSP_FRAME_BYTES {
                    let _ = event_tx.send(TransportEvent::Error(format!(
                        "Content-Length {} exceeds max",
                        len
                    )));
                    break;
                }

                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() {
                    let _ = event_tx.send(TransportEvent::Eof);
                    break;
                }

                match serde_json::from_slice::<RpcMessage>(&body) {
                    Ok(msg) => {
                        if event_tx.send(TransportEvent::Message(msg)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        if event_tx
                            .send(TransportEvent::Error(format!("JSON parse error: {}", e)))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

        (LspTransport { sender: tx }, event_rx)
    }

    pub fn send_json(&self, value: &serde_json::Value) -> Result<(), TransportError> {
        let body =
            serde_json::to_string(value).map_err(|e| TransportError::SendError(e.to_string()))?;
        let payload = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        self.sender
            .send(payload.into_bytes())
            .map_err(|_| TransportError::SendError("Channel closed".to_string()))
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
}
