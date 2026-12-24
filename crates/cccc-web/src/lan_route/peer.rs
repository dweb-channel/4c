use super::Lease;
use super::base::Base;
use super::frame::{self, Kind};
use super::streams::Streams;
use crate::AppState;
use anyhow::{Context, Result, anyhow};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use str0m::change::SdpOffer;
use str0m::channel::ChannelId;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

/// Devices on one network answer within milliseconds.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The page pings every few seconds. One that stopped, such as a phone's that went to the
/// background, opens a new route when it is back.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_ADDRESSES: usize = 8;
/// Answers to pings and refusals that wait for the page. Everything else waits its turn.
const MAX_UNSENT: usize = 1024;

/// Answer the page's offer and serve it until either side goes away.
pub(super) async fn start(
    state: AppState,
    base: Base,
    offer: &str,
    addresses: &[IpAddr],
    (lease, ended): (Lease, oneshot::Receiver<()>),
) -> Result<String> {
    let offer = SdpOffer::from_sdp_string(offer).map_err(|_| anyhow!("invalid offer"))?;
    let mut rtc = Rtc::builder().build(Instant::now());
    let mut readers = JoinSet::new();
    let mut sockets = HashMap::new();
    let (received, packets) = mpsc::channel(1024);
    for ip in addresses.iter().take(MAX_ADDRESSES) {
        // An address can disappear while it is being used, as when a VPN disconnects.
        let Ok(socket) = UdpSocket::bind((*ip, 0)).await else {
            continue;
        };
        let local = socket.local_addr()?;
        rtc.add_local_candidate(Candidate::host(local, "udp")?);
        let socket = Arc::new(socket);
        sockets.insert(local, Arc::clone(&socket));
        readers.spawn(read(socket, local, received.clone()));
    }
    if sockets.is_empty() {
        return Err(anyhow!("this computer has no network address to offer"));
    }
    let answer = rtc
        .sdp_api()
        .accept_offer(offer)
        .context("accept offer")?
        .to_sdp_string();
    let mut shutdown = state.shutdown.subscribe();
    let (outgoing, frames) = mpsc::channel(32);
    let peer = Peer {
        rtc,
        sockets,
        channel: None,
        remote: None,
        writes: VecDeque::new(),
        streams: Streams::new(crate::router_for_requests(state), base, outgoing),
    };
    tokio::spawn(async move {
        let _lease = lease;
        let _readers = readers;
        let over = async move {
            tokio::select! {
                _ = shutdown.recv() => {}
                _ = ended => {}
            }
        };
        let end = peer.run(packets, frames, over).await;
        tracing::debug!(end, "LAN route ended");
    });
    Ok(answer)
}

type Packet = (SocketAddr, SocketAddr, Vec<u8>);

async fn read(socket: Arc<UdpSocket>, local: SocketAddr, received: mpsc::Sender<Packet>) {
    let mut buffer = vec![0; 2_000];
    loop {
        match socket.recv_from(&mut buffer).await {
            Ok((length, from)) => {
                if received
                    .send((local, from, buffer[..length].to_vec()))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            // Windows reports a peer's closed port here; the socket itself still works.
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
}

struct Peer {
    rtc: Rtc,
    sockets: HashMap<SocketAddr, Arc<UdpSocket>>,
    channel: Option<ChannelId>,
    /// Where the page's packets come from, once connected.
    remote: Option<SocketAddr>,
    /// Frames the data channel has not accepted yet, in order.
    writes: VecDeque<Vec<u8>>,
    streams: Streams,
}

impl Peer {
    async fn run(
        mut self,
        mut packets: mpsc::Receiver<Packet>,
        mut frames: mpsc::Receiver<Vec<u8>>,
        over: impl Future<Output = ()>,
    ) -> &'static str {
        let mut over = std::pin::pin!(over);
        let mut heard = Instant::now();
        loop {
            if self.write().is_err() {
                return "write failed";
            }
            let wake = match self.drain(&mut heard).await {
                Ok(wake) => wake,
                Err(end) => return end,
            };
            let deadline = heard
                + if self.channel.is_some() {
                    SILENCE_TIMEOUT
                } else {
                    CONNECT_TIMEOUT
                };
            if self.writes.len() > MAX_UNSENT {
                return "the page stopped reading";
            }
            tokio::select! {
                () = &mut over => {
                    // Tell the page, or it would notice only by the silence.
                    self.writes.push_front(frame::encode(0, Kind::Cancel, &[]));
                    let _ = self.write();
                    let _ = self.drain(&mut heard).await;
                    return "ended by the host";
                }
                Some((local, from, bytes)) = packets.recv() => {
                    if let Ok(packet) = Receive::new(Protocol::Udp, from, local, &bytes) {
                        let input = Input::Receive(Instant::now(), packet);
                        if self.rtc.accepts(&input) && self.rtc.handle_input(input).is_err() {
                            return "protocol error";
                        }
                    }
                }
                // Streams wait here while earlier frames are still unsent.
                Some(frame) = frames.recv(), if self.writes.is_empty() => {
                    self.writes.push_back(frame);
                }
                () = tokio::time::sleep_until(wake.min(deadline).into()) => {
                    if Instant::now() >= deadline {
                        return "the page went silent";
                    }
                }
            }
            if self
                .rtc
                .handle_input(Input::Timeout(Instant::now()))
                .is_err()
            {
                return "protocol error";
            }
        }
    }

    fn write(&mut self) -> Result<()> {
        let Some(mut channel) = self.channel.and_then(|id| self.rtc.channel(id)) else {
            return Ok(());
        };
        while let Some(frame) = self.writes.front() {
            if !channel.write(true, frame)? {
                break;
            }
            self.writes.pop_front();
        }
        Ok(())
    }

    async fn drain(&mut self, heard: &mut Instant) -> std::result::Result<Instant, &'static str> {
        loop {
            match self.rtc.poll_output().map_err(|_| "protocol error")? {
                Output::Timeout(wake) => return Ok(wake),
                Output::Transmit(packet) => {
                    self.remote = Some(packet.destination);
                    if let Some(socket) = self.sockets.get(&packet.source) {
                        // Lost packets are the transport's to repeat.
                        let _ = socket.send_to(&packet.contents, packet.destination).await;
                    }
                }
                Output::Event(event) => match event {
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        return Err("disconnected");
                    }
                    Event::ChannelOpen(id, _) if self.channel.is_none() => {
                        self.channel = Some(id);
                        *heard = Instant::now();
                    }
                    Event::ChannelClose(id) if self.channel == Some(id) => {
                        return Err("the page closed it");
                    }
                    Event::ChannelData(data) if self.channel == Some(data.id) => {
                        *heard = Instant::now();
                        let Some((stream, kind, payload)) = frame::decode(&data.data) else {
                            return Err("unknown frame");
                        };
                        if kind == Kind::Ping {
                            // Ahead of queued bodies: a busy route is not a dead one.
                            self.writes
                                .push_front(frame::encode(stream, Kind::Pong, payload));
                        } else if let Some(remote) = self.remote {
                            let refused = self.streams.receive(stream, kind, payload, remote);
                            self.writes.extend(refused);
                        }
                    }
                    _ => {}
                },
            }
        }
    }
}
