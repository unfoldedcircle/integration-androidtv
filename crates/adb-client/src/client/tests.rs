//! Tests of the Tokio layer against a scripted TV: a TCP listener on the loopback interface
//! whose side of the conversation is written out in each test, with the crate's own messages.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Time: the tests run on the real clock, since the bytes of a socket do not follow a paused
//! one: a paused clock runs ahead to the next limit whenever the tasks wait, also for bytes
//! that are on their way. Where a limit has to pass, [`skip`] pauses the clock, advances it by
//! the limit and resumes it, so no test waits for one.

use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use bytes::BytesMut;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};

use super::*;
use crate::core::connection::ANSWER_TIMEOUT;
use crate::core::file::command_line;
use crate::core::liveness::{IDLE_LIMIT, ROUND_TRIP_AFTER};
use crate::core::message::{
    AUTH_PUBLIC_KEY, AUTH_SIGNATURE, AUTH_TOKEN, Command as Wire, Decoder, MAX_BODY, Message,
    VERSION,
};
use crate::core::shell::{PacketKind, encode_packet, stdin_packets};
use crate::core::stream::MAX_STREAMS;
use crate::{Authorisation, ErrorKind, NameError};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("../../tests/data/rsa-2048-test-key.pem");
const NAME: &str = "remote@test";
const TOKEN: Token = [7; 20];
const OTHER_TOKEN: Token = [0xa5; 20];
/// The description of a TV with Android 11.
const DEVICE: &[u8] = b"device::ro.product.name=sabrina;ro.product.model=Chromecast;\
ro.product.device=sabrina;features=shell_v2,cmd,stat_v2";
const HOST: &str = "127.0.0.1";
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);

fn key() -> Key {
    Key::from_pem(KEY).expect("the test key")
}

fn options() -> Options {
    Options::new(key())
}

fn limits() -> CommandLimits {
    CommandLimits::default()
}

/// The future's output, or the failure of a test that hangs.
async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// Runs the caller's side and the TV's side of a conversation together.
async fn both<A, B>(a: impl Future<Output = A>, b: impl Future<Output = B>) -> (A, B) {
    within(async { tokio::join!(a, b) }).await
}

/// Lets `time` pass at once.
async fn skip(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

/// Polls a future once without letting another task run. `None` if it waits: a request is then
/// in the queue of the connection's task, which has not seen it yet.
async fn poll_once<F: Future>(future: &mut Pin<Box<F>>) -> Option<F::Output> {
    std::future::poll_fn(|cx| match future.as_mut().poll(cx) {
        Poll::Ready(output) => Poll::Ready(Some(output)),
        Poll::Pending => Poll::Ready(None),
    })
    .await
}

/// A request that was made and waits for its answer.
async fn asked<F: Future>(future: F) -> Pin<Box<F>> {
    let mut future = Box::pin(future);
    assert!(poll_once(&mut future).await.is_none(), "answered at once");
    future
}

/// One packet of `shell_v2`.
fn packet(kind: PacketKind, data: &[u8]) -> Vec<u8> {
    let mut out = BytesMut::new();
    encode_packet(kind, data, &mut out);
    out.to_vec()
}

fn stdout(data: &'static [u8]) -> CommandEvent {
    CommandEvent::Output {
        channel: Channel::Stdout,
        data: Bytes::from_static(data),
    }
}

async fn listen() -> (TcpListener, u16) {
    let listener = TcpListener::bind((HOST, 0)).await.expect("binds");
    let port = listener.local_addr().expect("an address").port();
    (listener, port)
}

/// The numbers of a stream: the client's, and the TV's.
#[derive(Debug, Clone, Copy)]
struct Numbers {
    local: u32,
    remote: u32,
}

/// The TV's side of a connection.
struct Tv {
    stream: TcpStream,
    decoder: Decoder,
}

impl Tv {
    async fn accept(listener: &TcpListener) -> Self {
        let (stream, _) = within(listener.accept()).await.expect("accepts");
        Self {
            stream,
            decoder: Decoder::new(MAX_BODY),
        }
    }

    /// The next message of the client, whatever it is.
    async fn read_any(&mut self) -> Message {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(message) = self.decoder.next_message().expect("a message") {
                return message;
            }
            let n = within(self.stream.read(&mut buf)).await.expect("reads");
            assert_ne!(n, 0, "the client closed the connection");
            self.decoder.push(&buf[..n]);
        }
    }

    /// The next message of the client. A liveness round trip is answered and not returned.
    async fn read(&mut self) -> Message {
        loop {
            let message = self.read_any().await;
            if message.command == Wire::Open && &message.body[..] == b"ping:\0" {
                self.send(Wire::Clse, 0, message.arg0, b"").await;
                continue;
            }
            return message;
        }
    }

    /// The client closed the connection, and sent nothing before.
    async fn ended(&mut self) {
        let mut buf = [0u8; 64];
        assert_eq!(self.decoder.buffered(), 0, "bytes of the client are left");
        match within(self.stream.read(&mut buf)).await {
            Ok(0) | Err(_) => {}
            Ok(n) => panic!("the client sent {n} bytes"),
        }
    }

    async fn send(&mut self, command: Wire, arg0: u32, arg1: u32, body: &[u8]) {
        let bytes = Message::new(command, arg0, arg1, body.to_vec())
            .encode(MAX_BODY, false)
            .expect("encodes");
        self.stream.write_all(&bytes).await.expect("writes");
    }

    /// Reads the client's connection message and opens the connection without authorisation.
    async fn greet(&mut self) {
        let hello = self.read_any().await;
        assert_eq!((hello.command, hello.arg0), (Wire::Cnxn, VERSION));
        assert_eq!(hello.arg1 as usize, MAX_BODY);
        assert_eq!(&hello.body[..], b"host::features=shell_v2,cmd");
        self.connect().await;
    }

    /// The TV's connection message.
    async fn connect(&mut self) {
        self.send(Wire::Cnxn, VERSION, MAX_BODY as u32, DEVICE)
            .await;
    }

    /// Reads the client's request to open a stream, without an answer: the stream's numbers and
    /// its destination.
    async fn asked_to_open(&mut self) -> (Numbers, String) {
        let open = self.read().await;
        assert_eq!((open.command, open.arg1), (Wire::Open, 0), "{open:?}");
        let (zero, destination) = open.body.split_last().expect("a destination");
        assert_eq!(*zero, 0);
        let numbers = Numbers {
            local: open.arg0,
            remote: open.arg0 + 100,
        };
        let destination = String::from_utf8(destination.to_vec()).expect("text");
        (numbers, destination)
    }

    /// Reads the client's request to open a stream and opens it.
    async fn open(&mut self) -> (Numbers, String) {
        let (numbers, destination) = self.asked_to_open().await;
        self.okay(numbers).await;
        (numbers, destination)
    }

    async fn okay(&mut self, stream: Numbers) {
        self.send(Wire::Okay, stream.remote, stream.local, b"")
            .await;
    }

    async fn data(&mut self, stream: Numbers, body: &[u8]) {
        self.send(Wire::Wrte, stream.remote, stream.local, body)
            .await;
    }

    async fn close(&mut self, stream: Numbers) {
        self.send(Wire::Clse, stream.remote, stream.local, b"")
            .await;
    }

    /// The next message of the client, which has to be `command` on `stream`.
    async fn expect(&mut self, command: Wire, stream: Numbers) -> Message {
        let message = self.read().await;
        assert_eq!(
            (message.command, message.arg0, message.arg1),
            (command, stream.local, stream.remote),
            "{message:?}"
        );
        message
    }

    /// Plays a short command to its end: the TV starts `command`, reads the end of standard
    /// input, writes `output` and exits with `code`. Every message of the client in between has
    /// to be about this stream.
    async fn run(&mut self, command: &str, output: &[u8], code: u8) {
        let (stream, destination) = self.open().await;
        assert_eq!(destination, format!("shell,v2,raw:{command}"));
        let input = self.expect(Wire::Wrte, stream).await;
        assert_eq!(&input.body[..], packet(PacketKind::CloseStdin, b""));
        self.okay(stream).await;
        let body = [
            packet(PacketKind::Stdout, output),
            packet(PacketKind::Exit, &[code]),
        ]
        .concat();
        self.data(stream, &body).await;
        self.expect(Wire::Clse, stream).await;
    }
}

