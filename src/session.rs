//! Turns captured packets into exporter state.
//!
//! A [`CaptureSession`] is the single place where packets are decoded and routed to the
//! per-account exporters. It reports what happened as [`SessionEvent`]s and leaves the policy
//! (when to stop, what to show the user) to whoever drives it: the CLI or the GUI worker.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use futures::lock::Mutex;
use reliquary::network::command::command_id::{PlayerLoginFinishScRsp, PlayerLoginScRsp};
use reliquary::network::command::{GameCommand, GameCommandError};
use reliquary::network::{ConnectionPacket, GamePacket, GameSniffer, NetworkError, PacketDirection};
use reliquary_archiver::export::fribbels::Export;
use tracing::{info, trace, warn};

use crate::accounts::{Captured, MultiAccountManager};
use crate::capture::Packet;
use crate::capture::datagram::DatagramReader;
use crate::merge::{MessageKey, SourceMerger};
use crate::stall::{STALL_THRESHOLD, StallChange, StallDetector};

/// Something that happened while processing a packet
#[derive(Debug, Clone)]
pub enum SessionEvent {
    ConnectionEstablished,
    Disconnected,
    /// A packet was decoded into this many game packets. Only the window shows the count
    PacketsDecoded(#[cfg_attr(not(feature = "gui"), allow(dead_code))] usize),
    /// The game finished sending its login data
    LoginFinished,
    /// The traffic can't be decrypted, which means the game version is not supported
    DecryptionKeyMissing,
    /// A packet or command could not be decoded, capturing can continue
    DecodeError,
    /// Game traffic keeps arriving but nothing decodes from it, so the capture missed data and
    /// the rest of this connection can't be read. Logging in again starts a fresh connection.
    Stalled,
    /// Commands are being decoded again after [`SessionEvent::Stalled`]
    Recovered,
    /// What the capture learned about an account
    Capture(Captured),
}

/// Decodes packets into commands for the exporters.
///
/// Every capture source gets its own sniffer. Sources often see the same traffic (several network
/// interfaces, pktmon reporting a packet once per component it passes, or pcap and pktmon capturing
/// at once), and a source that misses or mangles a packet would otherwise break decoding for all of
/// them. What the sniffers decode goes through a [`SourceMerger`], so each message reaches the
/// exporters once, from whichever source produced it first.
pub struct CaptureSession {
    datagrams: DatagramReader,
    sniffers: HashMap<u64, GameSniffer>,
    merger: SourceMerger,
    manager: Arc<Mutex<MultiAccountManager>>,
    /// Sources that sent something that isn't game traffic and are ignored from then on
    poisoned_sources: Option<HashSet<u64>>,
    stall: StallDetector,
}

impl CaptureSession {
    /// `poison_sources` makes the session ignore a source for good once it delivers a packet
    /// that can't be parsed, which is what short-lived captures over all network interfaces want.
    pub fn new(manager: Arc<Mutex<MultiAccountManager>>, poison_sources: bool) -> Self {
        Self {
            datagrams: DatagramReader::default(),
            sniffers: HashMap::new(),
            merger: SourceMerger::new(),
            manager,
            poisoned_sources: poison_sources.then(HashSet::new),
            stall: StallDetector::default(),
        }
    }

    pub async fn handle_packet(&mut self, packet: Packet) -> Vec<SessionEvent> {
        let mut events = self.decode_packet(packet).await;

        // Anything that got this far was game traffic, whether or not it decoded
        if !events.is_empty() {
            let change = self.stall.traffic(Instant::now());
            push_stall_change(&mut events, change);
        }

        events
    }

    /// Decodes the packet and routes its commands. Returns no events for packets that aren't game traffic.
    async fn decode_packet(&mut self, packet: Packet) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        let source = packet.source_id;

        if self.poisoned_sources.as_ref().is_some_and(|sources| sources.contains(&source)) {
            // We already know that this source is poisoned, so we can skip it
            return events;
        }

        let datagram = match self.datagrams.read(source, packet.link, &packet.data) {
            Ok(Some(datagram)) => datagram,
            // Part of a datagram, the rest is still to come
            Ok(None) => return events,
            Err(e) => {
                warn!(source, %e);
                self.poison(source);
                events.push(SessionEvent::DecodeError);
                return events;
            }
        };

        let Some(direction) = PacketDirection::from_ports(datagram.source_port, datagram.destination_port) else {
            // Not game traffic, which is expected from sources that don't filter by port
            trace!("ignoring packet with unrelated ports");
            return events;
        };

