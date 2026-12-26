//! Approved screens. Outlines are stored once by hash; each case lists the hashes it showed.
use crate::{runner::Outcome, spec::Case};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Default, Serialize, Deserialize)]
pub struct Baseline {
    outlines: BTreeMap<String, String>,
    cases: BTreeMap<String, Vec<String>>,
}

pub struct Change {
    pub line: u64,
    pub diff: String,
}

impl Baseline {
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Some(serde_json::from_str(&text).context("baseline.json")?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        Ok(std::fs::write(path, serde_json::to_string_pretty(self)? + "\n")?)
    }

    pub fn record(&mut self, cases: &[Case], outcomes: &[Outcome]) {
        for (case, outcome) in cases.iter().zip(outcomes) {
            let hashes = outcome.outlines.iter().map(|outline| {
                let hash = hash(outline);
                self.outlines.entry(hash.clone()).or_insert_with(|| outline.clone());
                hash
            });
            let hashes = hashes.collect();
            self.cases.insert(case.id.clone(), hashes);
        }
        let used: std::collections::HashSet<_> = self.cases.values().flatten().cloned().collect();
        self.outlines.retain(|hash, _| used.contains(hash));
    }

    /// The first changed screen of a passing case. Later ones usually follow from it.
    pub fn change(&self, case: &Case, outcome: &Outcome) -> Option<Change> {
        let approved = self.cases.get(&case.id)?;
        if outcome.failure.is_some() {
            return None;
        }
        let hashes: Vec<_> = outcome.outlines.iter().map(|o| hash(o)).collect();
        if &hashes == approved {
            return None;
        }
        let same = hashes.iter().zip(approved).take_while(|(a, b)| a == b).count();
        let index = same.min(hashes.len().saturating_sub(1));
        let before = approved.get(index).and_then(|h| self.outlines.get(h));
        Some(Change {
            line: case.steps.get(index).and_then(|s| s["line"].as_u64()).unwrap_or(0),
            diff: diff(before.map_or("", String::as_str), outcome.outlines.get(index)?),
        })
    }

    pub fn unapproved(&self, cases: &[Case]) -> usize {
        cases.iter().filter(|c| !self.cases.contains_key(&c.id)).count()
    }

    /// Approved cases that no longer exist: coverage that silently disappeared.
    pub fn missing(&self, cases: &[Case]) -> Vec<String> {
        let ids: std::collections::HashSet<_> = cases.iter().map(|c| &c.id).collect();
        self.cases.keys().filter(|id| !ids.contains(id)).cloned().collect()
    }

    pub fn retain(&mut self, cases: &[Case]) {
        let ids: std::collections::HashSet<_> = cases.iter().map(|c| &c.id).collect();
        self.cases.retain(|id, _| ids.contains(id));
    }
}

/// 128-bit FNV-1a: stable across machines and Rust versions, unlike the standard hasher.
pub fn hash(text: &str) -> String {
    let start = 0x6c62272e07bb014262b821756295c58d_u128;
    let step = |h: u128, b: u8| (h ^ u128::from(b)).wrapping_mul(0x0000000001000000000000000000013b);
    format!("{:032x}", text.bytes().fold(start, step))
}

fn diff(before: &str, now: &str) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (before.lines().collect(), now.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let rest = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(rest).take_while(|(x, y)| x == y).count();
    let removed = a[head..a.len() - tail].iter().take(6).map(|l| format!("- {}", l.trim()));
    let added = b[head..b.len() - tail].iter().take(6).map(|l| format!("+ {}", l.trim()));
    removed.chain(added).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_shows_only_the_changed_lines() {
        assert_eq!(diff("a\nb\nc", "a\nx\nc"), "- b\n+ x");
        assert_eq!(diff("a\na", "a\na\na"), "+ a");
    }
}
