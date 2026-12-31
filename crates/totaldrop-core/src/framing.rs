// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Length-framed messages on QUIC streams (spec section 2).

use totaldrop_proto::wire::{LengthDecoder, encode_length};

use crate::error::{Error, Result};

/// Write one frame: LEB128 length, then the bytes.
pub async fn write_frame(send: &mut quinn::SendStream, data: &[u8]) -> Result<()> {
    let prefix = encode_length(data.len());
    send.write_all(&prefix).await?;
    send.write_all(data).await?;
    Ok(())
}

/// Maximum payload bytes allocated or requested per read iteration.
const FRAME_READ_CHUNK: usize = 64 * 1024;

trait FrameReader {
    async fn read_header_byte(&mut self) -> Result<Option<u8>>;
    async fn read_exact_chunk(&mut self, dst: &mut [u8]) -> Result<()>;
}

impl FrameReader for quinn::RecvStream {
    async fn read_header_byte(&mut self) -> Result<Option<u8>> {
        let mut byte = [0u8; 1];
        loop {
            match self.read(&mut byte).await? {
                None => return Ok(None),
                Some(0) => continue,
                Some(_) => {
                    let [b] = byte;
                    return Ok(Some(b));
                }
            }
        }
    }

    async fn read_exact_chunk(&mut self, dst: &mut [u8]) -> Result<()> {
        self.read_exact(dst).await?;
        Ok(())
    }
}

async fn read_frame_from<R: FrameReader>(recv: &mut R, max: usize) -> Result<Option<Vec<u8>>> {
    let mut decoder = LengthDecoder::new(max);
    let mut first = true;
    let len = loop {
        let Some(b) = recv.read_header_byte().await? else {
            if first {
                return Ok(None);
            }
            return Err(Error::Protocol("stream ended inside a frame"));
        };
        first = false;
        if let Some(len) = decoder
            .push(b)
            .map_err(|_| Error::Protocol("frame too large"))?
        {
            break len;
        }
    };
    let mut data = Vec::with_capacity(len.min(FRAME_READ_CHUNK));
    while data.len() < len {
        let rem = len
            .checked_sub(data.len())
            .ok_or(Error::Protocol("frame too large"))?;
        let chunk_len = rem.min(FRAME_READ_CHUNK);
        let start = data.len();
        let end = start
            .checked_add(chunk_len)
            .ok_or(Error::Protocol("frame too large"))?;
        if data.capacity() < end {
            let target = data.capacity().saturating_mul(2).max(end).min(len);
            data.reserve_exact(target.saturating_sub(data.len()));
        }
        data.resize(end, 0);
        let dst = data
            .get_mut(start..end)
            .ok_or(Error::Protocol("frame too large"))?;
        recv.read_exact_chunk(dst).await?;
    }
    Ok(Some(data))
}

/// Read one frame of at most `max` bytes. Returns `None` if the stream
/// ended cleanly before a new frame began.
pub async fn read_frame(recv: &mut quinn::RecvStream, max: usize) -> Result<Option<Vec<u8>>> {
    read_frame_from(recv, max).await
}