        let sniffer = self.sniffers.entry(source).or_default();
        let packets = match sniffer.receive_packet(direction, &datagram.payload) {
            Ok(packets) => packets,
            Err(e) => {
                warn!(source, %e);
                events.push(self.network_error_event(e, source));
                return events;
            }
        };

        let now = Instant::now();
        let mut delivered = 0;
        let mut delivered_events = Vec::new();

        for packet in packets {
            let key = match &packet {
                GamePacket::Connection(ConnectionPacket::HandshakeEstablished { conv_id }) => {
                    Some(MessageKey::HandshakeEstablished { conv_id: *conv_id })
                }
                GamePacket::Connection(ConnectionPacket::Disconnected) => Some(MessageKey::Disconnected),
                GamePacket::Commands {
                    conv_id,
                    result: Ok(command),
                } => Some(MessageKey::command(*conv_id, command)),
                // Errors are this source's own, report them as they come
                GamePacket::Commands { result: Err(_), .. } | GamePacket::Connection(_) => None,
            };

            if let Some(key) = key {
                if !self.merger.accept(source, key, now) {
                    // Another source got here first
                    continue;
                }
                delivered += 1;
            }

            self.handle_game_packet(packet, &mut delivered_events).await;
        }

        events.push(SessionEvent::PacketsDecoded(delivered));
        events.append(&mut delivered_events);
        events
    }

    async fn handle_game_packet(&mut self, packet: GamePacket, events: &mut Vec<SessionEvent>) {
        match packet {
            GamePacket::Connection(ConnectionPacket::HandshakeEstablished { conv_id }) => {
                info!(conv_id, "detected connection established");

                // pcap alone misses packets on some machines that pktmon sees
                #[cfg(all(feature = "pcap", feature = "pktmon"))]
                if !crate::elevation::is_admin() {
                    info!("if it gets stuck here for longer than 10 seconds, run the archiver as administrator");
                }
                #[cfg(all(feature = "pcap", windows, not(feature = "pktmon")))]
                info!(
                    "if it gets stuck here for longer than 10 seconds, run the release from https://github.com/IceDynamix/reliquary-archiver/releases/latest as administrator"
                );

                events.push(SessionEvent::ConnectionEstablished);

                let change = self.stall.connection_established(Instant::now());
                push_stall_change(events, change);
            }
            GamePacket::Connection(ConnectionPacket::Disconnected) => {
                info!("detected connection disconnected");
                events.push(SessionEvent::Disconnected);

                let change = self.stall.disconnected();
                push_stall_change(events, change);
            }
            GamePacket::Connection(_) => {}
            GamePacket::Commands {
                conv_id,
                result: Ok(command),
            } => {
                // Any source decoding counts as progress, and only the first copy gets this far
                let change = self.stall.command_decoded(Instant::now());
                push_stall_change(events, change);

                self.handle_command(conv_id, command, events).await;
            }
            GamePacket::Commands { conv_id, result: Err(e) } => {
                warn!(conv_id, %e);
                events.push(command_error_event(&e));
            }
        }
    }

    async fn handle_command(&mut self, conv_id: u32, command: GameCommand, events: &mut Vec<SessionEvent>) {
        if command.command_id == PlayerLoginScRsp {
            info!(conv_id, "detected login start");
        }

        if command.command_id == PlayerLoginFinishScRsp {
            events.push(SessionEvent::LoginFinished);
        }

        // Route command to the correct exporter
        let captured = self.manager.lock().await.read_command(conv_id, command);
        events.extend(captured.into_iter().map(SessionEvent::Capture));
    }

    fn network_error_event(&mut self, error: NetworkError, source_id: u64) -> SessionEvent {
        match error {
            NetworkError::ConnectionPacket(_) => {
                self.poison(source_id);
                SessionEvent::DecodeError
            }
            // Each source decodes on its own, so a KCP error only affects the source it came from
            // and the others carry on
            NetworkError::Kcp(_) => SessionEvent::DecodeError,
            NetworkError::GameCommand(e) => command_error_event(&e),
        }
    }

    /// Ignores a source that sent something that isn't game traffic from now on, if the session does that.
    /// It's not fatal, as all network interfaces are funneled through the same stream and the others carry on
    fn poison(&mut self, source_id: u64) {
        if let Some(sources) = self.poisoned_sources.as_mut() {
            sources.insert(source_id);
            self.sniffers.remove(&source_id);
        }
    }

