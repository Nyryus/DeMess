//! Motore di DeMess: indicizza una cartella di foto, propone gli album e sposta i file.
//! Non sa nulla dell'interfaccia.

pub mod choices;
mod codec;
pub mod convert;
pub mod drafts;
pub mod features;
pub mod fsx;
#[cfg(windows)]
mod folder_view;
pub mod geo;
pub mod images;
pub mod jxl;
pub mod library;
pub mod meta;
pub mod names;
pub mod ops;
pub mod plan;
pub mod retouch;
mod scene;
pub mod reveal;
pub mod similar;
pub mod trash;
mod twins;
pub mod update;
pub mod viewer;

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
}

/// Avanzamento e annullamento di un'operazione lunga.
pub struct Task<'a> {
    pub report: &'a (dyn Fn(Progress) + Sync),
    pub cancel: &'a AtomicBool,
}

impl Task<'_> {
    pub fn progress(&self, phase: &'static str, done: u64, total: u64) {
        (self.report)(Progress { phase, done, total });
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}
