//! Le scelte già fatte in Unmess, ricordate da una ricerca all'altra.
//!
//! Si riferiscono al contenuto delle foto, non al percorso: spostarle o rinominarle non le perde.

use crate::library::Library;
use anyhow::Result;
use rusqlite::params;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Un gruppo su cui si è deciso.
#[derive(Debug, Clone, Deserialize)]
pub struct Choice {
    /// Copie dello stesso file: conta solo quante ne restano.
    pub copies: bool,
    pub kept: Vec<i64>,
    pub dropped: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prior {
    Kept,
    Dropped,
}

/// Registra le scelte. L'ultima su una foto sostituisce le precedenti.
pub fn remember(lib: &Library, choices: &[Choice]) -> Result<()> {
    let hashes = |ids: &[i64]| -> Vec<String> {
        ids.iter().filter_map(|id| lib.get(*id)).map(|f| f.hash).filter(|h| !h.is_empty()).collect()
    };
    let choices: Vec<_> = choices.iter().map(|c| (c.copies, hashes(&c.kept), hashes(&c.dropped))).collect();
    let mut db = lib.db.lock().unwrap();
    let tx = db.transaction()?;
    for (copies, kept, dropped) in choices {
        let set: i64 = tx.query_row("SELECT COALESCE(MAX(review), 0) + 1 FROM choices", [], |r| r.get(0))?;
        let insert = |h: &str, n: usize| {
            tx.prepare_cached("INSERT OR REPLACE INTO choices(review, hash, copies) VALUES(?1, ?2, ?3)")?
                .execute(params![set, h, n as i64])
        };
        if copies {
            if let Some(h) = kept.first().or(dropped.first()) {
                tx.prepare_cached("DELETE FROM choices WHERE hash=?1 AND copies>1")?.execute([h])?;
                if kept.len() > 1 {
                    insert(h, kept.len())?;
                }
            }
            continue;
        }
        for h in &dropped {
            tx.prepare_cached("DELETE FROM choices WHERE hash=?1 AND copies<=1")?.execute([h])?;
            insert(h, 0)?;
        }
        for h in &kept {
            // Resta nei gruppi in cui era già stata tenuta: anche quelli sono decisi.
            tx.prepare_cached("DELETE FROM choices WHERE hash=?1 AND copies=0")?.execute([h])?;
            insert(h, 1)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Dimentica le scelte fatte su queste foto. Quelle sulle altre restano.
pub(crate) fn forget(lib: &Library, ids: &[i64]) -> Result<()> {
    let mut db = lib.db.lock().unwrap();
    let tx = db.transaction()?;
    for f in ids.iter().filter_map(|id| lib.get(*id)) {
        tx.prepare_cached("DELETE FROM choices WHERE hash=?1")?.execute([f.hash])?;
    }
    tx.commit()?;
    Ok(())
}

/// Le scelte registrate, pronte per essere consultate.
#[derive(Default)]
pub(crate) struct Memory {
    /// Per ogni foto, i gruppi in cui è stata tenuta.
    kept: HashMap<String, HashSet<i64>>,
    dropped: HashSet<String>,
    copies: HashMap<String, usize>,
}

impl Memory {
    pub fn load(lib: &Library) -> Result<Memory> {
        let db = lib.db.lock().unwrap();
        let mut q = db.prepare("SELECT review, hash, copies FROM choices")?;
        let mut rows = q.query([])?;
        let mut m = Memory::default();
        while let Some(r) = rows.next()? {
            let (set, hash, n): (i64, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
            match n {
                0 => {
                    m.dropped.insert(hash);
                }
                1 => {
                    m.kept.entry(hash).or_default().insert(set);
                }
                n => {
                    m.copies.insert(hash, n as usize);
                }
            }
        }
        Ok(m)
    }

    pub fn prior(&self, hash: &str) -> Option<Prior> {
        if self.kept.contains_key(hash) {
            Some(Prior::Kept)
        } else {
            self.dropped.contains(hash).then_some(Prior::Dropped)
        }
    }

    /// Queste foto sono già state viste insieme e tenute tutte?
    pub fn settled(&self, hashes: &[&str]) -> bool {
        let Some(first) = hashes.first().and_then(|h| self.kept.get(*h)) else { return false };
        first.iter().any(|set| hashes.iter().all(|h| self.kept.get(*h).is_some_and(|s| s.contains(set))))
    }

    /// Si è già scelto di tenere almeno `n` copie di questo file?
    pub fn settled_copies(&self, hash: &str, n: usize) -> bool {
        self.copies.get(hash).is_some_and(|k| *k >= n)
    }
}