    /// Whether everything needed for an export of the latest account has been captured
    pub async fn is_initialized(&self) -> bool {
        self.manager
            .lock()
            .await
            .latest_exporter()
            .is_some_and(|exporter| exporter.is_initialized())
    }

    /// Export whatever has been captured for the latest account
    pub async fn export(&self) -> Option<Export> {
        self.manager.lock().await.latest_exporter()?.export()
    }
}

fn push_stall_change(events: &mut Vec<SessionEvent>, change: Option<StallChange>) {
    match change {
        Some(StallChange::Stalled) => {
            warn!(
                "game traffic is still arriving, but nothing could be decoded from it for {} seconds. The capture missed some data, \
                 so the rest of this login can't be read. Log out to the title screen and log back in to capture again.",
                STALL_THRESHOLD.as_secs()
            );
            events.push(SessionEvent::Stalled);
        }
        Some(StallChange::Recovered) => {
            info!("capture is decoding game data again");
            events.push(SessionEvent::Recovered);
        }
        None => {}
    }
}

fn command_error_event(error: &GameCommandError) -> SessionEvent {
    match error {
        // version is not supported, there's no point in capturing
        GameCommandError::DecryptionKeyMissing => SessionEvent::DecryptionKeyMissing,
        // HeaderTooShort/CommandTooShort are structural parse errors.
        // VersionMismatch means the client packet was likely misordered from the server packet,
        // it will be reprocessed after we receive the new session key
        _ => SessionEvent::DecodeError,
    }
}