/// A connection a TV with `shell_v2` opened without authorisation.
async fn connected() -> (Client, Tv) {
    let (listener, port) = listen().await;
    let (client, tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        tv.greet().await;
        tv
    })
    .await;
    (client.expect("connects"), tv)
}

/// A long-running command the TV started.
async fn started(client: &Client, tv: &mut Tv, command: &str) -> (CommandStream, Numbers) {
    let (stream, (numbers, destination)) = both(client.start(command), tv.open()).await;
    assert_eq!(destination, format!("shell,v2,raw:{command}"));
    (stream.expect("starts"), numbers)
}

/// The connection still works: a short command runs.
async fn still_open(client: &Client, tv: &mut Tv) {
    let (output, ()) = both(
        client.shell("echo hello", limits()),
        tv.run("echo hello", b"hello\n", 0),
    )
    .await;
    assert_eq!(output.expect("an output").stdout, b"hello\n");
}

// ---- 4.1: connecting ----

#[tokio::test]
async fn a_tv_without_authorisation_opens_the_connection() {
    let (client, _tv) = connected().await;
    let info = client.info();
    assert_eq!(info.version, VERSION);
    assert_eq!(info.max_body, MAX_BODY);
    assert_eq!(info.authorisation, Authorisation::NotAsked);
    assert_eq!(info.description.model.as_deref(), Some("Chromecast"));
    assert!(info.description.has_feature("shell_v2"));
}

#[tokio::test]
async fn nothing_listening_is_a_failed_connection() {
    let (listener, port) = listen().await;
    drop(listener);
    let error = within(Client::connect(HOST, port, options()))
        .await
        .expect_err("refused");
    assert_eq!(error, Error::Io(std::io::ErrorKind::ConnectionRefused));
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
}

/// No address is known to take a connection and never answer it, on every host the tests run
/// on, so the limit is tried on the function that connects, with a connection that is never
/// made.
#[tokio::test(start_paused = true)]
async fn a_tcp_connection_not_made_within_the_limit_is_a_failed_connection() {
    let start = Instant::now();
    let error = establish(std::future::pending(), CONNECT_TIMEOUT)
        .await
        .expect_err("not made");
    assert_eq!(error, Error::Timeout(CONNECT_TIMEOUT, "connecting"));
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
    assert_eq!(start.elapsed(), Duration::from_secs(10));
    // The caller's limit.
    let limit = Duration::from_secs(3);
    let error = establish(std::future::pending(), limit)
        .await
        .expect_err("not made");
    assert_eq!(error, Error::Timeout(limit, "connecting"));
    assert_eq!(start.elapsed(), Duration::from_secs(13));
    assert_eq!(options().connect_timeout, CONNECT_TIMEOUT);
}

#[tokio::test]
async fn small_writes_are_not_delayed() {
    let (listener, port) = listen().await;
    let stream = within(establish(TcpStream::connect((HOST, port)), CONNECT_TIMEOUT))
        .await
        .expect("connects");
    assert!(stream.nodelay().expect("the option"));
    drop(listener);
}

