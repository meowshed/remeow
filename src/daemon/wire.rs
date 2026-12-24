// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use serde::{Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const LIMIT: usize = 16 * 1024 * 1024;

fn encode(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other("Daemon frame exceeds size limit"));
    }
    Ok(bytes)
}

fn buffer(size: u32) -> io::Result<Vec<u8>> {
    let size = size as usize;
    if size == 0 || size > LIMIT {
        return Err(io::Error::other("Invalid daemon frame size"));
    }
    Ok(vec![0; size])
}

pub(super) fn write_blocking(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = encode(value)?;
    writer.write_all(&(bytes.len() as u32).to_be_bytes())?;
    writer.write_all(&bytes)
}

pub(super) fn read_blocking<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    reader.read_exact(&mut size)?;
    let mut bytes = buffer(u32::from_be_bytes(size))?;
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

pub(super) async fn write(
    writer: &mut (impl AsyncWrite + Unpin),
    value: &impl Serialize,
) -> io::Result<()> {
    let bytes = encode(value)?;
    tokio::time::timeout(super::HANDSHAKE, async {
        writer.write_u32(bytes.len() as u32).await?;
        writer.write_all(&bytes).await
    })
    .await
    .map_err(io::Error::other)?
}

pub(super) async fn read<T: DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> io::Result<T> {
    let mut bytes = buffer(reader.read_u32().await?)?;
    reader.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocking_frames_reject_invalid_lengths_and_truncated_body() {
        let mut packet = Vec::new();
        write_blocking(&mut packet, &serde_json::json!({"query": 42})).unwrap();
        let value: serde_json::Value = read_blocking(&mut packet.as_slice()).unwrap();
        assert_eq!(value["query"], 42);
        for size in [0_u32, LIMIT as u32 + 1] {
            assert!(
                read_blocking::<serde_json::Value>(&mut size.to_be_bytes().as_slice()).is_err()
            );
        }
        let mut truncated = packet.as_slice();
        truncated = &truncated[..truncated.len() - 1];
        assert!(read_blocking::<serde_json::Value>(&mut truncated).is_err());
    }

    #[tokio::test]
    async fn asynchronous_frames_round_trip_and_reject_malformed_json() {
        let (mut client, mut server) = tokio::io::duplex(128);
        write(&mut client, &vec!["one", "two"]).await.unwrap();
        assert_eq!(
            read::<Vec<String>>(&mut server).await.unwrap(),
            ["one", "two"]
        );
        client.write_u32(1).await.unwrap();
        client.write_all(b"{").await.unwrap();
        assert!(read::<serde_json::Value>(&mut server).await.is_err());
    }
}
