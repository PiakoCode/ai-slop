use anyhow::{Context, Result};
use cbz_reader::book::{is_image, natural_cmp};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Parent,
    Folder,
    Archive,
    Image,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Parent => "返回",
            Self::Folder => "目录",
            Self::Archive => "漫画",
            Self::Image => "图片",
        }
    }
}

pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
}

pub fn list(dir: &Path) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    if let Some(parent) = dir.parent() {
        items.push(Item {
            name: "上一级".into(),
            path: parent.into(),
            kind: Kind::Parent,
        });
    }
    for entry in fs::read_dir(dir).context("无法读取目录")? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.eq_ignore_ascii_case("__MACOSX") {
            continue;
        }
        let ty = entry.file_type()?;
        let kind = if ty.is_dir() {
            Kind::Folder
        } else if !ty.is_file() {
            continue;
        } else if is_image(&name) {
            Kind::Image
        } else if name.rsplit_once('.').is_some_and(|(_, ext)| {
            ext.eq_ignore_ascii_case("cbz") || ext.eq_ignore_ascii_case("zip")
        }) {
            Kind::Archive
        } else {
            continue;
        };
        items.push(Item {
            name,
            path: entry.path(),
            kind,
        });
    }
    items.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    Ok(items)
}

pub fn state_dir() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|root| root.join("cbz-reader"))
}

// Retain the path hash and one-based JSON records written by v0.1.
fn record(root: &Path, path: &Path) -> PathBuf {
    root.join(format!(
        "{:x}.json",
        Sha256::digest(path.as_os_str().as_encoded_bytes())
    ))
}

pub fn resume(root: Option<&Path>, path: &Path) -> Option<usize> {
    let data = fs::read(record(root?, path)).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&data).ok()?;
    usize::try_from(json["page"].as_u64()?).ok()?.checked_sub(1)
}

pub fn save(root: &Path, path: &Path, index: usize) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(root)?;
    let file = record(root, path);
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut out = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = write!(out, "{}", serde_json::json!({"page":index+1}))
        .and_then(|_| fs::rename(&tmp, &file));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    Ok(result?)
}
