//! How the app and the sync server talk to each other. Neither side can see what is in a vault
//! from here: it arrives encrypted.

pub mod protocol;

#[cfg(feature = "client")]
mod client;

#[cfg(feature = "client")]
pub use client::{Error, Server};