#[tokio::test]
async fn no_first_answer_within_10_s_is_a_failed_connection() {
    let (listener, port) = listen().await;
    let (result, _tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        assert_eq!(tv.read_any().await.command, Wire::Cnxn);
        skip(ANSWER_TIMEOUT).await;
        tv
    })
    .await;
    let error = result.expect_err("no answer");
    assert_eq!(
        error,
        Error::Timeout(ANSWER_TIMEOUT, "waiting for the TV's first answer")
    );
    assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
}

#[tokio::test]
async fn the_tv_s_token_is_signed_and_a_known_key_opens_the_connection() {
    let (listener, port) = listen().await;
    let (client, mut tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        assert_eq!(tv.read_any().await.command, Wire::Cnxn);
        tv.send(Wire::Auth, AUTH_TOKEN, 0, &TOKEN).await;
        // The signature is made on a blocking thread and comes back to the task.
        let answer = tv.read_any().await;
        assert_eq!((answer.command, answer.arg0), (Wire::Auth, AUTH_SIGNATURE));
        assert_eq!(
            &answer.body[..],
            key().sign_token(&TOKEN).expect("a signature")
        );
        tv.connect().await;
        tv
    })
    .await;
    let client = client.expect("connects");
    assert_eq!(client.info().authorisation, Authorisation::KnownKey);
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_key_the_tv_does_not_know_is_not_authorised_and_not_offered() {
    let (listener, port) = listen().await;
    let (result, mut tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        assert_eq!(tv.read_any().await.command, Wire::Cnxn);
        tv.send(Wire::Auth, AUTH_TOKEN, 0, &TOKEN).await;
        assert_eq!(tv.read_any().await.arg0, AUTH_SIGNATURE);
        tv.send(Wire::Auth, AUTH_TOKEN, 0, &OTHER_TOKEN).await;
        tv
    })
    .await;
    let error = result.expect_err("not authorised");
    assert_eq!(error, Error::NotAuthorised);
    assert_eq!(error.kind(), ErrorKind::NotAuthorised);
    // No public key, so no dialog.
    tv.ended().await;
}

/// The TV's side up to the offer of the key.
async fn offered(listener: &TcpListener) -> Tv {
    let mut tv = Tv::accept(listener).await;
    assert_eq!(tv.read_any().await.command, Wire::Cnxn);
    tv.send(Wire::Auth, AUTH_TOKEN, 0, &TOKEN).await;
    assert_eq!(tv.read_any().await.arg0, AUTH_SIGNATURE);
    tv.send(Wire::Auth, AUTH_TOKEN, 0, &OTHER_TOKEN).await;
    let offer = tv.read_any().await;
    assert_eq!((offer.command, offer.arg0), (Wire::Auth, AUTH_PUBLIC_KEY));
    let mut public_form = key().public_form(NAME).expect("a public form").into_bytes();
    public_form.push(0);
    assert_eq!(&offer.body[..], public_form);
    tv
}

#[tokio::test]
async fn an_offered_key_the_user_allows_opens_the_connection() {
    let (listener, port) = listen().await;
    let options = options()
        .offer_key(NAME, Duration::from_secs(30))
        .expect("an offer");
    let (client, _tv) = both(Client::connect(HOST, port, options), async {
        let mut tv = offered(&listener).await;
        tv.connect().await;
        tv
    })
    .await;
    let client = client.expect("connects");
    assert_eq!(client.info().authorisation, Authorisation::KeyConfirmed);
}

#[tokio::test]
async fn an_offered_key_nobody_allows_is_not_confirmed() {
    let (listener, port) = listen().await;
    let wait = Duration::from_secs(30);
    let options = options().offer_key(NAME, wait).expect("an offer");
    let (result, _tv) = both(Client::connect(HOST, port, options), async {
        let tv = offered(&listener).await;
        skip(wait).await;
        tv
    })
    .await;
    let error = result.expect_err("not confirmed");
    assert_eq!(error, Error::NotConfirmed(wait));
    assert_eq!(error.kind(), ErrorKind::NotConfirmed);
}

#[test]
fn an_offer_that_is_not_allowed_is_refused_with_the_options() {
    let error = options()
        .offer_key("a name", Duration::from_secs(30))
        .expect_err("a space");
    assert_eq!(error, Error::Name(NameError::NotAllowed));
    let error = options()
        .offer_key(NAME, Duration::from_secs(60 * 60 + 1))
        .expect_err("too long");
    assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}");
    assert!(options().offer.is_none());
}

#[tokio::test]
async fn a_tv_that_asks_for_tls_is_told_apart() {
    let (listener, port) = listen().await;
    let (result, mut tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        assert_eq!(tv.read_any().await.command, Wire::Cnxn);
        tv.send(Wire::Stls, VERSION, 0, b"").await;
        tv
    })
    .await;
    assert_eq!(result.expect_err("TLS"), Error::TlsRequired);
    tv.ended().await;
}

#[tokio::test]
async fn dropping_the_attempt_closes_the_connection() {
    let (listener, port) = listen().await;
    let mut tv = within(async {
        tokio::select! {
            result = Client::connect(HOST, port, options()) => panic!("ended: {result:?}"),
            tv = async {
                let mut tv = Tv::accept(&listener).await;
                assert_eq!(tv.read_any().await.command, Wire::Cnxn);
                tv
            } => tv,
        }
    })
    .await;
    tv.ended().await;
}

// ---- 4.1: the end of a connection ----

