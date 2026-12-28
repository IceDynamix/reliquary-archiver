//! Finds the UDP datagram in a captured packet, whatever kind of device it was captured on

use std::error::Error;
use std::fmt::Display;

use etherparse::err::packet::SliceError;
use etherparse::{SlicedPacket, TransportSlice};

/// What a captured packet starts with
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkType {
    Ethernet,
    /// No link layer, the packet starts at the IPv4 or IPv6 header. Mobile broadband modems and
    /// some VPNs work like this
    Ip,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UdpDatagram<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub payload: &'a [u8],
}

#[derive(Debug)]
pub enum DatagramError {
    /// One of the headers is cut short or invalid
    Malformed(SliceError),
    /// There's nothing in the packet that could be UDP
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

/// Unwraps the UDP datagram in `packet`, which starts with what `link` says
pub fn parse_udp(link: LinkType, packet: &[u8]) -> Result<UdpDatagram<'_>, DatagramError> {
    let packet = match link {
        LinkType::Ethernet => SlicedPacket::from_ethernet(packet),
        LinkType::Ip => SlicedPacket::from_ip(packet),
    }
    .map_err(DatagramError::Malformed)?;

    match packet.transport {
        Some(TransportSlice::Udp(udp)) => Ok(UdpDatagram {
            source_port: udp.source_port(),
            destination_port: udp.destination_port(),
            payload: udp.payload(),
        }),
        Some(_) => Err(DatagramError::NotUdp),
        None => Err(DatagramError::NoTransport),
    }
}

#[cfg(test)]
mod tests {
    use etherparse::{PacketBuilder, VlanId};

    use super::*;

    const PAYLOAD: &[u8] = b"payload";
    const DATAGRAM: UdpDatagram = UdpDatagram {
        source_port: 23301,
        destination_port: 50000,
        payload: PAYLOAD,
    };

    /// Finishes the packet `$builder` started with a UDP header and [`PAYLOAD`]
    macro_rules! udp_packet {
        ($builder:expr) => {{
            let mut packet = Vec::new();
            $builder
                .udp(DATAGRAM.source_port, DATAGRAM.destination_port)
                .write(&mut packet, PAYLOAD)
                .unwrap();
            packet
        }};
    }

    #[test]
    fn ethernet_frames_are_unwrapped() {
        let mut packet = udp_packet!(PacketBuilder::ethernet2([0; 6], [0; 6]).ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        // Ethernet pads short frames, which isn't part of the payload
        packet.resize(60, 0);
        assert_eq!(parse_udp(LinkType::Ethernet, &packet).unwrap(), DATAGRAM);
    }

    #[test]
    fn vlan_tags_are_unwrapped() {
        let vlan = VlanId::try_new(5).unwrap();
        let packet = udp_packet!(
            PacketBuilder::ethernet2([0; 6], [0; 6])
                .single_vlan(vlan)
                .ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64)
        );
        assert_eq!(parse_udp(LinkType::Ethernet, &packet).unwrap(), DATAGRAM);
    }

    #[test]
    fn packets_without_a_link_layer_are_unwrapped() {
        let ipv4 = udp_packet!(PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        assert_eq!(parse_udp(LinkType::Ip, &ipv4).unwrap(), DATAGRAM);

        let ipv6 = udp_packet!(PacketBuilder::ipv6([1; 16], [2; 16], 64));
        assert_eq!(parse_udp(LinkType::Ip, &ipv6).unwrap(), DATAGRAM);
    }

    #[test]
    fn packets_without_a_datagram_are_rejected() {
        let udp = udp_packet!(PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64));
        for cut_short in [&udp[..0], &udp[..10], &udp[..udp.len() - 1]] {
            assert!(matches!(parse_udp(LinkType::Ip, cut_short), Err(DatagramError::Malformed(_))));
        }

        let mut tcp = Vec::new();
        PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64)
            .tcp(23301, 50000, 0, 0)
            .write(&mut tcp, PAYLOAD)
            .unwrap();
        assert!(matches!(parse_udp(LinkType::Ip, &tcp), Err(DatagramError::NotUdp)));

        // An Ethernet frame of a protocol that isn't IP
        let mut other = [0; 60];
        other[12..14].copy_from_slice(&[0x88, 0xCC]);
        assert!(matches!(parse_udp(LinkType::Ethernet, &other), Err(DatagramError::NoTransport)));
    }
}
