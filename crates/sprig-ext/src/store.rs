use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    pub enabled: bool,
    pub pinned: bool,
    /// Unix seconds.
    pub installed_at: u64,
}

/// Persistent list of installed extensions.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    pub records: Vec<Record>,
}

impl Store {
    /// A missing or corrupt file yields an empty store.
    pub fn load(path: &Path) -> Store {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes a temp file next to `path` and renames it over the original.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec_pretty(self)?)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }

    pub fn upsert(&mut self, r: Record) {
        match self.records.iter_mut().find(|x| x.id == r.id) {
            Some(existing) => *existing = r,
            None => self.records.push(r),
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<Record> {
        let i = self.records.iter().position(|r| r.id == id)?;
        Some(self.records.remove(i))
    }
}