#[tokio::test]
async fn the_end_of_file_of_the_tv_is_a_lost_connection() {
    let (client, mut tv) = connected().await;
    let (mut command, _) = started(&client, &mut tv, "logcat").await;
    let short = asked(client.shell("sleep 60", limits())).await;
    tv.asked_to_open().await;
    drop(tv);
    let lost = Error::Lost(Box::new(Error::ConnectionClosed));
    assert_eq!(within(client.closed()).await, lost);
    assert_eq!(lost.kind(), ErrorKind::Lost);
    // Every request and every stream ends with the reason, and so does a later request.
    assert_eq!(within(short).await, Err(lost.clone()));
    assert_eq!(within(command.recv()).await, Err(lost.clone()));
    assert_eq!(command.write("x").await, Err(lost.clone()));
    assert_eq!(client.shell("id", limits()).await, Err(lost.clone()));
    assert_eq!(within(client.closed()).await, lost);
}

#[tokio::test]
async fn silence_ends_the_connection_as_lost() {
    let (client, _tv) = connected().await;
    skip(IDLE_LIMIT).await;
    let reason = within(client.closed()).await;
    assert_eq!(reason, Error::Idle(IDLE_LIMIT));
    assert_eq!(reason.kind(), ErrorKind::Lost);
}

/// A connection whose socket takes no more: the TV stopped reading, and the client writes more
/// than the buffers of the sockets hold. Returns the streams with the writes that wait.
///
/// The buffers are made small where the system allows it; macOS still takes about 400 KiB, so
/// every stream of the connection writes one message of the largest size, 2 MiB together.
async fn stalled() -> (
    Client,
    Tv,
    Vec<RawStream>,
    Vec<JoinHandle<Result<(), Error>>>,
) {
    let socket = TcpSocket::new_v4().expect("a socket");
    socket.set_recv_buffer_size(4096).expect("a buffer size");
    socket
        .bind((std::net::Ipv4Addr::LOCALHOST, 0).into())
        .expect("binds");
    let listener = socket.listen(1).expect("listens");
    let address = listener.local_addr().expect("an address");
    let socket = TcpSocket::new_v4().expect("a socket");
    socket.set_send_buffer_size(4096).expect("a buffer size");
    let (stream, mut tv) = both(socket.connect(address), Tv::accept(&listener)).await;
    let stream = stream.expect("connects");
    let (client, ()) = both(Client::over(stream, options()), tv.greet()).await;
    let client = client.expect("connects");
    let mut streams = Vec::new();
    for _ in 0..MAX_STREAMS {
        let (raw, _) = both(client.open("sink:"), tv.open()).await;
        streams.push(raw.expect("opens"));
    }
    let writes = streams
        .iter()
        .map(|raw| {
            let writer = raw.writer();
            tokio::spawn(async move { writer.write(vec![0u8; MAX_BODY]).await })
        })
        .collect();
    // The TV reads nothing from here on. On the real clock, until the sockets are full and the
    // task waits for the one it writes to.
    tokio::time::sleep(Duration::from_millis(200)).await;
    (client, tv, streams, writes)
}

#[tokio::test]
async fn a_write_the_socket_does_not_take_for_10_s_ends_the_connection_as_lost() {
    let (client, _tv, mut streams, writes) = stalled().await;
    skip(WRITE_TIMEOUT).await;
    let reason = within(client.closed()).await;
    let stalled = Error::Lost(Box::new(Error::WriteStalled(WRITE_TIMEOUT)));
    assert_eq!(reason, stalled);
    assert_eq!(reason.kind(), ErrorKind::Lost);
    // Every write and every stream ends with the reason, whether its message was sent or not.
    for write in writes {
        assert_eq!(within(write).await.expect("joins"), Err(stalled.clone()));
    }
    for stream in &mut streams {
        assert_eq!(within(stream.recv()).await, Err(stalled.clone()));
    }
}

#[tokio::test]
async fn close_ends_requests_and_streams_as_closed_and_sends_nothing() {
    let (client, mut tv) = connected().await;
    let requests = client.requests();
    let (mut command, _) = started(&client, &mut tv, "logcat").await;
    let short = asked(requests.shell("sleep 60", limits())).await;
    tv.asked_to_open().await;
    within(client.close()).await;
    assert_eq!(Error::Closed.kind(), ErrorKind::Closed);
    assert_eq!(within(short).await, Err(Error::Closed));
    assert_eq!(within(command.recv()).await, Err(Error::Closed));
    // The end is told again.
    assert_eq!(within(command.recv()).await, Err(Error::Closed));
    assert_eq!(command.write("x").await, Err(Error::Closed));
    assert_eq!(requests.shell("id", limits()).await, Err(Error::Closed));
    assert!(requests.start("logcat").await.is_err());
    tv.ended().await;
}

#[tokio::test]
async fn dropping_the_client_during_a_command_ends_it_as_closed() {
    let (client, mut tv) = connected().await;
    let requests = client.requests();
    let short = asked(requests.shell("sleep 60", limits())).await;
    tv.asked_to_open().await;
    drop(client);
    assert_eq!(within(short).await, Err(Error::Closed));
    assert_eq!(requests.shell("id", limits()).await, Err(Error::Closed));
    // The socket is closed at once, without a message.
    tv.ended().await;
}

#[tokio::test]
async fn dropping_the_client_while_the_socket_takes_no_write_ends_the_connection_at_once() {
    let (client, _tv, _streams, writes) = stalled().await;
    let dropped = std::time::Instant::now();
    drop(client);
    for write in writes {
        assert_eq!(within(write).await.expect("joins"), Err(Error::Closed));
    }
    // Not after the limit of a write.
    assert!(dropped.elapsed() < WRITE_TIMEOUT / 2);
}

// ---- 4.1: the queue of requests ----

