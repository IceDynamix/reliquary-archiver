//! Finds the UDP datagrams in captured packets, whatever kind of device they were captured on

use std::borrow::Cow;
use std::error::Error;
use std::fmt::Display;

use etherparse::defrag::IpDefragPool;
use etherparse::err::packet::SliceError;
use etherparse::err::{Layer, LenError};
use etherparse::{EtherType, IpNumber, LenSource, SlicedPacket, TransportSlice, UdpSlice};
use tracing::trace;

/// What a captured packet starts with
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkType {
    Ethernet,
    /// No link layer, the packet starts at the IPv4 or IPv6 header. Mobile broadband modems and
    /// some VPNs work like this
    Ip,
    /// The header libpcap makes up on Linux for devices whose own it can't use, like PPP modems
    #[cfg_attr(not(feature = "pcap"), allow(dead_code))]
    LinuxSll,
    /// The newer version of [`LinkType::LinuxSll`], which `tcpdump -i any` writes
    #[cfg_attr(not(feature = "pcap"), allow(dead_code))]
    LinuxSll2,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UdpDatagram<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    /// Borrowed from the packet, unless it had to be put together from several
    pub payload: Cow<'a, [u8]>,
}

#[derive(Debug)]
pub enum DatagramError {
    /// One of the headers is cut short or invalid
    Malformed(SliceError),
    /// The packet isn't IP, or has nothing after the IP header that could be read
    NoTransport,
    /// The packet is of another protocol, like TCP
    NotUdp,
}

impl Display for DatagramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DatagramError::Malformed(e) => write!(f, "error while parsing network packet: {e}"),
            DatagramError::NoTransport => write!(f, "transport layer is not present on packet"),
            DatagramError::NotUdp => write!(f, "transport layer is not udp protocol"),
        }
    }
}

impl Error for DatagramError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            DatagramError::Malformed(e) => Some(e),
            DatagramError::NoTransport | DatagramError::NotUdp => None,
        }
    }
}

/// How many fragments may arrive after a datagram's latest one before the rest of it is given up on.
///
/// Capture filters can't tell whose traffic a later fragment is, so ones that never become whole
/// are expected. Counting them bounds the memory they take, however fast they arrive.
const MAX_FRAGMENTS_BETWEEN: u64 = 256;

/// Unwraps the UDP datagrams in captured packets.
///
/// A datagram that's too large for the network is split into several IP packets. Captures see those
/// before the system puts them back together, so that has to be done here as well.
#[derive(Default)]
pub struct DatagramReader {
    /// Datagrams that aren't whole yet, by source, with the value `fragments_seen` had at their latest fragment
    fragments: IpDefragPool<u64, u64>,
    fragments_seen: u64,
}

impl DatagramReader {
    /// Unwraps the datagram in `packet`, which starts with what `link` says. `None` if it's a
    /// fragment that doesn't complete one
    pub fn read<'a>(&mut self, source_id: u64, link: LinkType, packet: &'a [u8]) -> Result<Option<UdpDatagram<'a>>, DatagramError> {
        let packet = match link {
            LinkType::Ethernet => SlicedPacket::from_ethernet(packet),
            LinkType::Ip => SlicedPacket::from_ip(packet),
            LinkType::LinuxSll => slice_cooked(packet, 16, 14),
            LinkType::LinuxSll2 => slice_cooked(packet, 20, 0),
        }
        .map_err(DatagramError::Malformed)?;

        match &packet.transport {
            Some(TransportSlice::Udp(udp)) => Ok(Some(UdpDatagram {
                source_port: udp.source_port(),
                destination_port: udp.destination_port(),
                payload: Cow::Borrowed(udp.payload()),
            })),
            Some(_) => Err(DatagramError::NotUdp),
            None if packet.is_ip_payload_fragmented() => Ok(self.add_fragment(source_id, &packet)),
            None => Err(DatagramError::NoTransport),
        }
    }

    /// Fragments that are no use aren't an error, as they may well be of someone else's traffic
    fn add_fragment(&mut self, source_id: u64, packet: &SlicedPacket) -> Option<UdpDatagram<'static>> {
        self.fragments_seen += 1;
        let seen = self.fragments_seen;
        self.fragments.retain(|latest| seen - latest <= MAX_FRAGMENTS_BETWEEN);

        let whole = match self.fragments.process_sliced_packet(packet, seen, source_id) {
            Ok(whole) => whole?,
            Err(e) => {
                trace!(source_id, %e, "ignoring fragment");
                return None;
            }
        };

        if whole.ip_number != IpNumber::UDP {
            return None;
        }

        let udp = UdpSlice::from_slice(&whole.payload).ok()?;
        Some(UdpDatagram {
            source_port: udp.source_port(),
            destination_port: udp.destination_port(),
            payload: Cow::Owned(udp.payload().to_vec()),
        })
    }
}

