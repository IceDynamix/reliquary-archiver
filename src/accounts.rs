use std::collections::HashMap;

use reliquary::network::command::GameCommand;
use reliquary_archiver::export::fribbels::{CaptureEvent, OptimizerExporter};
use tracing::{info, warn};

/// What the capture learned about an account
#[derive(Debug, Clone)]
pub struct Captured {
    pub uid: u32,
    pub event: CaptureEvent,
    /// The account's export was already complete, so the event changes what was exported rather
    /// than making it up
    pub live: bool,
}

/// The exporters of the accounts the capture sees, one per conversation.
///
/// Each exporter knows the uid of the account it belongs to, this keeps which conversation each
/// account is on now.
pub struct MultiAccountManager {
    /// All exporters indexed by conversation ID
    exporters: HashMap<u32, OptimizerExporter>,

    /// The conversation each account logged in on last
    uid_to_conv: HashMap<u32, u32>,

    /// The account that logged in most recently
    latest_uid: Option<u32>,
}

impl MultiAccountManager {
    pub fn new() -> Self {
        Self {
            exporters: HashMap::new(),
            uid_to_conv: HashMap::new(),
            latest_uid: None,
        }
    }

    /// Hands a command to the exporter of its conversation, and returns what it learned about the
    /// account. Until the conversation's account is known there's no account to tell it of
    pub fn read_command(&mut self, conv_id: u32, command: GameCommand) -> Vec<Captured> {
        let exporter = self.exporters.entry(conv_id).or_default();
        let was_initialized = exporter.is_initialized();
        let events = exporter.read_command(command);
        let uid = exporter.uid();

        let Some(uid) = uid else {
            if events.iter().any(|event| matches!(event, CaptureEvent::Pulled(_))) {
                warn!("a warp was made before the account was known, it can't be kept");
            }
            return Vec::new();
        };
        let logged_in = events.iter().any(|event| matches!(event, CaptureEvent::LoggedIn));
        if logged_in {
            self.latest_uid = Some(uid);
            self.register_uid(conv_id, uid);
        }

        // A login starts the export over
        let live = was_initialized && !logged_in;
        events.into_iter().map(|event| Captured { uid, event, live }).collect()
    }

    /// Notes the conversation an account logged in on. An exporter it had on another conversation
    /// is dropped, and so is the account another conversation's exporter had before
    fn register_uid(&mut self, conv_id: u32, uid: u32) {
        // Another account that logged in on this conversation before has been replaced by this one
        self.uid_to_conv.retain(|&other, &mut conv| other == uid || conv != conv_id);
        match self.uid_to_conv.insert(uid, conv_id) {
            Some(old_conv_id) if old_conv_id == conv_id => {}
            Some(old_conv_id) => {
                info!(
                    uid,
                    old_conv = old_conv_id,
                    new_conv = conv_id,
                    "account reconnected, replacing old exporter"
                );
                self.exporters.remove(&old_conv_id);
            }
            None => info!(uid, conv_id, "new account discovered"),
        }
    }

    /// The exporter of an account
    pub fn account_exporter(&self, uid: u32) -> Option<&OptimizerExporter> {
        self.exporters.get(self.uid_to_conv.get(&uid)?)
    }

    /// The exporter of the account that logged in most recently
    pub fn latest_exporter(&self) -> Option<&OptimizerExporter> {
        self.account_exporter(self.latest_uid?)
    }
}

#[cfg(test)]
mod tests {
    use protobuf::Message;
    use reliquary::network::command::command_id;
    use reliquary::network::command::proto::DoGachaScRsp::DoGachaScRsp;
    use reliquary::network::command::proto::PlayerGetTokenScRsp::PlayerGetTokenScRsp;

    use super::*;

    fn command(command_id: u16, proto: &impl Message) -> GameCommand {
        let proto_data = proto.write_to_bytes().unwrap();
        GameCommand {
            command_id,
            header_len: 0,
            data_len: proto_data.len() as u32,
            proto_header: Vec::new(),
            proto_data,
        }
    }

    #[test]
    fn what_the_exporter_learns_comes_with_its_account() {
        let mut manager = MultiAccountManager::new();
        let pull = || command(command_id::DoGachaScRsp, &DoGachaScRsp::default());

        // Nothing is known of an account before its login
        assert!(manager.read_command(1, pull()).is_empty());

        let token = PlayerGetTokenScRsp {
            uid: 602857786,
            ..Default::default()
        };
        let captured = manager.read_command(1, command(command_id::PlayerGetTokenScRsp, &token));
        assert!(matches!(captured.as_slice(), [Captured {
            uid: 602857786,
            event: CaptureEvent::LoggedIn,
            live: false
        }]));
        assert!(manager.account_exporter(602857786).is_some());

        // The same account on another connection leaves the old one behind
        manager.read_command(2, command(command_id::PlayerGetTokenScRsp, &token));
        assert_eq!(manager.exporters.len(), 1);
    }
}