#[tokio::test]
async fn a_request_beyond_the_16_that_wait_is_busy() {
    let (client, mut tv) = connected().await;
    let mut waiting = Vec::new();
    let mut refused = Vec::new();
    // All of them are made before the task runs again.
    for _ in 0..REQUEST_QUEUE + 4 {
        let mut request = Box::pin(client.shell("sleep 60", limits()));
        match poll_once(&mut request).await {
            None => waiting.push(request),
            Some(result) => refused.push(result),
        }
    }
    assert_eq!(waiting.len(), REQUEST_QUEUE);
    assert_eq!(refused.len(), 4);
    for result in refused {
        assert_eq!(result, Err(Error::Busy("too many requests wait")));
    }
    // The task takes them: the core opens as many streams as it allows and refuses the others.
    for _ in 0..MAX_STREAMS {
        tv.asked_to_open().await;
    }
    let mut busy = 0;
    for request in &mut waiting {
        if let Some(result) = poll_once(request).await {
            assert!(matches!(result, Err(Error::Busy(_))), "{result:?}");
            busy += 1;
        }
    }
    assert_eq!(busy, REQUEST_QUEUE - MAX_STREAMS);
    // Given up, the places are free again: of the queue and of the streams.
    drop(waiting);
    still_open(&client, &mut tv).await;
}

// ---- 4.2: the caller's requests ----

#[tokio::test]
async fn a_short_command_returns_its_output_and_exit_code() {
    let (client, mut tv) = connected().await;
    let (output, ()) = both(client.shell("ls /nothing", limits()), async {
        let (stream, destination) = tv.open().await;
        assert_eq!(destination, "shell,v2,raw:ls /nothing");
        tv.expect(Wire::Wrte, stream).await;
        tv.okay(stream).await;
        let body = [
            packet(PacketKind::Stdout, b"total 0\n"),
            packet(PacketKind::Stderr, b"ls: /nothing: No such file\n"),
            packet(PacketKind::Exit, &[3]),
        ]
        .concat();
        tv.data(stream, &body).await;
        tv.expect(Wire::Clse, stream).await;
    })
    .await;
    let output = output.expect("an output");
    assert_eq!(output.stdout, b"total 0\n");
    assert_eq!(output.stderr, b"ls: /nothing: No such file\n");
    assert_eq!(output.exit_code, Some(3));
    assert!(output.separated && !output.cut);
}

#[tokio::test]
async fn a_short_command_that_does_not_end_is_no_answer_and_the_connection_stays() {
    let (client, mut tv) = connected().await;
    let limits = CommandLimits {
        time: Duration::from_secs(3),
        ..limits()
    };
    let (result, stream) = both(client.shell("sleep 60", limits), async {
        let (stream, _) = tv.open().await;
        tv.expect(Wire::Wrte, stream).await;
        skip(limits.time).await;
        stream
    })
    .await;
    assert_eq!(result, Err(Error::NoAnswer(limits.time, "a command")));
    tv.expect(Wire::Clse, stream).await;
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_request_the_core_refuses_is_answered_and_the_connection_stays() {
    let (client, mut tv) = connected().await;
    let error = client.shell("  ", limits()).await.expect_err("empty");
    assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}");
    let error = client.start("").await.expect_err("empty");
    assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}");
    let error = client
        .write_file("/data/local/tmp/a b", 0o644, "x")
        .await
        .expect_err("a space");
    assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}");
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_long_running_command_delivers_its_output_and_takes_input() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "cat").await;
    assert!(command.separated());
    // Standard input, done when the TV acknowledged it.
    let (written, ()) = both(command.write("a line\n"), async {
        let input = tv.expect(Wire::Wrte, stream).await;
        assert_eq!(&input.body[..], packet(PacketKind::Stdin, b"a line\n"));
        tv.okay(stream).await;
    })
    .await;
    assert_eq!(written, Ok(()));
    // Output and error text of one message, as they arrive.
    let body = [
        packet(PacketKind::Stdout, b"a line\n"),
        packet(PacketKind::Stderr, b"a warning\n"),
    ]
    .concat();
    tv.data(stream, &body).await;
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"a line\n"))));
    let event = within(command.recv()).await;
    let stderr = CommandEvent::Output {
        channel: Channel::Stderr,
        data: Bytes::from_static(b"a warning\n"),
    };
    assert_eq!(event, Ok(Some(stderr)));
    tv.expect(Wire::Okay, stream).await;
    // The end of standard input, from a writer of its own.
    let writer = command.writer();
    let (closed, ()) = both(writer.close_input(), async {
        let input = tv.expect(Wire::Wrte, stream).await;
        assert_eq!(&input.body[..], packet(PacketKind::CloseStdin, b""));
        tv.okay(stream).await;
    })
    .await;
    assert_eq!(closed, Ok(()));
    // The exit code, and the end of the stream.
    tv.data(stream, &packet(PacketKind::Exit, &[0])).await;
    tv.expect(Wire::Okay, stream).await;
    tv.close(stream).await;
    assert_eq!(
        within(command.recv()).await,
        Ok(Some(CommandEvent::Exit(0)))
    );
    assert_eq!(within(command.recv()).await, Ok(None));
    assert_eq!(within(command.recv()).await, Ok(None));
    assert_eq!(writer.write("more").await, Err(Error::StreamClosed));
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_tv_without_shell_v2_gives_combined_output_and_no_exit_code() {
    let (listener, port) = listen().await;
    let (client, mut tv) = both(Client::connect(HOST, port, options()), async {
        let mut tv = Tv::accept(&listener).await;
        assert_eq!(tv.read_any().await.command, Wire::Cnxn);
        // Fire OS 5, with the least a TV may announce.
        let description = b"device::ro.product.name=full_ford;ro.product.model=KFFOWI;\0";
        tv.send(Wire::Cnxn, VERSION, 4096, description).await;
        tv
    })
    .await;
    let client = client.expect("connects");
    assert_eq!(client.info().max_body, 4096);
    let (output, ()) = both(client.shell("id", limits()), async {
        let (stream, destination) = tv.open().await;
        assert_eq!(destination, "shell:id");
        tv.data(stream, b"uid=2000(shell)\r\n").await;
        tv.expect(Wire::Okay, stream).await;
        tv.close(stream).await;
    })
    .await;
    let output = output.expect("an output");
    assert_eq!(output.stdout, b"uid=2000(shell)\r\n");
    assert_eq!(output.exit_code, None);
    assert!(!output.separated);
    // A long-running command is a stream of bytes in both directions.
    let (command, (stream, destination)) = both(client.start("logcat"), tv.open()).await;
    let mut command = command.expect("starts");
    assert_eq!(destination, "shell:logcat");
    assert!(!command.separated());
    tv.data(stream, b"a line\r\n").await;
    assert_eq!(
        within(command.recv()).await,
        Ok(Some(stdout(b"a line\r\n")))
    );
    tv.expect(Wire::Okay, stream).await;
    let (written, ()) = both(command.write("q"), async {
        let input = tv.expect(Wire::Wrte, stream).await;
        assert_eq!(&input.body[..], b"q");
        tv.okay(stream).await;
    })
    .await;
    assert_eq!(written, Ok(()));
    let error = command.close_input().await.expect_err("no shell_v2");
    assert!(matches!(error, Error::NotSupported(_)), "{error:?}");
    tv.close(stream).await;
    assert_eq!(within(command.recv()).await, Ok(None));
    let error = client
        .write_file("/data/local/tmp/x", 0o644, "x")
        .await
        .expect_err("no shell_v2");
    assert!(matches!(error, Error::NotSupported(_)), "{error:?}");
}

