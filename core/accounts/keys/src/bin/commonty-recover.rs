//! Standalone, read-only-source recovery; no device state or network services.
use std::{fs,io::{self,Read},path::PathBuf};
fn run()->Result<(),String>{
    let mut args=std::env::args().skip(1);let mut disks=Vec::new();let mut output=None;let mut credential=None;
    while let Some(arg)=args.next(){match arg.as_str(){
        "--disk"=>disks.push(PathBuf::from(args.next().ok_or("--disk needs a path")?)),
        "--out"=>output=Some(PathBuf::from(args.next().ok_or("--out needs a path")?)),
        "--recovery-file"=>credential=Some(args.next().ok_or("--recovery-file needs a path or -")?),
        "--help"|"-h"=>{println!("commonty-recover --recovery-file PATH_OR_STDIN_DASH --disk PATH [--disk PATH ...] --out NEW_DIRECTORY");return Ok(());},
        _=>return Err("unknown recovery option; use --help".into()),
    }}
    let output=output.ok_or("--out is required")?;let credential=credential.ok_or("--recovery-file is required")?;
    if disks.is_empty(){return Err("at least one --disk is required".into());}
    let mut secret=zeroize::Zeroizing::new(String::new());
    if credential=="-" {io::stdin().read_to_string(&mut secret).map_err(|e|e.to_string())?;}else{*secret=fs::read_to_string(credential).map_err(|e|e.to_string())?;}
    let keys=commonty_storage::keys::Keys::from_recovery(secret.trim()).map_err(|e|e.to_string())?;
    let sources=commonty_storage::recovery::Disks::open(&disks).map_err(|e|e.to_string())?;
    sources.validate_destination(&output).map_err(|e|e.to_string())?;
    fs::create_dir(&output).map_err(|e|e.to_string())?;
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;fs::set_permissions(&output,fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())?;}
    let personal=commonty_storage::recovery::export(&disks,&keys,&output.join("personal")).map_err(|e|e.to_string())?;
    let shared=commonty_accounts_keys::content::export_recovery_streaming(&sources,&keys,&output.join("shared"))?;
    println!("restored {personal} personal file versions and {shared} shared file versions");Ok(())
}
fn main(){if let Err(error)=run(){eprintln!("recovery failed: {error}");std::process::exit(1);}}
