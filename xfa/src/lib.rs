//! Dynamic forms (XFA, ADR 0008): forms that lay themselves out from XML packets, shown in the
//! form view. This crate works on the packets' bytes (`pdfcore` reads them from a document):
//!
//! - [`Form::read`] reads a form from its [`Packets`]: the template is checked against the
//!   subset the form view supports ([`ReadError::Unsupported`] names what's beyond it), merged
//!   with the data, and the form state is applied if its checksum matches;
//! - [`Form::open`] and the interaction methods (`commit_text`, `exit`, `choose`, `check`,
//!   `press`, `enter`) run the form's scripts on it and return an [`Outcome`];
//! - [`checksum`] is the checksum a form state must carry for the template and data it goes
//!   with; [`Form::saved_packets`] writes the data and the form state that save a form;
//! - [`xml`] is the owned XML tree the packets are read into.

mod checksum;
mod form;
mod formcalc;
mod look;
mod picture;
mod scripts;
mod som;
mod subset;
pub mod xml;

pub use checksum::checksum;
pub use form::{
    DATA_NAMESPACE, Form, FormState, Kind, Node, NodeId, Packets, Presence, Problem, ReadError, SavedPackets,
};
pub use look::{
    Align, Caption, Content, Control, DEFAULT_FONT_SIZE, Font, Header, Layout, Look, Margin, Placement, RichText, Run,
};
pub use scripts::{Mail, Message, Outcome, Request};
