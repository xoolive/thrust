//! Parsers shared by the data sources.

pub mod aixm45;
pub mod aixm51;
pub mod arinc424;

/// The former name of [`aixm51`].
pub use aixm51 as aixm;
