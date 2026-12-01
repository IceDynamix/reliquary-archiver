use reliquary::network::command::GameCommand;

pub mod database;
pub mod fribbels;
pub mod gacha;

pub trait Exporter: Send + 'static {
    type Export: Send;

    /// A change to the exported data, for clients that follow along live
    type LiveEvent: serde::Serialize + Send + Clone;

    /// Reads a command and returns the live events it makes. There are none until the exporter is
    /// initialized, the first one after that is the whole export.
    fn read_command(&mut self, command: GameCommand) -> Vec<Self::LiveEvent>;
    fn is_empty(&self) -> bool;
    fn is_initialized(&self) -> bool;
    fn export(&self) -> Option<Self::Export>;
}