/// Read one frame that must be present.
pub async fn expect_frame(recv: &mut quinn::RecvStream, max: usize) -> Result<Vec<u8>> {
    read_frame(recv, max)
        .await?
        .ok_or(Error::Protocol("stream ended early"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    struct MockReader {
        bytes: Vec<u8>,
        pos: usize,
        chunks_requested: Vec<usize>,
    }

    impl MockReader {
        fn new(bytes: Vec<u8>) -> Self {
            Self {
                bytes,
                pos: 0,
                chunks_requested: Vec::new(),
            }
        }
    }

    impl FrameReader for MockReader {
        async fn read_header_byte(&mut self) -> Result<Option<u8>> {
            let Some(&b) = self.bytes.get(self.pos) else {
                return Ok(None);
            };
            self.pos += 1;
            Ok(Some(b))
        }

        async fn read_exact_chunk(&mut self, dst: &mut [u8]) -> Result<()> {
            self.chunks_requested.push(dst.len());
            let end = self.pos + dst.len();
            let Some(src) = self.bytes.get(self.pos..end) else {
                return Err(Error::from(quinn::ReadExactError::FinishedEarly(
                    self.bytes.len() - self.pos,
                )));
            };
            dst.copy_from_slice(src);
            self.pos = end;
            Ok(())
        }
    }

    #[tokio::test]
    async fn read_frame_handles_eof_empty_and_chunked_payloads() {
        let mut eof = MockReader::new(Vec::new());
        assert!(read_frame_from(&mut eof, 1024).await.unwrap().is_none());

        let mut empty = MockReader::new(encode_length(0));
        assert_eq!(
            read_frame_from(&mut empty, 0).await.unwrap(),
            Some(Vec::new())
        );
        assert!(empty.chunks_requested.is_empty());

        let exact_payload: Vec<u8> = (0..FRAME_READ_CHUNK).map(|i| (i % 251) as u8).collect();
        let mut exact_wire = encode_length(exact_payload.len());
        exact_wire.extend_from_slice(&exact_payload);
        let mut exact = MockReader::new(exact_wire);
        assert_eq!(
            read_frame_from(&mut exact, 1024 * 1024).await.unwrap(),
            Some(exact_payload)
        );
        assert_eq!(exact.chunks_requested, vec![FRAME_READ_CHUNK]);

        let big_len = 3 * FRAME_READ_CHUNK + 8192;
        let big_payload: Vec<u8> = (0..big_len).map(|i| (i % 251) as u8).collect();
        let mut big_wire = encode_length(big_payload.len());
        big_wire.extend_from_slice(&big_payload);
        let mut big = MockReader::new(big_wire);
        assert_eq!(
            read_frame_from(&mut big, 1024 * 1024).await.unwrap(),
            Some(big_payload)
        );
        assert_eq!(big.chunks_requested, vec![65536, 65536, 65536, 8192]);

        let over_pow2_len = 1024 * 1024 + 16;
        let over_pow2_payload: Vec<u8> = (0..over_pow2_len).map(|i| (i % 251) as u8).collect();
        let mut over_pow2_wire = encode_length(over_pow2_payload.len());
        over_pow2_wire.extend_from_slice(&over_pow2_payload);
        let mut over_pow2 = MockReader::new(over_pow2_wire);
        let got = read_frame_from(&mut over_pow2, over_pow2_len)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got, over_pow2_payload);
        assert_eq!(got.capacity(), over_pow2_len);
    }

    #[tokio::test]
    async fn read_frame_bounds_allocation_on_truncated_and_invalid_headers() {
        let truncated_16m = encode_length(16 * 1024 * 1024);
        let mut reader = MockReader::new(truncated_16m);
        let err = read_frame_from(&mut reader, 16 * 1024 * 1024 + 64)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Protocol("stream ended early")),
            "unexpected error: {err:?}"
        );
        assert_eq!(err.cause(), crate::error::Cause::ConnectionLost);
        assert_eq!(reader.chunks_requested, vec![FRAME_READ_CHUNK]);

        let mut bad_varint = MockReader::new(vec![0x80]);
        let err = read_frame_from(&mut bad_varint, 1024).await.unwrap_err();
        assert!(
            matches!(err, Error::Protocol("stream ended inside a frame")),
            "unexpected error: {err:?}"
        );

        let mut zero_max = MockReader::new(encode_length(1));
        let err = read_frame_from(&mut zero_max, 0).await.unwrap_err();
        assert!(
            matches!(err, Error::Protocol("frame too large")),
            "unexpected error: {err:?}"
        );
        assert!(zero_max.chunks_requested.is_empty());

        let mut oversize = MockReader::new(encode_length(2048));
        let err = read_frame_from(&mut oversize, 1024).await.unwrap_err();
        assert!(
            matches!(err, Error::Protocol("frame too large")),
            "unexpected error: {err:?}"
        );
        assert!(oversize.chunks_requested.is_empty());
    }
}
