//! The TV's side of a connection: whole messages over the length-prefixed framing.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::VecDeque;
use std::marker::PhantomData;

use androidtv_remote::Error;
use androidtv_remote::framing::{FrameDecoder, encode};
use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;

/// Size of one read from the connection.
const READ_SIZE: usize = 8 * 1024;

/// The TV's side of a connection: messages of type `In` from the client and `Out` to it over the
/// length-prefixed framing, with the protocol crate's own decoder and encoder. Pairing uses one
/// type both ways; the remote service has `ClientMessage` in and `ServerMessage` out.
pub struct Wire<In, Out = In> {
    stream: TlsStream<TcpStream>,
    decoder: FrameDecoder,
    frames: VecDeque<Bytes>,
    _message: PhantomData<(In, Out)>,
}

impl<In, Out> std::fmt::Debug for Wire<In, Out> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wire")
            .field("frames", &self.frames.len())
            .finish_non_exhaustive()
    }
}

impl<In: prost::Message + Default, Out: prost::Message> Wire<In, Out> {
    /// Takes over an accepted connection.
    #[must_use]
    pub fn new(stream: TlsStream<TcpStream>) -> Self {
        Self {
            stream,
            decoder: FrameDecoder::new(),
            frames: VecDeque::new(),
            _message: PhantomData,
        }
    }

    /// Sends one message.
    ///
    /// # Errors
    ///
    /// The error of the write.
    pub async fn send(&mut self, msg: Out) -> Result<(), std::io::Error> {
        self.stream.write_all(&encode(&msg)).await
    }

    /// Writes bytes as they are: a frame that is not a valid message, for example.
    ///
    /// # Errors
    ///
    /// The error of the write.
    pub async fn send_raw(&mut self, bytes: &[u8]) -> Result<(), std::io::Error> {
        self.stream.write_all(bytes).await
    }

    /// Ends the connection cleanly, with `close_notify`.
    pub async fn close(mut self) {
        let _ = self.stream.shutdown().await;
    }

    /// The next message, `None` when the client closed the connection, an error when the bytes
    /// are not a message.
    ///
    /// Cancel safe: a message that was read and not returned is returned by the next call.
    pub async fn next(&mut self) -> Option<Result<In, Error>> {
        let mut buf = vec![0u8; READ_SIZE];
        while self.frames.is_empty() {
            match self.stream.read(&mut buf).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => match self.decoder.decode(&buf[..n]) {
                    Ok(frames) => self.frames.extend(frames),
                    Err(error) => return Some(Err(error)),
                },
            }
        }
        let frame = self.frames.pop_front()?;
        Some(In::decode(frame).map_err(|e| Error::Protocol(e.to_string())))
    }
}
