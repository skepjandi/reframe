//! The built-in editing agent, without Qt and without a server of ours.
//!
//! [`model`] is the layer that talks to the user's own provider: one typed conversation, streamed,
//! whichever provider answers. Nothing in this crate runs unless the user set a provider up.

pub mod model;
