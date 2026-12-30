//! Sharing an app's sound isn't available on this system.

use std::sync::atomic::AtomicBool;

use super::{Samples, Source, Stream};

pub struct System;
pub struct Recording;

impl System {
    pub fn new() -> anyhow::Result<Self> {
        anyhow::bail!("Sharing an app's sound works on Linux and Windows.")
    }
}

impl Source for System {
    type Recording = Recording;

    fn streams(&self) -> anyhow::Result<Vec<Stream>> {
        Ok(Vec::new())
    }

    fn record(&self, _: u32, _: Samples, _: &AtomicBool) -> anyhow::Result<Recording> {
        anyhow::bail!("not available")
    }
}
