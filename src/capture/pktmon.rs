use std::future;
use std::path::PathBuf;

use ::pktmon::filter::{PktMonFilter, TransportProtocol};
use ::pktmon::{Capture, EtlCapture, PacketPayload};
use futures::StreamExt;
use reliquary::network::PORTS;
use tracing::{info, instrument, trace, warn};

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

        for port in PORTS {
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
            .filter_map(|packet| future::ready(to_packet(packet.component_id as u64, packet.payload).map(Ok)))
            .boxed())
    }
}

/// pktmon sees every device at once, so each packet has its own link type. `None` if it's one that
/// can't be read
fn to_packet(source_id: u64, payload: PacketPayload) -> Option<Packet> {
    let (link, data) = match payload {
        PacketPayload::Ethernet(data) => (LinkType::Ethernet, data),
        PacketPayload::IP(data) => (LinkType::Ip, data),
        other => {
            trace!(source_id, kind = ?std::mem::discriminant(&other), "ignoring packet of an unsupported type");
            return None;
        }
    };

    Some(Packet { source_id, link, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_keep_the_link_type_pktmon_gives_them() {
        let data = vec![1, 2, 3];
        for (payload, link) in [
            (PacketPayload::Ethernet(data.clone()), LinkType::Ethernet),
            (PacketPayload::IP(data.clone()), LinkType::Ip),
        ] {
            let packet = to_packet(7, payload).unwrap();
            assert_eq!((packet.source_id, packet.link, packet.data), (7, link, data.clone()));
        }

        assert!(to_packet(7, PacketPayload::WiFi(data)).is_none());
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
                if let Some(packet) = to_packet(source_id, packet.payload) {
                    if !send(packet) {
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
