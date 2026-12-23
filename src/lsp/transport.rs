// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::mpsc,
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

const HEADER_LIMIT: usize = 8192;
const MESSAGE_LIMIT: usize = 8 * 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct Transport {
    child: Child,
    stdin: ChildStdin,
    incoming: mpsc::Receiver<io::Result<Value>>,
    reader: JoinHandle<()>,
}

impl Transport {
    pub(super) fn spawn(command: std::process::Command) -> io::Result<Self> {
        let mut child = Command::from(command)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("Missing LSP stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing LSP stdout"))?;
        let (sender, incoming) = mpsc::channel(8);
        let reader = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            loop {
                let result = read_frame(&mut reader).await;
                let end = result.is_err();
                if sender.send(result).await.is_err() || end {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            incoming,
            reader,
        })
    }

    pub(super) async fn receive(&mut self) -> io::Result<Value> {
        self.incoming.recv().await.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Language server closed its output",
            )
        })?
    }

    pub(super) async fn send(
        &mut self,
        value: &Value,
        cancel: &CancellationToken,
    ) -> io::Result<()> {
        let body = serde_json::to_vec(value)?;
        if body.len() > MESSAGE_LIMIT {
            return Err(io::Error::other("LSP message exceeds its byte limit"));
        }
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        tokio::select! {
            () = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
            result = tokio::time::timeout(WRITE_TIMEOUT, async {
                self.stdin.write_all(header.as_bytes()).await?;
                self.stdin.write_all(&body).await?;
                self.stdin.flush().await
            }) => result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Language server did not read its input"))?,
        }
    }

    pub(super) async fn stop(mut self) {
        let _ = tokio::time::timeout(Duration::from_millis(350), async {
            let cancel = CancellationToken::new();
            self.send(
                &json!({"jsonrpc":"2.0","id":-1,"method":"shutdown"}),
                &cancel,
            )
            .await?;
            loop {
                let message = self.receive().await?;
                if message.get("id").and_then(Value::as_i64) == Some(-1) {
                    break;
                }
            }
            self.send(&json!({"jsonrpc":"2.0","method":"exit"}), &cancel)
                .await?;
            self.child.wait().await
        })
        .await;
        self.reader.abort();
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

async fn read_frame(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Value> {
    let mut budget = HEADER_LIMIT;
    let mut length = None;
    loop {
        let mut line = Vec::new();
        let read = reader
            .take(budget as u64)
            .read_until(b'\n', &mut line)
            .await?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Language server closed its output",
            ));
        }
        budget -= read;
        let line = line
            .strip_suffix(b"\r\n")
            .ok_or_else(|| io::Error::other("Malformed or oversized LSP header"))?;
        if line.is_empty() {
            break;
        }
        let line = std::str::from_utf8(line).map_err(io::Error::other)?;
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| io::Error::other("Malformed LSP header field"))?;
        if key.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(io::Error::other("Duplicate LSP Content-Length"));
            }
            length = value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|len| *len > 0 && *len <= MESSAGE_LIMIT);
            if length.is_none() {
                return Err(io::Error::other("Invalid LSP Content-Length"));
            }
        }
    }
    let count = length.ok_or_else(|| io::Error::other("Missing LSP Content-Length"))?;
    let mut body = vec![0; count];
    reader.read_exact(&mut body).await?;
    serde_json::from_slice(&body).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn framed_reads_handle_chained_messages_and_reject_invalid_lengths() {
        let mut input = &b"Content-Length: 2\r\n\r\n{}content-length: 4\r\n\r\nnull"[..];
        assert_eq!(read_frame(&mut input).await.unwrap(), serde_json::json!({}));
        assert_eq!(read_frame(&mut input).await.unwrap(), Value::Null);
        assert_eq!(
            read_frame(&mut input).await.unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        for frame in [
            "Content-Length: 9000000\r\n\r\n",
            "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            "Content-Type: json\r\n\r\n{}",
            "Content-Length: 2\n\n{}",
        ] {
            assert!(
                read_frame(&mut frame.as_bytes()).await.is_err(),
                "{frame:?}"
            );
        }
    }
}