/// Reads a packet with one of Linux's made-up headers, which has the EtherType at `ether_type_at`.
///
/// `SlicedPacket::from_linux_sll` doesn't do, it rejects PPP devices
fn slice_cooked(packet: &[u8], header_len: usize, ether_type_at: usize) -> Result<SlicedPacket<'_>, SliceError> {
    let Some((header, payload)) = packet.split_at_checked(header_len) else {
        return Err(SliceError::Len(LenError {
            required_len: header_len,
            len: packet.len(),
            len_source: LenSource::Slice,
            layer: Layer::LinuxSllHeader,
            layer_start_offset: 0,
        }));
    };

    let ether_type = u16::from_be_bytes([header[ether_type_at], header[ether_type_at + 1]]);
    SlicedPacket::from_ether_type(EtherType(ether_type), payload)
}

#[cfg(test)]
pub mod tests {
    use etherparse::{IpFragOffset, Ipv4Header, Ipv6FragmentHeader, Ipv6Header, PacketBuilder, VlanId};

    use super::*;

    const PAYLOAD: &[u8] = b"payload";
    const DATAGRAM: UdpDatagram = UdpDatagram {
        source_port: 23301,
        destination_port: 50000,
        payload: Cow::Borrowed(PAYLOAD),
    };

    /// Finishes the packet `$builder` started with a UDP header and [`PAYLOAD`]
    macro_rules! udp_packet {
        ($builder:expr) => {{
            let mut packet = Vec::new();
            $builder.udp(23301, 50000).write(&mut packet, PAYLOAD).unwrap();
            packet
        }};
    }

    /// Splits a datagram into raw IP packets, each carrying up to `size` bytes of it
    pub fn fragments(ipv6: bool, id: u16, source_port: u16, payload: &[u8], size: usize) -> Vec<Vec<u8>> {
        let mut datagram = Vec::new();
        for field in [source_port, 50000, 8 + payload.len() as u16, 0] {
            datagram.extend_from_slice(&field.to_be_bytes());
        }
        datagram.extend_from_slice(payload);

        let count = datagram.len().div_ceil(size);
        datagram
            .chunks(size)
            .enumerate()
            .map(|(i, chunk)| {
                let offset = IpFragOffset::try_new((i * size / 8) as u16).unwrap();
                let more_fragments = i + 1 < count;

                let mut packet = Vec::new();
                if ipv6 {
                    let header = Ipv6Header {
                        payload_length: 8 + chunk.len() as u16,
                        next_header: IpNumber::IPV6_FRAGMENTATION_HEADER,
                        hop_limit: 64,
                        ..Default::default()
                    };
                    header.write(&mut packet).unwrap();
                    Ipv6FragmentHeader::new(IpNumber::UDP, offset, more_fragments, id.into())
                        .write(&mut packet)
                        .unwrap();
                } else {
                    let mut header = Ipv4Header::new(chunk.len() as u16, 64, IpNumber::UDP, [10, 0, 0, 1], [10, 0, 0, 2]).unwrap();
                    header.identification = id;
                    header.dont_fragment = false;
                    header.more_fragments = more_fragments;
                    header.fragment_offset = offset;
                    header.write(&mut packet).unwrap();
                }
                packet.extend_from_slice(chunk);
                packet
            })
            .collect()
    }

