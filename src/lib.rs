#![doc = include_str!("../README.md")]

mod error;
mod report;

pub use error::{Error, ErrorKind, ErrorStatus, Result};
