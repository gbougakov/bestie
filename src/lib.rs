//! Compact, memory-mapped autocomplete index for the Belgian BeSt address register.
//!
//! * [`build`] turns the official full-download zip into a single index file.
//! * [`db`] maps that file and decodes it; [`search`] answers free-text queries against it.
//! * [`server`], [`demo`] and [`bench`] are the front ends used by the `bestie` binary.
pub mod bench;
pub mod build;
pub mod db;
pub mod demo;
pub mod format;
pub mod geo;
pub mod output;
pub mod search;
pub mod server;
pub mod text;
pub mod xml;