#[tokio::test]
async fn a_caller_that_does_not_read_stops_the_tv_on_that_stream_only() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "logcat").await;
    let body = [
        packet(PacketKind::Stdout, b"line 1\n"),
        packet(PacketKind::Stdout, b"line 2\n"),
    ]
    .concat();
    tv.data(stream, &body).await;
    // The caller does not read. Another stream runs to its end meanwhile, and none of the
    // client's messages tells the TV to go on with the first.
    still_open(&client, &mut tv).await;
    // Nor does the first of the two events of the message.
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 1\n"))));
    still_open(&client, &mut tv).await;
    // The last one does.
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 2\n"))));
    tv.expect(Wire::Okay, stream).await;
    // And the next message is delivered.
    tv.data(stream, &packet(PacketKind::Stdout, b"line 3\n"))
        .await;
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 3\n"))));
    tv.expect(Wire::Okay, stream).await;
}

/// A Philips TV in #292: the computer of the client stood still, the helper on the TV ended, and
/// the TV sent the rest of its output without waiting. The command ended, not the connection.
#[tokio::test]
async fn the_rest_of_a_command_that_ended_waits_for_a_slow_reader() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "helper").await;
    let lines: Vec<Vec<u8>> = (0..2 * STREAM_BACKLOG)
        .map(|line| format!("line {line}\n").into_bytes())
        .collect();
    for line in &lines {
        tv.data(stream, &packet(PacketKind::Stdout, line)).await;
    }
    tv.data(stream, &packet(PacketKind::Exit, &[0])).await;
    tv.close(stream).await;
    still_open(&client, &mut tv).await;
    for line in &lines {
        let output = CommandEvent::Output {
            channel: Channel::Stdout,
            data: line.clone().into(),
        };
        assert_eq!(within(command.recv()).await, Ok(Some(output)));
    }
    assert_eq!(
        within(command.recv()).await,
        Ok(Some(CommandEvent::Exit(0)))
    );
    assert_eq!(within(command.recv()).await, Ok(None));
    still_open(&client, &mut tv).await;
}

/// A computer that slept, or a program that was held: the time of the silence has passed when it
/// goes on, and what the TV sent meanwhile waits in the socket.
#[tokio::test]
async fn what_the_tv_sent_during_a_standstill_keeps_the_connection() {
    // Several times: both are ready at once, and it must not be left to chance which counts.
    for _ in 0..20 {
        let (client, mut tv) = connected().await;
        let (mut command, stream) = started(&client, &mut tv, "logcat").await;
        tv.data(stream, &packet(PacketKind::Stdout, b"a line\n"))
            .await;
        // Nothing of this program runs until the bytes have arrived and the time is over.
        std::thread::sleep(Duration::from_millis(5));
        skip(IDLE_LIMIT + Duration::from_secs(1)).await;
        assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"a line\n"))));
        tv.expect(Wire::Okay, stream).await;
        still_open(&client, &mut tv).await;
    }
}