    fn read(link: LinkType, packet: &[u8]) -> Result<Option<UdpDatagram<'_>>, DatagramError> {
        DatagramReader::default().read(1, link, packet)
    }

    /// Reads fragments that all come from the same source, and returns the payloads that come out
    fn read_fragments<'a>(reader: &mut DatagramReader, fragments: impl IntoIterator<Item = &'a Vec<u8>>) -> Vec<Vec<u8>> {
        fragments
            .into_iter()
            .filter_map(|fragment| reader.read(1, LinkType::Ip, fragment).unwrap())
            .map(|datagram| {
                assert_eq!((datagram.source_port, datagram.destination_port), (23301, 50000));
                datagram.payload.into_owned()
            })
            .collect()
    }

    fn long_payload() -> Vec<u8> {
        (0..100).collect()
    }

    #[test]
    fn ethernet_frames_are_unwrapped() {
        let mut packet = udp_packet!(PacketBuilder::ethernet2([0; 6], [0; 6]).ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        // Ethernet pads short frames, which isn't part of the payload
        packet.resize(60, 0);
        assert_eq!(read(LinkType::Ethernet, &packet).unwrap(), Some(DATAGRAM));
    }

    #[test]
    fn vlan_tags_are_unwrapped() {
        let vlan = VlanId::try_new(5).unwrap();
        let packet = udp_packet!(
            PacketBuilder::ethernet2([0; 6], [0; 6])
                .single_vlan(vlan)
                .ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64)
        );
        assert_eq!(read(LinkType::Ethernet, &packet).unwrap(), Some(DATAGRAM));
    }

    #[test]
    fn packets_without_a_link_layer_are_unwrapped() {
        let ipv4 = udp_packet!(PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        assert_eq!(read(LinkType::Ip, &ipv4).unwrap(), Some(DATAGRAM));

        let ipv6 = udp_packet!(PacketBuilder::ipv6([1; 16], [2; 16], 64));
        assert_eq!(read(LinkType::Ip, &ipv6).unwrap(), Some(DATAGRAM));
    }

    #[test]
    fn linux_cooked_packets_are_unwrapped() {
        let ip = udp_packet!(PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));

        // Of a PPP device, which is type 512
        let sll = [&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0], &ip[..]].concat();
        assert_eq!(read(LinkType::LinuxSll, &sll).unwrap(), Some(DATAGRAM));

        let sll2 = [&[8, 0, 0, 0, 0, 0, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &ip[..]].concat();
        assert_eq!(read(LinkType::LinuxSll2, &sll2).unwrap(), Some(DATAGRAM));

        assert!(matches!(read(LinkType::LinuxSll, &sll[..15]), Err(DatagramError::Malformed(_))));
        assert!(matches!(read(LinkType::LinuxSll2, &sll2[..19]), Err(DatagramError::Malformed(_))));
    }

    #[test]
    fn packets_without_a_datagram_are_rejected() {
        let udp = udp_packet!(PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        for cut_short in [&udp[..0], &udp[..10], &udp[..udp.len() - 1]] {
            assert!(matches!(read(LinkType::Ip, cut_short), Err(DatagramError::Malformed(_))));
        }

        let mut tcp = Vec::new();
        PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64)
            .tcp(23301, 50000, 0, 0)
            .write(&mut tcp, PAYLOAD)
            .unwrap();
        assert!(matches!(read(LinkType::Ip, &tcp), Err(DatagramError::NotUdp)));

        // An Ethernet frame of a protocol that isn't IP
        let mut other = [0; 60];
        other[12..14].copy_from_slice(&[0x88, 0xCC]);
        assert!(matches!(read(LinkType::Ethernet, &other), Err(DatagramError::NoTransport)));
    }

    #[test]
    fn fragments_are_put_together_in_any_order() {
        let payload = long_payload();
        for ipv6 in [false, true] {
            let fragments = fragments(ipv6, 1, 23301, &payload, 48);
            assert_eq!(fragments.len(), 3);

            for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
                let mut reader = DatagramReader::default();
                let read = read_fragments(&mut reader, order.map(|i| &fragments[i]));
                assert_eq!(read, [&payload[..]], "{order:?}");
            }
        }
    }

    #[test]
    fn repeated_fragments_do_no_harm() {
        let payload = long_payload();
        let mut reader = DatagramReader::default();
        for id in 1..=3 {
            // pktmon reports a packet more than once
            let fragments = fragments(false, id, 23301, &payload, 48);
            let read = read_fragments(&mut reader, fragments.iter().flat_map(|fragment| [fragment, fragment]));
            assert_eq!(read, [&payload[..]]);
        }
    }

    #[test]
    fn fragments_of_different_datagrams_are_not_mixed_up() {
        let mut reader = DatagramReader::default();
        let (a, b) = (vec![1; 100], vec![2; 100]);
        let (first, second) = (fragments(false, 1, 23301, &a, 48), fragments(false, 2, 23301, &b, 48));
        let read = read_fragments(&mut reader, first.iter().zip(&second).flat_map(|(first, second)| [first, second]));
        assert_eq!(read, [a, b]);
    }

    #[test]
    fn each_source_has_its_own_fragments() {
        let mut reader = DatagramReader::default();
        let fragments = fragments(false, 1, 23301, &long_payload(), 56);
        assert_eq!(fragments.len(), 2);
        assert_eq!(reader.read(1, LinkType::Ip, &fragments[0]).unwrap(), None);
        assert_eq!(reader.read(2, LinkType::Ip, &fragments[1]).unwrap(), None);
        assert!(reader.read(1, LinkType::Ip, &fragments[1]).unwrap().is_some());
    }

    #[test]
    fn fragments_that_never_become_whole_are_given_up_on() {
        let payload = long_payload();
        let whole = fragments(false, 1, 23301, &payload, 56);
        let stray = |id| fragments(false, id, 443, &payload, 56).remove(1);

        for (strays, expected) in [(MAX_FRAGMENTS_BETWEEN - 1, 1), (MAX_FRAGMENTS_BETWEEN, 0)] {
            let mut reader = DatagramReader::default();
            read_fragments(&mut reader, [&whole[0]]);
            for id in 0..strays {
                read_fragments(&mut reader, [&stray(100 + id as u16)]);
            }
            assert_eq!(read_fragments(&mut reader, [&whole[1]]).len(), expected, "{strays} strays");
        }
    }
}
