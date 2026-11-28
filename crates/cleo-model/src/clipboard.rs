use cleo_engine::NodeId;
use cleo_modules::Pattern;

/// What the clipboard holds: one item, inside the application only.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Pattern(Pattern),
}

/// The focused editor, which copy and cut take from and paste writes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A rack module; its current pattern is passed to each call.
    Module(NodeId),
}
