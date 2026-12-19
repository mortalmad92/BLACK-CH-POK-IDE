//! Explicit native inventory audit, no Python or source execution.
use blackchpok_point_edit::native_migration::{inventory,Endpoint,CatalogRule,catalog_models,synthetic_probe_payload,verify_synthetic_reply};
use std::{env,process::{Command,ExitCode,Stdio},io::{Read,Write},path::Path,net::{IpAddr,Ipv4Addr,ToSocketAddrs}};

// Conservative IPv4 allowlist. IPv6 is not used by this diagnostic.
// All returned IPv4 answers must be public; pin the selected address
// through curl --resolve so DNS rebinding cannot change the target.
fn public_v4(ip:Ipv4Addr)->bool{
    let [a,b,c,_]=ip.octets();
    !(a==0||a==10||a==127||a>=224||(a==100&&(64..=127).contains(&b))
        ||(a==169&&b==254)||(a==172&&(16..=31).contains(&b))
        ||(a==192&&(b==168||b==0||b==88&&c==99))
        ||(a==198&&(b==18||b==19||b==51&&c==100))
        ||(a==203&&b==0&&c==113))
}
fn pinned_v4(endpoint:&Endpoint)->Result<Ipv4Addr,String>{
    let mut addresses=(endpoint.host(),443).to_socket_addrs().map_err(|_|"DNS resolution failed")?
        .filter_map(|a|match a.ip(){IpAddr::V4(v)=>Some(v),_=>None});
    let first=addresses.next().ok_or("No public IPv4 target")?;
    if !public_v4(first)||addresses.any(|ip|!public_v4(ip)){return Err("Non-public target refused".into());}
    Ok(first)
}
fn request(curl:&Path,endpoint:&Endpoint,payload:Option<&str>)->Result<Vec<u8>,String>{
    if !curl.is_absolute()||!curl.is_file(){return Err("Explicit trusted absolute curl executable required".into());}
    // AI Horde has a different fixed anonymous protocol; this generic
    // diagnostic never impersonates its volunteer-specific admission.
    if endpoint.horde(){return Err("AI Horde requires its dedicated synthetic-only adapter".into());}
    let ip=pinned_v4(endpoint)?;
    let resolve=format!("{}:443:{ip}",endpoint.host());
    let url=if payload.is_some(){endpoint.completion_url()}else{endpoint.catalog_url()};
    let mut cmd=Command::new(curl);
    cmd.env_clear();
    #[cfg(windows)]
    if let Some(root)=env::var_os("SystemRoot"){cmd.env("SystemRoot",root);}
    // -q first: ignore curl config. No proxy, redirect, netrc, credentials,
    // arbitrary header or caller-supplied request body.
    cmd.args(["-q","--silent","--show-error","--noproxy","*","--proxy","","--proto","=https",
        "--proto-redir","=https","--max-redirs","0","--connect-timeout","5","--max-time","25",
        "--max-filesize","4194304","--resolve",&resolve,"--header","Accept: application/json",
        "--write-out","\n%{http_code}"]);
    if payload.is_some(){cmd.args(["--request","POST","--header","Content-Type: application/json","--data-binary","@-"]);}
    let mut child=cmd.arg("--url").arg(url).stdin(if payload.is_some(){Stdio::piped()}else{Stdio::null()})
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"curl unavailable")?;
    if let Some(body)=payload{
        let wrote=child.stdin.take().ok_or("curl input unavailable").and_then(|mut w|w.write_all(body.as_bytes()).map_err(|_|"curl input failed"));
        if let Err(e)=wrote{let _=child.kill();let _=child.wait();return Err(e.into());}
    }
    let mut raw=Vec::new();
    let read=child.stdout.take().ok_or("curl output unavailable")?.take(4*1024*1024+5).read_to_end(&mut raw);
    if read.is_err()||raw.len()>4*1024*1024+4{let _=child.kill();let _=child.wait();return Err("HTTP response exceeds bound".into());}
    if !child.wait().map_err(|_|"curl failed")?.success(){return Err("HTTPS transport failed".into());}
    let n=raw.len().checked_sub(4).ok_or("HTTP status unavailable")?;
    if &raw[n..]!=b"\n200"{return Err("HTTP non-200; no automatic retry or admission".into());}
    raw.truncate(n);Ok(raw)
}
fn diagnostic(args:&[std::ffi::OsString])->Result<(),String>{
    let mode=args[0].to_str().ok_or("Invalid mode")?;
    if args.len()!=4{return Err("Usage: --catalog <absolute curl> <https API base> <suffix|billing|anonymous> OR --probe-model <absolute curl> <https API base> <model>".into());}
    let endpoint=Endpoint::parse(args[2].to_str().ok_or("Invalid endpoint")?).map_err(|_|"Invalid endpoint")?;
    let option=args[3].to_str().ok_or("Invalid option")?;
    let curl=Path::new(&args[1]);
    if mode=="--catalog"{
        let rule=match option{"suffix"=>CatalogRule::FreeSuffix,"billing"=>CatalogRule::FreeBilling,
            "anonymous"=>CatalogRule::AnonymousSynthetic,_=>return Err("Invalid catalog rule".into())};
        let models=catalog_models(&request(curl,&endpoint,None)?,rule).map_err(|_|"Invalid catalog response")?;
        println!("Catalog {} | {} eligible metadata entries (not admitted)",endpoint.url(),models.len());
        for m in models{println!("{m}");}
    }else{
        let payload=synthetic_probe_payload(option).map_err(|_|"Invalid model")?;
        verify_synthetic_reply(&request(curl,&endpoint,Some(&payload))?,option).map_err(|_|"Synthetic response refused")?;
        println!("Synthetic reply verified: {} / {option}; no source-sharing or billing permission granted",endpoint.url());
    }
    Ok(())
}
fn run()->Result<(),String>{
    let args:Vec<_>=env::args_os().skip(1).collect();
    if args.first().is_some_and(|a|a=="--catalog"||a=="--probe-model"){return diagnostic(&args);}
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

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn diagnostic_rejects_private_reserved_and_documentation_addresses(){
        for s in ["127.0.0.1","10.0.0.1","100.64.0.1","169.254.169.254","172.16.0.1","192.168.1.1",
            "192.0.2.1","198.18.0.1","198.51.100.1","203.0.113.1","224.0.0.1","255.255.255.255"]{
            assert!(!public_v4(s.parse().unwrap()),"{s}");
        }
        assert!(public_v4("8.8.8.8".parse().unwrap()));
    }
}
