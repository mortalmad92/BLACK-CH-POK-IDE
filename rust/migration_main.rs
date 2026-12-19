//! Explicit native inventory audit, no Python or source execution.
use blackchpok_point_edit::native_migration::inventory;
use std::{env,process::{Command,ExitCode,Stdio},io::Read,path::Path};
fn run()->Result<(),String>{
    let args:Vec<_>=env::args_os().skip(1).collect();
    if args.len()!=3 || args[0]!="--inventory" {
        return Err("Usage: blackchpok-migration --inventory <trusted repository> <full commit SHA>".into());
    }
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Invalid repository")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
        return Err("A full lowercase commit SHA is required".into());
    }
    let mut child=Command::new("git").arg("--no-pager").arg("-C").arg(root)
        .args(["ls-tree","-rz",revision]).stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::null()).spawn().map_err(|_|"Git unavailable")?;
    let mut raw=Vec::new();
    let result=child.stdout.take().ok_or("Git output unavailable")?
        .take(64*1024*1024+1).read_to_end(&mut raw);
    if result.is_err()||raw.len()>64*1024*1024 {
        let _=child.kill();let _=child.wait();return Err("Git inventory exceeds bound or failed".into());
    }
    if !child.wait().map_err(|_|"Git failed")?.success(){return Err("Git tree unavailable".into());}
    let sources=inventory(&raw).map_err(|e|format!("Invalid inventory: {e:?}"))?;
    println!("Native Rust Migration inventory | revision {revision}");
    println!("Eligible Python source files: {}",sources.len());
    for source in sources {println!("{}\t{}",source.blob,source.path);}
    println!("Inventory only: no model calls, compilation, source changes or migration credit.");
    Ok(())
}
fn main()->ExitCode{match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}}}