/// The same when the task of the connection has something else to do first: it does not know yet
/// that bytes arrived, since the runtime did not ask the system.
#[tokio::test]
async fn what_the_tv_sent_during_a_standstill_counts_before_anything_else_is_done() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "logcat").await;
    tv.data(stream, &packet(PacketKind::Stdout, b"line 1\n"))
        .await;
    // Taken: the task is woken for it, and has not run yet.
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 1\n"))));
    tv.data(stream, &packet(PacketKind::Stdout, b"line 2\n"))
        .await;
    std::thread::sleep(Duration::from_millis(5));
    skip(IDLE_LIMIT + Duration::from_secs(1)).await;
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 2\n"))));
    tv.expect(Wire::Okay, stream).await;
    tv.expect(Wire::Okay, stream).await;
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn more_than_a_stream_keeps_for_its_reader_ends_the_stream_only() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "logcat").await;
    // Messages without output are not held back by the flow control. A TV that keeps sending
    // them to a caller that does not read fills the stream's queue.
    for _ in 0..STREAM_BACKLOG {
        tv.data(stream, &packet(PacketKind::Exit, &[1])).await;
        tv.expect(Wire::Okay, stream).await;
    }
    tv.data(stream, &packet(PacketKind::Exit, &[1])).await;
    tv.expect(Wire::Okay, stream).await;
    tv.expect(Wire::Clse, stream).await;
    for _ in 0..STREAM_BACKLOG {
        assert_eq!(
            within(command.recv()).await,
            Ok(Some(CommandEvent::Exit(1)))
        );
    }
    assert_eq!(within(command.recv()).await, Err(Error::StreamClosed));
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_raw_stream_carries_bytes_both_ways() {
    let (client, mut tv) = connected().await;
    let (raw, (stream, destination)) = both(client.open("tcp:8080"), tv.open()).await;
    let mut raw = raw.expect("opens");
    assert_eq!(destination, "tcp:8080");
    let (written, ()) = both(raw.write("ping"), async {
        // The bytes as they are, not as a packet.
        let message = tv.expect(Wire::Wrte, stream).await;
        assert_eq!(&message.body[..], b"ping");
        tv.okay(stream).await;
    })
    .await;
    assert_eq!(written, Ok(()));
    tv.data(stream, b"pong").await;
    assert_eq!(
        within(raw.recv()).await,
        Ok(Some(Bytes::from_static(b"pong")))
    );
    tv.expect(Wire::Okay, stream).await;
    // A stream of bytes has no standard input to close.
    let error = raw.writer().close_input().await.expect_err("no command");
    assert!(matches!(error, Error::NotSupported(_)), "{error:?}");
    tv.close(stream).await;
    assert_eq!(within(raw.recv()).await, Ok(None));
    assert_eq!(within(raw.recv()).await, Ok(None));
}

