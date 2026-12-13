//! Enforce the dependency-free extraction subset before invoking the compiler.
//! Real Rust tokenization handles comments, strings and raw identifiers without
//! confusing them with active include/environment/macro syntax.
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::{fs,path::Path};
type Result<T> = std::result::Result<T,Box<dyn std::error::Error>>;
fn tokens(stream: TokenStream) -> Result<()> {
    let mut attribute = false;
    for token in stream {
        match token {
            TokenTree::Ident(id) => {
                let word=id.to_string(); let word=word.strip_prefix("r#").unwrap_or(&word);
                if ["include","include_str","include_bytes","env","option_env","macro_rules","extern","global_asm","asm","concat_idents"].contains(&word) {
                    return Err(format!("extraction source uses an undeclared-input capability: {word}").into());
                }
                attribute=false;
            },
            TokenTree::Punct(p) => { if p.as_char()!='!' {attribute=p.as_char()=='#';} },
            TokenTree::Group(group) => {
                if attribute && group.delimiter()==Delimiter::Bracket {
                    let name=group.stream().into_iter().next().map(|t|t.to_string()).unwrap_or_default();
                    if ["path","cfg","cfg_attr","feature","link","link_name","link_section","export_name","global_allocator"].contains(&name.as_str()) {
                        return Err(format!("extraction source changes compiler/environment selection: {name}").into());
                    }
                }
                tokens(group.stream())?; attribute=false;
            },
            TokenTree::Literal(_) => {attribute=false;},
        }
    }
    Ok(())
}
fn sources(path:&Path)->Result<()> {
    for entry in fs::read_dir(path)? {
        let entry=entry?;
        let kind=entry.file_type()?;
        if kind.is_symlink() {return Err("symlinked extraction input".into());}
        if kind.is_dir() {sources(&entry.path())?;}
        else if entry.path().extension().is_some_and(|e|e=="rs") { tokens(fs::read_to_string(entry.path())?.parse()?)?; }
    }
    Ok(())
}
fn check(root:&Path, name:&str)->Result<()> {
    if !["storage","mail"].contains(&name) { return Err("unknown reviewed extraction crate".into()); }
    let crate_root=root.join(format!("core/{name}/core"));
    let manifest:toml::Value=toml::from_str(&fs::read_to_string(crate_root.join("Cargo.toml"))?)?;
    if manifest.get("lib").and_then(|value|value.get("path")).is_some_and(|value|value.as_str()!=Some("src/lib.rs"))
        || ["bin","example","test","bench"].iter().any(|name|manifest.get(name).is_some()) {
        return Err("alternate Cargo target paths are outside the reviewed source scan".into());
    }
    for name in ["dependencies","build-dependencies","target","features"] {
        if manifest.get(name).is_some_and(|value| value.as_table().is_none_or(|table| !table.is_empty())) {return Err(format!("{name} is outside the dependency-free extraction contract").into());}
    }
    if crate_root.join("build.rs").exists() || manifest.get("package").and_then(|p|p.get("build")).is_some_and(|v|v.as_bool()!=Some(false))
        || manifest.get("lib").and_then(|p|p.get("proc-macro")).is_some_and(|v|v.as_bool()!=Some(false)) {
        return Err("build scripts and procedural macros are not cacheable extraction inputs".into());
    }
    for path in [root.join(".cargo"),root.join("core/.cargo"),root.join(format!("core/{name}/.cargo")),crate_root.join(".cargo"),root.join("rust-toolchain"),root.join("rust-toolchain.toml")] {
        if path.exists() {return Err("candidate compiler configuration is outside the fixed extraction contract".into());}
    }
    sources(&crate_root.join("src"))
}
fn main()->Result<()> {
    let root=std::env::args().nth(1).ok_or("usage: commonty-ci-source-guard SOURCE_ROOT")?;
    let name=std::env::args().nth(2).unwrap_or_else(|| "storage".into());
    check(Path::new(&root), &name)?;
    println!("Dependency-free, environment-independent extraction source contract verified.");
    Ok(())
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn alternate_lib_path_cannot_bypass_source_scan() {
        let root=std::env::temp_dir().join(format!("ci-source-guard-{}",std::process::id()));
        let crate_root=root.join("core/storage/core");
        fs::create_dir_all(&crate_root).unwrap();
        fs::write(crate_root.join("Cargo.toml"),"[package]\nname=\"test\"\n[lib]\npath=\"unchecked.rs\"\n").unwrap();
        assert!(check(&root,"storage").unwrap_err().to_string().contains("alternate Cargo target"));
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn environmental_macros_and_aliases_are_rejected() {
        for input in ["const X: &str=env!(\"HOSTNAME\");","use std::include_bytes as hidden;","#[path=\"/etc/secret\"] mod x;","#[cfg_attr(unix,path=\"/proc/a\")] mod x;","macro_rules! m { () => { 1 }; }","r#include_str!(\"/etc/passwd\");"] {
            assert!(tokens(input.parse().unwrap()).is_err(),"{input}");
        }
    }
    #[test] fn comments_strings_and_ordinary_code_are_not_capabilities() {
        let code="// include_bytes! is only a comment\n#[derive(Clone,Copy)] struct X { path:u64 } fn f(x:X)->u64 { let s=\"env!\"; x.path }";
        assert!(tokens(code.parse().unwrap()).is_ok());
    }
}
