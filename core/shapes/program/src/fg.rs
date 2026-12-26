//! A ForgeCAD document (.fg) as the STEP file ForgeCAD writes of it, which is
//! then read as any other. What comes in, all little-endian: u32 files, each
//! u32 length and its path from the repository's root, u32 length and its
//! bytes; the first is the document. They are all the files there are: `fs` is
//! a tree in memory (../../forgecad.patch).
use forge_dirs::fs;
use forge_lang::{asm::AsmOut, build::history_id, export, run, Options};
use std::collections::BTreeMap;
use std::path::{Component, Path};

const DAMAGED: &str = "This file can't be read as a 3D model.";
const FILES: usize = 1_000;

fn take<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (n, rest) = b.split_first_chunk::<4>()?;
    let (this, rest) = rest.split_at_checked(u32::from_le_bytes(*n) as usize)?;
    *b = rest;
    Some(this)
}

/// Puts the files where they stand, and answers the document's place.
fn placed(all: &[u8]) -> Option<String> {
    let (n, mut rest) = all.split_first_chunk::<4>()?;
    let (n, mut first) = (u32::from_le_bytes(*n) as usize, None);
    if n > FILES { return None; }
    for _ in 0..n {
        let (path, bytes) = (std::str::from_utf8(take(&mut rest)?).ok()?, take(&mut rest)?);
        if path.is_empty() || !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) { return None; }
        fs::load(format!("/repository/{path}"), bytes.to_vec());
        first.get_or_insert(format!("/repository/{path}"));
    }
    first.filter(|_| rest.is_empty())
}

/// What the STEP file of an assembly leaves out
#[derive(Default)]
pub struct Said {
    /// what its document calls each use, which the file has as a number
    pub uses: BTreeMap<String, String>,
    /// each part's colour, its material's, by the part's name
    pub colours: BTreeMap<String, [u8; 3]>,
}

fn said(asm: &AsmOut) -> Said {
    let mut out = Said::default();
    // a use's number is made of its name in its own document, the end of its path
    for path in asm.insts.iter().map(|i| i.path.as_str()) {
        for name in std::iter::once(path).chain(path.match_indices('.').map(|(i, _)| &path[i + 1..])) {
            out.uses.entry(history_id(name).to_string()).or_insert_with(|| name.to_string());
        }
    }
    let mut two = Vec::new();
    for (file, doc) in &asm.part_docs {
        let Some(c) = doc.props.material.as_deref().and_then(forge_material::find).map(|m| m.colour) else { continue };
        let name = Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_string();
        if out.colours.insert(name.clone(), c).is_some() { two.push(name); }
    }
    // two parts of one name: no saying which is which
    for name in two { out.colours.remove(&name); }
    out
}

pub fn step(all: Vec<u8>) -> Result<(Vec<u8>, Said), String> {
    let at = placed(&all).ok_or(DAMAGED)?;
    drop(all);
    let (path, text) = (Path::new(&at), fs::read_to_string(&at).map_err(|_| DAMAGED)?);
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Part").to_string();
    // its shape alone: nothing is measured, checked against another or asked
    let options = Options {
        dir: path.parent().map(Into::into),
        root: Some("/repository".into()),
        step: Some(name.clone()),
        overlap: false,
        expects: false,
        checks: false,
        meshes: false,
        ..Options::default()
    };
    let (made, _) = run(&text, options, Default::default());
    if let Some(e) = made.errors.first() {
        let line = e.span().and_then(|s| text.get(..s.lo as usize)).map(|before| before.matches('\n').count() + 1);
        return Err(match line { Some(n) => format!("Line {n}: {}", e.text()), None => e.text() });
    }
    let files = export::step(&made, &name)?;
    let said = made.asm.as_ref().map(said).unwrap_or_default();
    files.into_iter().next().map(|f| (f.text.into_bytes(), said)).ok_or_else(|| "This document has no solid.".to_string())
}