/// Reads a recorded capture from start to end and exports the account found in it
#[cfg(feature = "gui")]
pub async fn export_from_file(replay: crate::capture::Replay) -> Option<Export> {
    use futures::StreamExt;

    let mut packets = match replay.open() {
        Ok(packets) => packets,
        Err(e) => {
            tracing::error!(%e, "could not read capture file");
            return None;
        }
    };

    let mut session = CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), false);

    while let Some(packet) = packets.next().await {
        match packet {
            Ok(packet) => {
                session.handle_packet(packet).await;
            }
            Err(e) => warn!(%e),
        }

        if session.is_initialized().await {
            info!("finished capturing");
            break;
        }
    }

    session.export().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::datagram::LinkType;
    use crate::capture::datagram::tests::fragments;

    /// An Ethernet/IPv4/UDP frame from the game server carrying `payload`
    fn server_frame(payload: &[u8]) -> Vec<u8> {
        let udp_len = 8 + payload.len() as u16;
        let ip_len = 20 + udp_len;

        let mut frame = Vec::new();
        frame.extend_from_slice(&[0; 12]); // MAC addresses
        frame.extend_from_slice(&0x0800u16.to_be_bytes()); // IPv4
        frame.extend_from_slice(&[0x45, 0]);
        frame.extend_from_slice(&ip_len.to_be_bytes());
        frame.extend_from_slice(&[0, 0, 0, 0, 64, 17, 0, 0]); // id, flags, ttl, UDP, checksum
        frame.extend_from_slice(&[10, 0, 0, 1, 10, 0, 0, 2]); // addresses
        frame.extend_from_slice(&23301u16.to_be_bytes());
        frame.extend_from_slice(&50000u16.to_be_bytes());
        frame.extend_from_slice(&udp_len.to_be_bytes());
        frame.extend_from_slice(&[0, 0]); // checksum
        frame.extend_from_slice(payload);
        frame
    }

    fn handshake_established(conv_id: u32) -> Vec<u8> {
        let mut payload = [0u8; 20];
        payload[..4].copy_from_slice(&0x145u32.to_be_bytes());
        payload[4..8].copy_from_slice(&conv_id.to_be_bytes());
        server_frame(&payload)
    }

    fn disconnected() -> Vec<u8> {
        let mut payload = [0u8; 20];
        payload[..4].copy_from_slice(&404u32.to_be_bytes());
        server_frame(&payload)
    }

    fn session() -> CaptureSession {
        CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), false)
    }

    /// Feeds `data` to the session once per source and collects every event
    async fn from_each_source(session: &mut CaptureSession, sources: &[u64], data: &[u8]) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        for &source_id in sources {
            let packet = Packet {
                source_id,
                link: LinkType::Ethernet,
                data: data.to_vec(),
            };
            events.extend(session.handle_packet(packet).await);
        }
        events
    }

    /// How many of `events` are `event`. Captures aren't compared, these tests don't make any
    fn count(events: &[SessionEvent], event: SessionEvent) -> usize {
        let same = |e: &SessionEvent| match (e, &event) {
            (SessionEvent::PacketsDecoded(a), SessionEvent::PacketsDecoded(b)) => a == b,
            (SessionEvent::Capture(_), _) | (_, SessionEvent::Capture(_)) => false,
            (e, event) => std::mem::discriminant(e) == std::mem::discriminant(event),
        };
        events.iter().filter(|e| same(e)).count()
    }

    #[tokio::test]
    async fn the_same_handshake_from_several_sources_is_reported_once() {
        let mut session = session();

        let events = from_each_source(&mut session, &[1, 2, 3], &handshake_established(7)).await;
        assert_eq!(count(&events, SessionEvent::ConnectionEstablished), 1);
        assert_eq!(count(&events, SessionEvent::PacketsDecoded(1)), 1);
        assert_eq!(count(&events, SessionEvent::PacketsDecoded(0)), 2);

        // Each source still decodes on its own
        assert_eq!(session.sniffers.len(), 3);
    }

    #[tokio::test]
    async fn a_source_can_mix_link_types() {
        let mut session = CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), true);
        let mut events = from_each_source(&mut session, &[1], &handshake_established(7)).await;

        let without_link_layer = Packet {
            source_id: 1,
            link: LinkType::Ip,
            data: disconnected()[14..].to_vec(),
        };
        events.extend(session.handle_packet(without_link_layer).await);

        assert_eq!(count(&events, SessionEvent::ConnectionEstablished), 1);
        assert_eq!(count(&events, SessionEvent::Disconnected), 1);
        assert_eq!(count(&events, SessionEvent::DecodeError), 0);
    }

    #[tokio::test]
    async fn sources_that_cant_be_parsed_are_only_ignored_if_asked_to() {
        for (poison_sources, handshakes) in [(true, 0), (false, 1)] {
            let mut session = CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), poison_sources);

            let events = from_each_source(&mut session, &[1], &[0; 60]).await;
            assert_eq!(count(&events, SessionEvent::DecodeError), 1);

            let events = from_each_source(&mut session, &[1], &handshake_established(7)).await;
            assert_eq!(count(&events, SessionEvent::ConnectionEstablished), handshakes);
        }
    }

    #[tokio::test]
    async fn fragmented_packets_are_decoded() {
        let mut session = CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), true);
        let mut handshake = [0u8; 20];
        handshake[..8].copy_from_slice(&[0, 0, 1, 0x45, 0, 0, 0, 7]);

        let mut feed = async |data: Vec<u8>| {
            let link = LinkType::Ip;
            session.handle_packet(Packet { source_id: 1, link, data }).await
        };

        // Someone else's, which a filter can't tell apart
        for fragment in fragments(false, 1, 443, &handshake, 16) {
            assert!(feed(fragment).await.is_empty());
        }

        let [first, last] = fragments(false, 2, 23301, &handshake, 16).try_into().unwrap();
        assert!(feed(first).await.is_empty());
        assert_eq!(count(&feed(last).await, SessionEvent::ConnectionEstablished), 1);
    }

    #[tokio::test]
    async fn unrelated_ports_are_not_an_error() {
        let mut session = CaptureSession::new(Arc::new(Mutex::new(MultiAccountManager::new())), true);

        let mut unrelated = handshake_established(7);
        unrelated[34..36].copy_from_slice(&443u16.to_be_bytes()); // source port
        assert!(from_each_source(&mut session, &[1], &unrelated).await.is_empty());

        let events = from_each_source(&mut session, &[1], &handshake_established(7)).await;
        assert_eq!(count(&events, SessionEvent::ConnectionEstablished), 1);
    }

    #[tokio::test]
    async fn a_new_connection_is_reported_again() {
        let mut session = session();

        from_each_source(&mut session, &[1, 2], &handshake_established(7)).await;
        let events = from_each_source(&mut session, &[1, 2], &handshake_established(8)).await;
        assert_eq!(count(&events, SessionEvent::ConnectionEstablished), 1);
    }

    #[tokio::test]
    async fn the_same_disconnect_from_several_sources_is_reported_once() {
        let mut session = session();

        let events = from_each_source(&mut session, &[1, 2, 3], &disconnected()).await;
        assert_eq!(count(&events, SessionEvent::Disconnected), 1);
    }
}
