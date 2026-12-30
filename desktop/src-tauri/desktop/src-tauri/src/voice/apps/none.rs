//! Sharing an app's sound isn't available on this system.

use super::{Samples, Stream};

pub struct System;
pub struct Recording;

impl System {
    pub fn new() -> anyhow::Result<Self> {
        anyhow::bail!("Sharing an app's sound works on Linux and Windows.")
    }

    pub fn streams(&self) -> anyhow::Result<Vec<Stream>> {
        Ok(Vec::new())
    }

    pub fn record(&self, _key: u32, _into: Samples) -> anyhow::Result<Recording> {
        anyhow::bail!("not available")
    }
}
