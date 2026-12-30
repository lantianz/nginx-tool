use crate::{
    config::{Document, Server},
    platform, storage,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::Write,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub time: u64,
    pub level: String,
    pub summary: String,
    pub change: Option<Change>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Change {
    pub path: String,
    pub file: String,
    pub server: String,
    pub locations: String,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Entry {
    pub fn new(level: &str, summary: &str, change: Option<Change>) -> Self {
        Self {
            time: now(),
            level: level.into(),
            summary: summary.into(),
            change,
        }
    }
    pub fn stamp(&self) -> String {
        platform::local_time(
            self.time
                .saturating_add(11644473600)
                .saturating_mul(10_000_000),
        )
    }
    pub fn detail(&self, scope: usize) -> String {
        if let Some(change) = &self.change {
            let text = match scope {
                1 => &change.server,
                2 => &change.locations,
                _ => &change.file,
            };
            format!(
                "{}\n{}\n\n{}",
                self.summary,
                change.path,
                if text.is_empty() {
                    "此范围没有独立变更"
                } else {
                    text
                }
            )
        } else {
            self.summary.clone()
        }
    }
}

pub fn retain(entries: &mut Vec<Entry>, days: u32, now: u64) {
    let cutoff = now.saturating_sub(days.clamp(1, 365) as u64 * 86400);
    let mut changes = 0;
    entries.retain(|e| {
        if e.change.is_some() {
            changes += 1;
            changes <= 3
        } else {
            e.time >= cutoff
        }
    });
}

pub fn store(entries: &mut Vec<Entry>, days: u32) -> Result<()> {
    retain(entries, days, now());
    storage::json(&storage::data("logs.json")?, entries)
}

// One contiguous hunk, avoiding a quadratic line matrix for large generated configs.
fn diff(a: &str, b: &str) -> String {
    if a == b {
        return String::new();
    }
    let a: Vec<_> = a.lines().collect();
    let b: Vec<_> = b.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut result = format!("@@ 第 {} 行开始 · - 修改前 / + 修改后 @@\n", prefix + 1);
    for (sign, lines) in [('-', &a), ('+', &b)] {
        for row in &lines[prefix..lines.len() - suffix] {
            let _ = writeln!(result, "{sign} {row}");
        }
    }
    result
}

fn blocks(server: Option<&Server>) -> BTreeMap<(&str, usize), &str> {
    let mut seen = BTreeMap::new();
    let mut map = BTreeMap::new();
    if let Some(s) = server {
        for (key, span) in &s.locations {
            let n = seen.entry(key).or_insert(0);
            *n += 1;
            map.insert((key.as_str(), *n), &s.text[span.clone()]);
        }
    }
    map
}

impl Change {
    pub fn between(path: &str, a: &Document, b: &Document, index: Option<usize>) -> Self {
        let mut result = Self {
            path: path.into(),
            file: diff(&a.source, &b.source),
            server: String::new(),
            locations: String::new(),
        };
        let Some(i) = index else { return result };
        let old = a
            .servers
            .get(i)
            .filter(|_| a.servers.len() >= b.servers.len());
        let new = b
            .servers
            .get(i)
            .filter(|_| b.servers.len() >= a.servers.len());
        result.server = diff(
            old.map_or("", |s| &a.source[s.span.clone()]),
            new.map_or("", |s| &b.source[s.span.clone()]),
        );
        let mut left = blocks(old);
        let right = blocks(new);
        for key in right.keys() {
            left.entry(*key).or_insert("");
        }
        for (key, text) in left {
            let d = diff(text, right.get(&key).copied().unwrap_or(""));
            if !d.is_empty() {
                let _ = writeln!(result.locations, "location {}  (#{})\n{d}", key.0, key.1);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retention_is_independent() {
        let mut rows = Vec::new();
        for time in (0..6).rev() {
            let mut e = Entry::new(
                "成功",
                "",
                Some(Change {
                    path: String::new(),
                    file: String::new(),
                    server: String::new(),
                    locations: String::new(),
                }),
            );
            e.time = time;
            rows.push(e.clone());
            e.change = None;
            rows.push(e);
        }
        retain(&mut rows, 1, 86405);
        assert_eq!(
            rows.iter().map(|e| e.time).collect::<Vec<_>>(),
            [5, 5, 4, 3]
        );
    }
    #[test]
    fn changed_location_and_deletion() {
        let a =
            Document::parse("http {server {location / {return 200;}} server {listen 80;}}".into())
                .unwrap();
        let b = Document::parse("http {server {listen 80;}}".into()).unwrap();
        let d = Change::between("conf", &a, &b, Some(0));
        assert!(d.locations.contains("- location /"));
        assert!(!d.server.contains("listen 80"));
    }
}
