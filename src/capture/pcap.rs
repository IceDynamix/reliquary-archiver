use std::future;
use std::path::PathBuf;

use ::pcap::{self, Capture, Device as PcapDevice};
use futures::StreamExt;
use pcap::PacketCodec;
use tracing::{info, instrument, warn};

use super::*;

pub struct PcapBackend;

impl DeviceBackend for PcapBackend {
    type Device = PcapDevice;

    fn list_devices(&self) -> Result<Vec<Self::Device>> {
        Ok(PcapDevice::list()
            .map_err(|e| CaptureError::Device(Box::new(e)))?
            .into_iter()
            .filter(|d| matches!(d.flags.connection_status, pcap::ConnectionStatus::Connected))
            .filter(|d| !d.addresses.is_empty())
            .filter(|d| !d.flags.is_loopback())
            .collect::<Vec<_>>())
    }

    fn device_name(device: &Self::Device) -> String {
        device.name.clone()
    }

    #[instrument(skip_all, fields(device = device.desc))]
    fn open_device(device: &Self::Device) -> Result<PacketStream> {
        let capture = Capture::from_device(device.clone())
            .map_err(|e| CaptureError::Device(Box::new(e)))?
            .immediate_mode(true)
            .promisc(true)
            .timeout(1000)
            .buffer_size(1024 * 1024 * 16) // 16MB
            .open()
            .map_err(|e| CaptureError::Capture(Box::new(e)))?;

        let mut capture = capture.setnonblock().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        capture
            .filter(&pcap_filter(), true)
            .map_err(|e| CaptureError::Filter(Box::new(e)))?;

        let source_id = source_id(&device.name);
        let linktype = capture.get_datalink();

        let device_name = device.name.clone();
        let stream = capture
            .stream(Codec { source_id, linktype })
            .map_err(|e| CaptureError::Capture(Box::new(e)))?;

        // A capture that fails once keeps failing: on Windows the stream retries straight away, so
        // one error turns into thousands a second. End the stream on the first error instead.
        // DeviceSource then drops this device, and opens it again if it's still listed on its
        // next check for new devices.
        Ok(stream
            .take_while(move |r| {
                future::ready(match r {
                    Ok(_) => true,
                    Err(pcap::Error::InterfaceDisappeared) => {
                        info!(%device_name, "Device went away, stopping its capture");
                        false
                    }
                    Err(e) => {
                        warn!(%e, %device_name, "Capture failed, stopping it until the device is picked up again");
                        false
                    }
                })
            })
            .filter_map(|r| {
                future::ready(match r {
                    Ok(Ok(packet)) => Some(Ok(packet)),
                    Ok(Err(e)) => {
                        warn!(%e, "Ignoring a packet that can't be read");
                        None
                    }
                    Err(_) => None,
                })
            })
            .boxed())
    }
}

pub struct Codec {
    source_id: u64,
    linktype: pcap::Linktype,
}

impl PacketCodec for Codec {
    /// The packet, or why it can't be turned into an Ethernet frame
    type Item = std::result::Result<Packet, String>;

    fn decode(&mut self, pkt: pcap::Packet) -> Self::Item {
        Ok(Packet {
            source_id: self.source_id,
            data: to_ethernet_frame(self.linktype, pkt.data)?,
        })
    }
}

/// Reads packets from a recorded .pcap file
pub struct PcapFileSource {
    path: PathBuf,
}

impl PcapFileSource {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl PacketSource for PcapFileSource {
    #[instrument(skip_all)]
    fn open(self: Box<Self>) -> Result<PacketStream> {
        info!("Capturing from pcap file: {}", self.path.display());
        let mut capture = Capture::from_file(&self.path).map_err(|e| CaptureError::Device(Box::new(e)))?;
        let linktype = capture.get_datalink();
        capture
            .filter(&pcap_filter(), false)
            .map_err(|e| CaptureError::Filter(Box::new(e)))?;

        let source_id = source_id(&self.path);

        Ok(blocking_stream(move |send| {
            while let Ok(packet) = capture.next_packet() {
                let Ok(data) = to_ethernet_frame(linktype, packet.data) else {
                    continue;
                };

                if !send(Packet { source_id, data }) {
                    break;
                }
            }
        }))
    }
}

/// Only lets the game's traffic through
fn pcap_filter() -> String {
    format!("udp portrange {}-{}", GAME_PORTS.0, GAME_PORTS.1)
}

/// libpcap's DLT_RAW (raw IP) on most platforms. Live captures report it for devices without a link
/// layer, like mobile broadband modems, and some files carry it instead of LINKTYPE_RAW
const DLT_RAW: i32 = 12;

/// Turns a captured packet into an Ethernet frame, which is what the sniffer expects
fn to_ethernet_frame(linktype: pcap::Linktype, payload: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let link_name = linktype.get_name().ok();
    let is_ethernet = linktype == pcap::Linktype::ETHERNET || link_name.as_deref() == Some("EN10MB");
    let is_ipv4 = linktype == pcap::Linktype::IPV4 || link_name.as_deref() == Some("IPV4");
    let is_ipv6 = linktype == pcap::Linktype::IPV6 || link_name.as_deref() == Some("IPV6");
    let is_raw_ip = linktype == pcap::Linktype::RAW || linktype.0 == DLT_RAW || link_name.as_deref() == Some("RAW");

    if is_ethernet {
        return Ok(payload.to_vec());
    }

    if payload.is_empty() {
        return Err("packet payload is empty".to_string());
    }

    if is_ipv4 || is_ipv6 || is_raw_ip {
        return frame_ip_packet(payload)
            .ok_or_else(|| format!("packet does not start with IPv4/IPv6 header (version={})", payload[0] >> 4));
    }

    let link_name = link_name.unwrap_or_else(|| "UNKNOWN".to_string());
    Err(format!("unsupported pcap datalink {link_name} ({})", linktype.0))
}

#[cfg(test)]
mod tests {
    use ::pcap::Linktype;

    use super::{DLT_RAW, to_ethernet_frame};

    #[test]
    fn ethernet_frames_are_passed_through() {
        let frame = vec![1, 2, 3, 4];
        assert_eq!(to_ethernet_frame(Linktype::ETHERNET, &frame).unwrap(), frame);
    }

    #[test]
    fn raw_ip_packets_get_a_synthetic_ethernet_header() {
        let ipv4 = [0x45, 0, 0, 20];
        let framed = to_ethernet_frame(Linktype::RAW, &ipv4).unwrap();
        assert_eq!(framed.len(), 14 + ipv4.len());
        assert_eq!(&framed[12..14], &[0x08, 0x00]);
        assert_eq!(&framed[14..], &ipv4);

        // What live captures on mobile broadband modems report
        assert_eq!(to_ethernet_frame(Linktype(DLT_RAW), &ipv4).unwrap(), framed);

        let ipv6 = [0x60, 0, 0, 0];
        let framed = to_ethernet_frame(Linktype::RAW, &ipv6).unwrap();
        assert_eq!(&framed[12..14], &[0x86, 0xDD]);
    }

    #[test]
    fn unusable_packets_are_rejected() {
        assert!(to_ethernet_frame(Linktype::RAW, &[]).is_err());
        assert!(to_ethernet_frame(Linktype::RAW, &[0x10]).is_err());
        assert!(to_ethernet_frame(Linktype::NULL, &[0x45]).is_err());
    }
}
