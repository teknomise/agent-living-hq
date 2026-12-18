use serde_json::Value;
use std::io;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

pub const MAX_FRAME: usize = 1_048_576;
pub const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub async fn write_frame(stream: &mut UnixStream, value: &Value) -> io::Result<()> {
    let payload = serde_json::to_vec(value)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("encode: {err}")))?;
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame exceeds maximum size",
        ));
    }
    let header = (payload.len() as u32).to_be_bytes();
    tokio::time::timeout(IO_TIMEOUT, async {
        stream.write_all(&header).await?;
        stream.write_all(&payload).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "frame write timed out"))?
}

pub async fn read_frame(stream: &mut UnixStream) -> io::Result<Option<Value>> {
    let mut header = [0u8; 4];
    match tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut header)).await {
        Ok(Ok(_)) => {}
        Ok(Err(err)) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "frame header timed out",
            ))
        }
    }
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid frame length {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut payload))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "frame body timed out"))?
        .map_err(|err| {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                io::Error::new(io::ErrorKind::UnexpectedEof, "partial frame then EOF")
            } else {
                err
            }
        })?;
    let value: Value = serde_json::from_slice(&payload)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("decode: {err}")))?;
    Ok(Some(value))
}