#[tokio::test]
async fn a_destination_the_tv_does_not_have_is_refused_and_the_connection_stays() {
    let (client, mut tv) = connected().await;
    let (result, ()) = both(client.open("nothing:"), async {
        let (stream, _) = tv.asked_to_open().await;
        tv.send(Wire::Clse, 0, stream.local, b"").await;
    })
    .await;
    assert_eq!(result.expect_err("refused"), Error::StreamRefused);
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_file_is_written_as_the_standard_input_of_its_command() {
    let (client, mut tv) = connected().await;
    let path = "/data/local/tmp/helper.dex";
    let content: Vec<u8> = (0..6000u32).map(|i| (i * 7 % 251) as u8).collect();
    let (result, ()) = both(client.write_file(path, 0o644, content.clone()), async {
        let (stream, destination) = tv.open().await;
        let command = command_line(path, 0o644, content.len());
        assert_eq!(destination, format!("shell,v2,raw:{command}"));
        // The content and the end of standard input.
        let input = tv.expect(Wire::Wrte, stream).await;
        assert_eq!(input.body, stdin_packets(&content, MAX_BODY, true));
        tv.okay(stream).await;
        tv.data(stream, &packet(PacketKind::Exit, &[0])).await;
        tv.expect(Wire::Clse, stream).await;
    })
    .await;
    assert_eq!(result, Ok(()));
    // A TV that does not confirm it.
    let (result, ()) = both(client.write_file(path, 0o644, "x"), async {
        let (stream, _) = tv.open().await;
        tv.expect(Wire::Wrte, stream).await;
        tv.okay(stream).await;
        tv.data(stream, &packet(PacketKind::Exit, &[1])).await;
        tv.expect(Wire::Clse, stream).await;
    })
    .await;
    assert_eq!(result, Err(Error::FileNotWritten { exit_code: Some(1) }));
}

#[tokio::test]
async fn the_round_trip_time_is_an_event() {
    let (client, mut tv) = connected().await;
    let mut events = client.events();
    skip(ROUND_TRIP_AFTER).await;
    let (event, ()) = both(events.recv(), async {
        let ping = tv.read_any().await;
        assert_eq!(ping.command, Wire::Open);
        assert_eq!(&ping.body[..], b"ping:\0");
        tv.send(Wire::Clse, 0, ping.arg0, b"").await;
    })
    .await;
    let event = event.expect("an event");
    assert!(matches!(event, ConnectionEvent::RoundTrip(_)), "{event:?}");
    still_open(&client, &mut tv).await;
}

// ---- 4.2: giving up ----

#[tokio::test]
async fn a_short_command_whose_caller_is_gone_is_closed_on_the_tv() {
    let (client, mut tv) = connected().await;
    let short = asked(client.shell("sleep 60", limits())).await;
    let (stream, _) = tv.open().await;
    tv.expect(Wire::Wrte, stream).await;
    drop(short);
    tv.expect(Wire::Clse, stream).await;
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn every_place_of_a_stream_is_free_again_after_its_caller_is_gone() {
    let (client, mut tv) = connected().await;
    for _ in 0..2 {
        let mut waiting = Vec::new();
        for _ in 0..MAX_STREAMS {
            waiting.push(asked(client.shell("sleep 60", limits())).await);
            let (stream, _) = tv.open().await;
            tv.expect(Wire::Wrte, stream).await;
        }
        let error = client.shell("id", limits()).await.expect_err("busy");
        assert!(matches!(error, Error::Busy(_)), "{error:?}");
        drop(waiting);
        for _ in 0..MAX_STREAMS {
            assert_eq!(tv.read().await.command, Wire::Clse);
        }
    }
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_request_given_up_before_the_task_took_it_is_not_sent() {
    let (client, mut tv) = connected().await;
    let first = asked(client.shell("first", limits())).await;
    let file = asked(client.write_file("/data/local/tmp/x", 0o600, "x")).await;
    // The task has not run since.
    drop(first);
    drop(file);
    // The next message of the client is the second command's.
    let (output, ()) = both(client.shell("second", limits()), tv.run("second", b"", 0)).await;
    assert_eq!(output.expect("an output").exit_code, Some(0));
}

#[tokio::test]
async fn a_start_given_up_before_the_tv_answered_closes_the_late_stream() {
    let (client, mut tv) = connected().await;
    let start = asked(client.start("logcat")).await;
    let (stream, _) = tv.asked_to_open().await;
    drop(start);
    // The TV's answer comes late, or just before the task learns that the caller is gone: the
    // stream is closed either way.
    tv.okay(stream).await;
    tv.expect(Wire::Clse, stream).await;
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn an_answer_nobody_takes_closes_the_stream_it_opened() {
    let (client, mut tv) = connected().await;
    let start = asked(client.start("logcat")).await;
    let open = asked(client.open("tcp:8080")).await;
    let (command, _) = tv.open().await;
    let (raw, _) = tv.open().await;
    // The answers wait for their callers, which never look at them.
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(start);
    drop(open);
    let mut closed = [tv.read().await, tv.read().await].map(|message| {
        assert_eq!(message.command, Wire::Clse);
        message.arg0
    });
    closed.sort_unstable();
    assert_eq!(closed, [command.local, raw.local]);
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_dropped_handle_closes_its_stream_on_the_tv() {
    let (client, mut tv) = connected().await;
    let (command, stream) = started(&client, &mut tv, "logcat").await;
    let writer = command.writer();
    drop(command);
    tv.expect(Wire::Clse, stream).await;
    // A writer does not keep the stream.
    assert_eq!(writer.write("x").await, Err(Error::StreamClosed));
    // Closed by name, with output the caller did not read: nothing is acknowledged.
    let (mut command, stream) = started(&client, &mut tv, "logcat").await;
    let body = [
        packet(PacketKind::Stdout, b"read"),
        packet(PacketKind::Stdout, b"unread"),
    ]
    .concat();
    tv.data(stream, &body).await;
    assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"read"))));
    command.close();
    tv.expect(Wire::Clse, stream).await;
    let (raw, (stream, _)) = both(client.open("tcp:8080"), tv.open()).await;
    drop(raw);
    tv.expect(Wire::Clse, stream).await;
    still_open(&client, &mut tv).await;
}

// ---- 4.2: a write on a stream ----

impl Tv {
    /// Lets `time` pass at once on a TV that answers the round trips and nothing else: one that
    /// is silent altogether is a lost connection before the limit of a write.
    async fn answers_only_round_trips(&mut self, client: &Client, time: Duration) {
        let mut events = client.events();
        let mut left = time;
        while left > ROUND_TRIP_AFTER {
            skip(ROUND_TRIP_AFTER).await;
            left -= ROUND_TRIP_AFTER;
            let (event, ()) = both(events.recv(), async {
                let ping = self.read_any().await;
                assert_eq!(&ping.body[..], b"ping:\0");
                self.send(Wire::Clse, 0, ping.arg0, b"").await;
            })
            .await;
            assert!(event.is_ok(), "{event:?}");
        }
        skip(left).await;
    }
}

#[tokio::test]
async fn a_write_the_tv_does_not_acknowledge_for_30_s_ends_its_stream_and_not_the_connection() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "sleep 600").await;
    // A command that does not read its input: the TV takes the message and never says so.
    let (written, ()) = both(command.write("into the void"), async {
        tv.expect(Wire::Wrte, stream).await;
        tv.answers_only_round_trips(&client, STREAM_WRITE_TIMEOUT)
            .await;
    })
    .await;
    let no_answer = Error::NoAnswer(STREAM_WRITE_TIMEOUT, "a write on a stream");
    assert_eq!(written, Err(no_answer.clone()));
    assert_eq!(no_answer.kind(), ErrorKind::NoAnswer);
    // The stream is closed, for its reader with the same reason, and on the TV.
    assert_eq!(within(command.recv()).await, Err(no_answer));
    tv.expect(Wire::Clse, stream).await;
    assert_eq!(command.write("more").await, Err(Error::StreamClosed));
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn the_close_of_standard_input_has_the_limit_of_a_write() {
    let (client, mut tv) = connected().await;
    let (mut command, stream) = started(&client, &mut tv, "sleep 600").await;
    let (closed, ()) = both(command.close_input(), async {
        tv.expect(Wire::Wrte, stream).await;
        tv.answers_only_round_trips(&client, STREAM_WRITE_TIMEOUT)
            .await;
    })
    .await;
    let no_answer = Error::NoAnswer(STREAM_WRITE_TIMEOUT, "a write on a stream");
    assert_eq!(closed, Err(no_answer.clone()));
    assert_eq!(within(command.recv()).await, Err(no_answer));
    tv.expect(Wire::Clse, stream).await;
    still_open(&client, &mut tv).await;
}

#[tokio::test]
async fn a_write_whose_caller_is_gone_is_sent_all_the_same() {
    let (client, mut tv) = connected().await;
    let (command, stream) = started(&client, &mut tv, "cat").await;
    let write = asked(command.write("a line\n")).await;
    drop(write);
    let input = tv.expect(Wire::Wrte, stream).await;
    assert_eq!(&input.body[..], packet(PacketKind::Stdin, b"a line\n"));
    tv.okay(stream).await;
    // The stream goes on.
    let (written, ()) = both(command.write("more\n"), async {
        tv.expect(Wire::Wrte, stream).await;
        tv.okay(stream).await;
    })
    .await;
    assert_eq!(written, Ok(()));
}
