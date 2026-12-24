use std::future;
use std::path::PathBuf;

use ::pktmon::filter::{PktMonFilter, TransportProtocol};
use ::pktmon::{Capture, EtlCapture, PacketPayload};
use futures::StreamExt;
use tracing::{info, instrument, warn};

use super::*;

pub struct PktmonBackend;

#[derive(Debug)]
pub struct PktmonCaptureDevice;

impl DeviceBackend for PktmonBackend {
    type Device = PktmonCaptureDevice;

    fn list_devices(&self) -> Result<Vec<Self::Device>> {
        // PktMon doesn't need device selection - it captures all interfaces
        Ok(vec![PktmonCaptureDevice])
    }

    fn device_name(_device: &Self::Device) -> String {
        "pktmon".to_string()
    }

    #[instrument(skip_all)]
    fn open_device(_device: &Self::Device) -> Result<PacketStream> {
        let mut capture = Capture::new().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        for port in [GAME_PORTS.0, GAME_PORTS.1] {
            let filter = PktMonFilter {
                name: "UDP Filter".to_string(),
                transport_protocol: Some(TransportProtocol::UDP),
                port: port.into(),
                ..PktMonFilter::default()
            };

            capture.add_filter(filter).map_err(|e| CaptureError::Filter(Box::new(e)))?;
        }

        capture.start().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        let stream = capture.stream().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        Ok(stream
            .filter_map(|packet| {
                let source_id = packet.component_id as u64;
                future::ready(to_ethernet_frame(packet.payload).map(|data| Ok(Packet { source_id, data })))
            })
            .boxed())
    }
}

/// Reads packets from a recorded .etl file
pub struct EtlFileSource {
    path: PathBuf,
}

impl EtlFileSource {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl PacketSource for EtlFileSource {
    #[instrument(skip_all)]
    fn open(self: Box<Self>) -> Result<PacketStream> {
        info!("Capturing from etl file: {}", self.path.display());
        let mut capture = EtlCapture::new(&self.path).map_err(|e| CaptureError::Device(Box::new(e)))?;
        capture.start().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        let source_id = source_id(&self.path);

        Ok(blocking_stream(move |send| {
            while let Ok(packet) = capture.next_packet() {
                if let Some(data) = to_ethernet_frame(packet.payload) {
                    if !send(Packet { source_id, data }) {
                        break;
                    }
                }
            }

            if let Err(e) = capture.stop() {
                warn!(%e, "could not stop etl capture");
            }
        }))
    }
}

/// Turns a captured packet into an Ethernet frame, which is what the sniffer expects. `None` if it
/// isn't one and can't be made into one
fn to_ethernet_frame(payload: PacketPayload) -> Option<Vec<u8>> {
    match payload {
        PacketPayload::Ethernet(frame) => Some(frame),
        // From devices without a link layer, like mobile broadband modems
        PacketPayload::IP(packet) => frame_ip_packet(&packet),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_packets_get_a_synthetic_ethernet_header() {
        let ipv4 = vec![0x45, 0, 0, 20];
        let framed = to_ethernet_frame(PacketPayload::IP(ipv4.clone())).unwrap();
        assert_eq!(&framed[12..14], &[0x08, 0x00]);
        assert_eq!(&framed[14..], &ipv4);

        assert_eq!(to_ethernet_frame(PacketPayload::Ethernet(ipv4.clone())), Some(ipv4));
        assert_eq!(to_ethernet_frame(PacketPayload::WiFi(vec![0x45])), None);
    }
}
