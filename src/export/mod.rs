use reliquary::network::command::GameCommand;

pub mod database;
pub mod fribbels;
pub mod gacha;

pub trait Exporter: Send + 'static {
    type Export: Send;

    /// Something the exporter learned, for whoever follows along live
    type LiveEvent: Send + Clone;

    /// Reads a command and returns what it learned from it. Once it has everything for the export,
    /// one of them is the whole export.
    fn read_command(&mut self, command: GameCommand) -> Vec<Self::LiveEvent>;
    fn is_empty(&self) -> bool;
    fn is_initialized(&self) -> bool;
    fn export(&self) -> Option<Self::Export>;
}
