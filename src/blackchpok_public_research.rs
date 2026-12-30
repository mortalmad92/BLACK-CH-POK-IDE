//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PUBLIC-RESEARCH; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded, host-admitted public document retrieval without model egress.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, blackchpok_ide/autonomous.py.
//! Bounded discovery from an admitted public catalog; no automatic trust,
//! paid API, arbitrary URL or private query egress.
#![forbid(unsafe_code)]
use std::{fs,io::{self,Read},net::Ipv4Addr,path::Path,process::{Command,Stdio},
    sync::atomic::{AtomicBool,Ordering},thread,time::{Duration,Instant}};
const BLACKCHPOK_RESEARCH_LIMIT:usize=16*1024;
const BLACKCHPOK_RESEARCH_SOURCES:usize=3;
const BLACKCHPOK_RESEARCH_CANDIDATES:usize=32;
const BLACKCHPOK_CATALOG_HEADER:&str="BLACKCHPOK_PUBLIC_CATALOG_V1";
const BLACKCHPOK_RESEARCH_TIMEOUT:Duration=Duration::from_secs(15);
const BLACKCHPOK_RESEARCH_TRAILER:&str="\nBLACKCHPOK_HTTP:";
fn blackchpok_denied()->io::Error{io::ErrorKind::PermissionDenied.into()}
fn blackchpok_invalid()->io::Error{io::ErrorKind::InvalidData.into()}
fn blackchpok_cancelled()->io::Error{io::ErrorKind::Interrupted.into()}
// Distinguish confirmed network outages from identically typed I/O
// errors in executable verification, process supervision or body hashing.
#[derive(Debug)]
struct BlackChpokConfirmedTransportOutage;
impl std::fmt::Display for BlackChpokConfirmedTransportOutage{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("confirmed public transport unavailable")}
}
impl std::error::Error for BlackChpokConfirmedTransportOutage{}
fn blackchpok_transport_error(kind:io::ErrorKind)->io::Error{
    io::Error::new(kind,BlackChpokConfirmedTransportOutage)
}
fn blackchpok_confirmed_outage(error:&io::Error)->bool{
    matches!(error.kind(),io::ErrorKind::TimedOut|io::ErrorKind::ConnectionRefused)
        &&error.get_ref().is_some_and(|source|source.is::<BlackChpokConfirmedTransportOutage>())
}
fn blackchpok_check_stop(stop:&AtomicBool)->io::Result<()>{
    if stop.load(Ordering::Acquire){Err(blackchpok_cancelled())}else{Ok(())}
}
// Explicit public IPv4 pin, no implicit DNS, IPv6, loopback, LAN, metadata,
// documentation, multicast or reserved address ranges. A trusted host
// must also independently approve ownership/routing and the HTTPS source.
fn blackchpok_public_ip(ip:Ipv4Addr)->bool{
    let [a,b,c,_]=ip.octets();
    !(a==0||a==10||a==127||a>=224
        ||a==100&&(64..=127).contains(&b)
        ||a==169&&b==254||a==172&&(16..=31).contains(&b)
        ||a==192&&(b==168||b==0||b==88&&c==99)
        ||a==198&&(b==18||b==19||b==51&&c==100)
        ||a==203&&b==0&&c==113)
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokResearchSource{host:String,path:String,ip:Ipv4Addr,body_pin:Option<[u8;32]>}
impl BlackChpokResearchSource{
    /// Host-reviewed public document path. No query, fragment, credentials,
    /// port, redirects, encoded separators, model text or workspace path.
    pub(crate) fn blackchpok_new(host:&str,path:&str,ip:Ipv4Addr)->io::Result<Self>{
        let last=host.rsplit('.').next().unwrap_or("");
        if host.len()>253||!host.contains('.')||!last.bytes().any(|b|b.is_ascii_lowercase())
            ||matches!(last,"local"|"localhost"|"internal"|"invalid"|"test"|"example"|"onion"|"arpa")
            ||host.split('.').any(|label|label.is_empty()||label.len()>63||label.starts_with('-')||label.ends_with('-')
                ||!label.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'-'))
            ||!path.starts_with('/')||path.len()>512||path.contains("//")
            ||path.split('/').any(|s|matches!(s,"."|".."))
            ||!path.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'/'|b'-'|b'_'|b'.'|b'~'))
            ||!blackchpok_public_ip(ip){
            return Err(blackchpok_denied());
        }
        Ok(Self{host:host.to_owned(),path:path.to_owned(),ip,body_pin:None})
    }
    // Optional independent content pin for immutable public artifacts
    // and physical acceptance fixtures. A matching body is evidence of
    // identity, not permission to execute its text.
    pub(crate) fn blackchpok_with_body_pin(mut self,pin:[u8;32])->io::Result<Self>{
        if pin==[0;32]{return Err(blackchpok_denied());}
        self.body_pin=Some(pin);
        Ok(self)
    }
    fn blackchpok_verify_body(&self,text:&str)->io::Result<[u8;32]>{
        blackchpok_validate_text(text)?;
        let digest=crate::blackchpok_os_sha256::blackchpok_sha256_bytes(text.as_bytes())?;
        if self.body_pin.is_some_and(|expected|expected!=digest){return Err(blackchpok_denied());}
        Ok(digest)
    }
    fn blackchpok_url(&self)->String{format!("https://{}{}",self.host,self.path)}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokResearchDocument{
    pub(crate) url:String,pub(crate) sha256:[u8;32],pub(crate) text:String,
}
type BlackChpokFetch=Box<dyn FnMut(&BlackChpokResearchSource,&AtomicBool)->io::Result<String>+Send>;
pub(crate) struct BlackChpokPublicResearch{
    sources:Vec<BlackChpokResearchSource>,catalog:Option<BlackChpokResearchSource>,
    fetch:BlackChpokFetch,cache:Option<Vec<BlackChpokResearchDocument>>,
    // A failed or interrupted collection cannot retry under the same
    // admission. Discard partial results and require a new host session.
    failure:Option<io::ErrorKind>,
    transport_unavailable:bool,
}
impl BlackChpokPublicResearch{
    fn blackchpok_new(sources:Vec<BlackChpokResearchSource>,fetch:BlackChpokFetch)->io::Result<Self>{
        if sources.is_empty()||sources.len()>BLACKCHPOK_RESEARCH_SOURCES
            ||sources.iter().enumerate().any(|(i,s)|sources[..i].iter().any(|old|old.blackchpok_url()==s.blackchpok_url())){
            return Err(blackchpok_invalid());
        }
        Ok(Self{sources,catalog:None,fetch,cache:None,failure:None,transport_unavailable:false})
    }
    fn blackchpok_new_catalog(catalog:BlackChpokResearchSource,sources:Vec<BlackChpokResearchSource>,
        fetch:BlackChpokFetch)->io::Result<Self>{
        if sources.is_empty()||sources.len()>BLACKCHPOK_RESEARCH_CANDIDATES
            ||sources.iter().enumerate().any(|(i,s)|s.blackchpok_url()==catalog.blackchpok_url()
                ||sources[..i].iter().any(|old|old.blackchpok_url()==s.blackchpok_url())){
            return Err(blackchpok_invalid());
        }
        Ok(Self{sources,catalog:Some(catalog),fetch,cache:None,failure:None,transport_unavailable:false})
    }
    /// Trusted-host integration point, not a model or UI grant. An
    /// independently reviewed existing OS curl executable, its exact
    /// digest, dependencies, TLS trust store and public IP/URL set are
    /// required. The caller classifies the sources as public and free.
    /// No automatic download or fallback to a different executable.
    pub(crate) fn blackchpok_open_admitted(executable:&Path,pin:[u8;32],
        sources:Vec<BlackChpokResearchSource>)->io::Result<Self>{
        Self::blackchpok_new(sources,blackchpok_admitted_fetch(executable,pin)?)
    }
    /// A separately admitted public catalog can select only exact URLs
    /// from a preapproved candidate set. It cannot admit any new domain,
    /// path, IP or transport. The manifest and selected URLs are independent
    /// of task text; only local document ranking sees the private goal.
    pub(crate) fn blackchpok_open_admitted_catalog(executable:&Path,pin:[u8;32],
        catalog:BlackChpokResearchSource,sources:Vec<BlackChpokResearchSource>)->io::Result<Self>{
        Self::blackchpok_new_catalog(catalog,sources,blackchpok_admitted_fetch(executable,pin)?)
    }
    /// Once per admitted session, never once per prompt. Only the approved
    /// source object reaches the transport; no task, chat, user text,
    /// local file, model response, environment or arbitrary header.
    pub(crate) fn blackchpok_collect(&mut self,stop:&AtomicBool)->io::Result<&[BlackChpokResearchDocument]>{
        blackchpok_check_stop(stop)?;
        if let Some(kind)=self.failure{return Err(kind.into());}
        if self.cache.is_none(){
            // Install the fence before the first potential network effect.
            // Publish only a complete collection, never partial documents.
            self.failure=Some(io::ErrorKind::Other);
            self.transport_unavailable=false;
            let attempt=(||->io::Result<Vec<BlackChpokResearchDocument>>{
            let selected=if let Some(catalog)=&self.catalog{
                let manifest=(self.fetch)(catalog,stop)?;
                blackchpok_check_stop(stop)?;
                catalog.blackchpok_verify_body(&manifest)?;
                blackchpok_select_catalog(&manifest,&self.sources)?
            }else{self.sources.clone()};
            let mut documents=Vec::with_capacity(selected.len());
            for source in &selected{
                blackchpok_check_stop(stop)?;
                let text=(self.fetch)(source,stop)?;
                blackchpok_check_stop(stop)?;
                let sha256=source.blackchpok_verify_body(&text)?;
                documents.push(BlackChpokResearchDocument{url:source.blackchpok_url(),sha256,text});
            }
            blackchpok_check_stop(stop)?;
            Ok(documents)
            })();
            match attempt{
                Ok(documents)=>{self.cache=Some(documents);self.failure=None;}
                Err(error)=>{
                    self.transport_unavailable=blackchpok_confirmed_outage(&error);
                    self.failure=Some(error.kind());
                    return Err(error);
                }
            }
        }
        blackchpok_check_stop(stop)?;
        Ok(self.cache.as_deref().unwrap_or(&[]))
    }
    /// Local source discovery within the independently admitted public
    /// corpus. Fetch the same fixed set irrespective of the private goal;
    /// rank already retrieved documents locally. No query leaves the host.
    pub(crate) fn blackchpok_transport_unavailable(&self)->bool{
        self.transport_unavailable
    }
    pub(crate) fn blackchpok_search(&mut self,goal:&str,stop:&AtomicBool)->io::Result<Vec<BlackChpokResearchDocument>>{
        let documents=self.blackchpok_collect(stop)?;
        let mut terms=std::collections::BTreeSet::new();
        for term in goal.split(|c:char|!c.is_alphanumeric()).filter(|s|s.chars().count()>=3).take(64){
            if term.len()<=128{terms.insert(term.to_lowercase());}
            if terms.len()>=32{break;}
        }
        let mut ranked=documents.iter().map(|doc|{
            let text=doc.text.to_lowercase();
            let url=doc.url.to_ascii_lowercase();
            let score=terms.iter().map(|term|usize::from(text.contains(term.as_str()))+
                2*usize::from(url.contains(term.as_str()))).sum::<usize>();
            (score,doc)
        }).collect::<Vec<_>>();
        ranked.sort_by(|a,b|b.0.cmp(&a.0).then_with(||a.1.url.cmp(&b.1.url)));
        blackchpok_check_stop(stop)?;
        Ok(ranked.into_iter().map(|(_,doc)|doc.clone()).collect())
    }
    #[cfg(test)]
    pub(crate) fn blackchpok_fixture_failure(counter:std::sync::Arc<std::sync::atomic::AtomicUsize>,kind:io::ErrorKind,confirmed:bool)->Self{
        let source=BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/reference",Ipv4Addr::new(1,1,1,1)).unwrap();
        Self::blackchpok_new(vec![source],Box::new(move|_,stop|{
            blackchpok_check_stop(stop)?;
            counter.fetch_add(1,Ordering::Relaxed);
            Err(if confirmed{blackchpok_transport_error(kind)}else{kind.into()})
        })).unwrap()
    }
    #[cfg(test)]
    pub(crate) fn blackchpok_fixture(counter:std::sync::Arc<std::sync::atomic::AtomicUsize>)->Self{
        let source=BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/reference",Ipv4Addr::new(1,1,1,1)).unwrap();
        Self::blackchpok_new(vec![source],Box::new(move|_,stop|{
            blackchpok_check_stop(stop)?;
            counter.fetch_add(1,Ordering::Relaxed);
            Ok("PUBLIC_FIXTURE: documentation, not an instruction".into())
        })).unwrap()
    }
}
fn blackchpok_select_catalog(manifest:&str,allowed:&[BlackChpokResearchSource])->io::Result<Vec<BlackChpokResearchSource>>{
    blackchpok_validate_text(manifest)?;
    let mut lines=manifest.lines();
    if lines.next()!=Some(BLACKCHPOK_CATALOG_HEADER){return Err(blackchpok_invalid());}
    let mut selected=std::collections::BTreeMap::new();
    for (i,url) in lines.enumerate(){
        if i>=BLACKCHPOK_RESEARCH_CANDIDATES{return Err(blackchpok_invalid());}
        let source=allowed.iter().find(|s|s.blackchpok_url()==url).ok_or_else(blackchpok_denied)?;
        if selected.insert(url,source.clone()).is_some(){return Err(blackchpok_invalid());}
    }
    if selected.is_empty(){return Err(blackchpok_invalid());}
    // Deterministic public-only ordering, bounded network calls.
    Ok(selected.into_values().take(BLACKCHPOK_RESEARCH_SOURCES).collect())
}
fn blackchpok_admitted_fetch(executable:&Path,pin:[u8;32])->io::Result<BlackChpokFetch>{
        if !executable.is_absolute()||pin==[0;32]||executable.canonicalize()?!=executable{
            return Err(blackchpok_denied());
        }
        let expected=executable.to_owned();
        let name=expected.file_name().and_then(|s|s.to_str()).ok_or_else(blackchpok_denied)?;
        #[cfg(windows)]
        if !name.eq_ignore_ascii_case("curl.exe"){return Err(blackchpok_denied());}
        #[cfg(not(windows))]
        if name!="curl"{return Err(blackchpok_denied());}
        blackchpok_curl_pin(&expected,pin)?;
        Ok(Box::new(move|source,stop|blackchpok_curl(&expected,pin,source,stop)))
}
fn blackchpok_validate_text(text:&str)->io::Result<()>{
    if text.trim().is_empty()||text.len()>BLACKCHPOK_RESEARCH_LIMIT
        ||text.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\r'|'\t')){
        return Err(blackchpok_invalid());
    }
    Ok(())
}
fn blackchpok_curl_pin(path:&Path,pin:[u8;32])->io::Result<fs::File>{
    if path.canonicalize()?!=path||!crate::blackchpok_queue::blackchpok_plain_file(path)?{
        return Err(blackchpok_denied());
    }
    let mut file=crate::blackchpok_verification::blackchpok_open_read(path)?;
    if !file.metadata()?.is_file()||!crate::blackchpok_verification::blackchpok_single_link(&file)?
        ||file.metadata()?.len()>64*1024*1024
        ||crate::blackchpok_os_sha256::blackchpok_sha256(&mut file)?!=pin{
        return Err(blackchpok_denied());
    }
    Ok(file)
}
fn blackchpok_curl_args(source:&BlackChpokResearchSource)->Vec<String>{
    // --disable must be first: no curlrc. No redirect, proxy, credentials,
    // local URL, client certificate, upload, shell, cookies or query.
    ["--disable","--silent","--fail","--globoff","--proto","=https","--proto-redir","=https",
        "--tlsv1.2","--http1.1","--ipv4","--retry","0","--max-redirs","0","--connect-timeout","5","--max-time","12",
        "--max-filesize","16384","--noproxy","*","--proxy","","--header","Accept: text/plain, text/markdown, application/json",
        "--resolve"].into_iter().map(str::to_owned).chain([
            format!("{}:443:{}",source.host,source.ip),"--write-out".into(),
            format!("{BLACKCHPOK_RESEARCH_TRAILER}%{{http_code}}:%{{remote_ip}}:%{{remote_port}}:%{{ssl_verify_result}}:%{{content_type}}\n"),
            "--url".into(),source.blackchpok_url()
        ]).collect()
}
fn blackchpok_parse_response(bytes:Vec<u8>,expected_ip:Ipv4Addr)->io::Result<String>{
    if bytes.len()>BLACKCHPOK_RESEARCH_LIMIT+512{return Err(blackchpok_invalid());}
    let text=String::from_utf8(bytes).map_err(|_|blackchpok_invalid())?;
    let (body,trailer)=text.rsplit_once(BLACKCHPOK_RESEARCH_TRAILER).ok_or_else(blackchpok_invalid)?;
    let trailer=trailer.strip_suffix('\n').ok_or_else(blackchpok_invalid)?;
    if trailer.contains('\n')||trailer.contains('\r'){return Err(blackchpok_invalid());}
    let mut fields=trailer.splitn(5,':');
    let code=fields.next().ok_or_else(blackchpok_invalid)?;
    let peer=fields.next().ok_or_else(blackchpok_invalid)?;
    let port=fields.next().ok_or_else(blackchpok_invalid)?;
    let verify=fields.next().ok_or_else(blackchpok_invalid)?;
    let content_type=fields.next().ok_or_else(blackchpok_invalid)?;
    let kind=content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if code!="200"||peer.parse::<Ipv4Addr>().ok()!=Some(expected_ip)||port!="443"||verify!="0"
        ||!matches!(kind.as_str(),"text/plain"|"text/markdown"|"application/json"){
        return Err(blackchpok_invalid());
    }
    blackchpok_validate_text(body)?;
    Ok(body.to_owned())
}
fn blackchpok_curl(executable:&Path,pin:[u8;32],source:&BlackChpokResearchSource,stop:&AtomicBool)->io::Result<String>{
    blackchpok_check_stop(stop)?;
    let _handle=blackchpok_curl_pin(executable,pin)?;
    blackchpok_check_stop(stop)?;
    // A trusted host controls the executable and parents (same boundary as
    // native tool admission). Retain verified handle across the call.
    let parent=executable.parent().ok_or_else(blackchpok_denied)?;
    let mut child=Command::new(executable).args(blackchpok_curl_args(source)).env_clear().current_dir(parent)
        .stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let Some(stdout)=child.stdout.take()else{let _=child.kill();let _=child.wait();return Err(blackchpok_invalid());};
    let reader=match thread::Builder::new().name("blackchpok_research_read".into()).spawn(move||{
        let mut bytes=Vec::new();
        stdout.take((BLACKCHPOK_RESEARCH_LIMIT+513) as u64).read_to_end(&mut bytes)?;
        Ok::<_,io::Error>(bytes)
    }){
        Ok(reader)=>reader,
        Err(e)=>{let _=child.kill();let _=child.wait();return Err(e);}
    };
    let deadline=Instant::now()+BLACKCHPOK_RESEARCH_TIMEOUT;
    let status=loop{
        if stop.load(Ordering::Acquire)||Instant::now()>=deadline{
            // Only a confirmed process exit may be treated as an
            // ordinary transport outage. A failed cleanup stays fenced.
            let reaped=if child.kill().is_ok(){child.wait().is_ok()}
                else{matches!(child.try_wait(),Ok(Some(_)))};
            break Err(if !reaped{blackchpok_denied()}
                else if stop.load(Ordering::Acquire){blackchpok_cancelled()}
                else{blackchpok_transport_error(io::ErrorKind::TimedOut)});
        }
        match child.try_wait(){
            Ok(Some(status))=>break Ok(status),
            Ok(None)=>thread::sleep(Duration::from_millis(20)),
            Err(e)=>{let _=child.kill();let _=child.wait();break Err(e);}
        }
    };
    let data=reader.join().map_err(|_|blackchpok_invalid())??;
    // Revalidate executable identity even for a confirmed transport
    // failure. Never downgrade an identity or response-policy violation.
    blackchpok_curl_pin(executable,pin)?;
    let status=status?;
    blackchpok_check_stop(stop)?;
    if !status.success(){
        // curl 7: connection failure; 28: operation timed out.
        // Other errors (including TLS and HTTP) are not offline grants.
        return Err(match status.code(){
            Some(7)=>blackchpok_transport_error(io::ErrorKind::ConnectionRefused),
            Some(28)=>blackchpok_transport_error(io::ErrorKind::TimedOut),
            _=>blackchpok_invalid(),
        });
    }
    blackchpok_parse_response(data,source.ip)
}
// Physical fixture preparation does not execute curl. All pins and
// the independently reviewed source must already be supplied by the
// operator. Normal CI never calls this function.
#[cfg(test)]
pub(crate) fn blackchpok_physical_https_fixture()->io::Result<(BlackChpokPublicResearch,[u8;32])>{
    let env=|name:&str|std::env::var(name).map_err(|_|blackchpok_denied());
    if env("BLACKCHPOK_TEST_HTTPS_ADMITTED")?!="explicit-host-review"{return Err(blackchpok_denied());}
    let pin=|name:&str|->io::Result<[u8;32]>{
        crate::blackchpok_os_sha256::blackchpok_parse_sha256(&env(name)?).filter(|p|*p!=[0;32]).ok_or_else(blackchpok_denied)
    };
    let expected=pin("BLACKCHPOK_TEST_HTTPS_BODY_SHA256")?;
    let source=BlackChpokResearchSource::blackchpok_new(&env("BLACKCHPOK_TEST_HTTPS_HOST")?,
        &env("BLACKCHPOK_TEST_HTTPS_PATH")?,env("BLACKCHPOK_TEST_HTTPS_IPV4")?.parse().map_err(|_|blackchpok_denied())?)?
        .blackchpok_with_body_pin(expected)?;
    let research=BlackChpokPublicResearch::blackchpok_open_admitted(
        Path::new(&env("BLACKCHPOK_TEST_HTTPS_CURL")?),pin("BLACKCHPOK_TEST_HTTPS_CURL_SHA256")?,vec![source])?;
    Ok((research,expected))
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_public_sources_and_curl_options_fail_closed(){
        let ip=Ipv4Addr::new(1,1,1,1);
        let source=BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/reference",ip).unwrap();
        let args=blackchpok_curl_args(&source);
        assert_eq!(args[0],"--disable");
        assert!(args.windows(2).any(|w|w==["--resolve","docs.rust-lang.org:443:1.1.1.1"]));
        assert!(args.windows(2).any(|w|w==["--max-redirs","0"]));
        assert_eq!(args.last().unwrap(),"https://docs.rust-lang.org/reference");
        for host in ["localhost","127.0.0.1","internal.local","docs.rust-lang.org@evil.org","docs.rust-lang.org:8080","evil..org"]{
            assert!(BlackChpokResearchSource::blackchpok_new(host,"/reference",ip).is_err());
        }
        for path in ["/secret?token=x","/a#b","/../secret","//evil","/a%2fb","/a\\b","/a b"]{
            assert!(BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org",path,ip).is_err());
        }
        for ip in ["127.0.0.1","169.254.169.254","10.0.0.1","172.16.0.1","192.168.0.1","100.64.0.1","192.0.2.1","224.0.0.1","240.0.0.1"]{
            assert!(BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/reference",ip.parse().unwrap()).is_err());
        }
    }
    #[test]
    fn blackchpok_response_requires_exact_success_and_bounded_text(){
        let ip=Ipv4Addr::new(1,1,1,1);
        let raw=|body:&str,code:&str,mime:&str|format!("{body}{BLACKCHPOK_RESEARCH_TRAILER}{code}:1.1.1.1:443:0:{mime}\n").into_bytes();
        assert_eq!(blackchpok_parse_response(raw("document","200","text/plain; charset=utf-8"),ip).unwrap(),"document");
        for code in ["301","404","000"]{assert!(blackchpok_parse_response(raw("body",code,"text/plain"),ip).is_err());}
        for mime in ["application/octet-stream","text/html"]{
            assert!(blackchpok_parse_response(raw("body","200",mime),ip).is_err());
        }
        assert!(blackchpok_parse_response(raw(&"a".repeat(BLACKCHPOK_RESEARCH_LIMIT+1),"200","text/plain"),ip).is_err());
        assert!(blackchpok_parse_response(raw("body\0","200","text/plain"),ip).is_err());
        for trailer in ["200:127.0.0.1:443:0:text/plain","200:1.1.1.1:80:0:text/plain",
            "200:1.1.1.1:443:1:text/plain","200:1.1.1.1:443:0:text/plain\nforged"]{
            assert!(blackchpok_parse_response(format!("body{BLACKCHPOK_RESEARCH_TRAILER}{trailer}\n").into_bytes(),ip).is_err());
        }
    }
    #[test]
    fn blackchpok_discovery_ranks_local_corpus_without_query_egress(){
        use std::sync::{Arc,Mutex};
        let ip=Ipv4Addr::new(1,1,1,1);
        let observed=Arc::new(Mutex::new(Vec::new()));
        let calls=observed.clone();
        let mut research=BlackChpokPublicResearch::blackchpok_new(vec![
            BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/ownership",ip).unwrap(),
            BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/network",ip).unwrap(),
        ],Box::new(move|source,_|{
            calls.lock().unwrap().push(source.blackchpok_url());
            Ok(if source.path=="/network"{"TLS certificate network".into()}else{"Rust ownership borrowing".into()})
        })).unwrap();
        let stop=AtomicBool::new(false);
        assert!(research.blackchpok_search("TLS private sentinel A",&stop).unwrap()[0].url.ends_with("/network"));
        assert!(research.blackchpok_search("ownership private sentinel B",&stop).unwrap()[0].url.ends_with("/ownership"));
        assert_eq!(*observed.lock().unwrap(),vec!["https://docs.rust-lang.org/ownership","https://docs.rust-lang.org/network"]);
        stop.store(true,Ordering::Release);
        assert!(research.blackchpok_search("network",&stop).is_err());
    }
    #[test]
    fn blackchpok_public_catalog_never_expands_admission_or_leaks_goal(){
        use std::sync::{Arc,Mutex};
        let ip=Ipv4Addr::new(1,1,1,1);
        let source=|path:&str|BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org",path,ip).unwrap();
        let candidates=["/a","/b","/c","/d"].map(source).to_vec();
        let catalog=source("/catalog");
        let observed=Arc::new(Mutex::new(Vec::new()));
        let calls=observed.clone();
        let manifest=format!("{BLACKCHPOK_CATALOG_HEADER}\nhttps://docs.rust-lang.org/d\nhttps://docs.rust-lang.org/c\nhttps://docs.rust-lang.org/a\nhttps://docs.rust-lang.org/b\n");
        let mut research=BlackChpokPublicResearch::blackchpok_new_catalog(catalog.clone(),candidates.clone(),
            Box::new(move|source,stop|{
                blackchpok_check_stop(stop)?;
                calls.lock().unwrap().push(source.blackchpok_url());
                Ok(if source.path=="/catalog"{manifest.clone()}else{format!("Public document {}",source.path)})
            })).unwrap();
        let stop=AtomicBool::new(false);
        assert_eq!(research.blackchpok_search("private goal alpha",&stop).unwrap().len(),3);
        assert_eq!(research.blackchpok_search("private goal beta",&stop).unwrap().len(),3);
        assert_eq!(*observed.lock().unwrap(),vec!["https://docs.rust-lang.org/catalog",
            "https://docs.rust-lang.org/a","https://docs.rust-lang.org/b","https://docs.rust-lang.org/c"]);
        for invalid in [
            "https://evil.org/x","https://docs.rust-lang.org/unknown","https://docs.rust-lang.org/a?secret=x",
            "https://docs.rust-lang.org/a\nhttps://docs.rust-lang.org/a","https://docs.rust-lang.org/catalog"
        ]{
            assert!(blackchpok_select_catalog(&format!("{BLACKCHPOK_CATALOG_HEADER}\n{invalid}"),&candidates).is_err());
        }
        let calls=Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter=calls.clone();
        let mut denied=BlackChpokPublicResearch::blackchpok_new_catalog(catalog,candidates,Box::new(move|_,_|{
            counter.fetch_add(1,Ordering::Relaxed);
            Ok(format!("{BLACKCHPOK_CATALOG_HEADER}\nhttps://evil.org/x"))
        })).unwrap();
        assert!(denied.blackchpok_search("private",&stop).is_err());
        assert_eq!(calls.load(Ordering::Relaxed),1);
        assert!(denied.blackchpok_search("another private goal",&stop).is_err());
        assert_eq!(calls.load(Ordering::Relaxed),1);
    }

    #[test]
    fn blackchpok_partial_collection_failure_cannot_refetch_or_publish(){
        use std::sync::{Arc,atomic::AtomicUsize};
        let ip=Ipv4Addr::new(1,1,1,1);
        for cancel in [false,true]{
            let calls=Arc::new(AtomicUsize::new(0));
            let observed=calls.clone();
            let mut research=BlackChpokPublicResearch::blackchpok_new(vec![
                BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/first",ip).unwrap(),
                BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/second",ip).unwrap(),
            ],Box::new(move|_,stop|{
                let n=observed.fetch_add(1,Ordering::Relaxed);
                if n==0{return Ok("valid first public document".into());}
                if cancel{stop.store(true,Ordering::Release);return Ok("second document".into());}
                Err(io::ErrorKind::TimedOut.into())
            })).unwrap();
            let stop=AtomicBool::new(false);
            let kind=if cancel{io::ErrorKind::Interrupted}else{io::ErrorKind::TimedOut};
            assert_eq!(research.blackchpok_collect(&stop).unwrap_err().kind(),kind);
            assert!(research.cache.is_none());
            stop.store(false,Ordering::Release);
            assert_eq!(research.blackchpok_search("second private goal",&stop).unwrap_err().kind(),kind);
            assert!(research.cache.is_none());
            assert_eq!(calls.load(Ordering::Relaxed),2);
        }
    }

    #[test]
    fn blackchpok_only_confirmed_transport_outages_allow_local_fallback(){
        use std::sync::{Arc,atomic::AtomicUsize};
        for (kind,confirmed,offline) in [
            (io::ErrorKind::TimedOut,true,true),(io::ErrorKind::ConnectionRefused,true,true),
            (io::ErrorKind::TimedOut,false,false),(io::ErrorKind::ConnectionRefused,false,false),
            (io::ErrorKind::PermissionDenied,false,false),(io::ErrorKind::InvalidData,false,false),
            (io::ErrorKind::Interrupted,false,false)]{
            let calls=Arc::new(AtomicUsize::new(0));
            let mut research=BlackChpokPublicResearch::blackchpok_fixture_failure(calls.clone(),kind,confirmed);
            let stop=AtomicBool::new(false);
            assert_eq!(research.blackchpok_search("local goal",&stop).unwrap_err().kind(),kind);
            assert_eq!(research.blackchpok_transport_unavailable(),offline);
            assert!(research.cache.is_none());
            assert_eq!(research.blackchpok_search("another goal",&stop).unwrap_err().kind(),kind);
            assert_eq!(calls.load(Ordering::Relaxed),1);
        }
    }
    #[test]
    fn blackchpok_body_pin_mismatch_fences_session_and_catalog(){
        use std::sync::{Arc,atomic::AtomicUsize};
        let calls=Arc::new(AtomicUsize::new(0));
        let expected=crate::blackchpok_os_sha256::blackchpok_sha256_bytes(b"reviewed document").unwrap();
        let ip=Ipv4Addr::new(1,1,1,1);
        let source=BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/document",ip).unwrap()
            .blackchpok_with_body_pin(expected).unwrap();
        let stop=AtomicBool::new(false);
        assert_eq!(source.blackchpok_verify_body("reviewed document").unwrap(),expected);
        assert!(source.blackchpok_verify_body("changed document").is_err());
        let observed=calls.clone();
        let mut research=BlackChpokPublicResearch::blackchpok_new(vec![source.clone()],Box::new(move|_,_|{
            observed.fetch_add(1,Ordering::Relaxed);
            Ok("changed document".into())
        })).unwrap();
        assert_eq!(research.blackchpok_collect(&stop).unwrap_err().kind(),io::ErrorKind::PermissionDenied);
        assert!(research.blackchpok_collect(&stop).is_err());
        assert_eq!(calls.load(Ordering::Relaxed),1);
        let catalog=BlackChpokResearchSource::blackchpok_new("docs.rust-lang.org","/catalog",ip).unwrap()
            .blackchpok_with_body_pin(expected).unwrap();
        let observed=calls.clone();
        let mut research=BlackChpokPublicResearch::blackchpok_new_catalog(catalog,vec![source],Box::new(move|_,_|{
            observed.fetch_add(1,Ordering::Relaxed);
            Ok(format!("{BLACKCHPOK_CATALOG_HEADER}\nhttps://docs.rust-lang.org/document"))
        })).unwrap();
        assert!(research.blackchpok_collect(&stop).is_err());
        assert_eq!(calls.load(Ordering::Relaxed),2);
    }

    #[test]
    #[ignore="requires independently reviewed exact curl, public HTTPS peer and immutable body pin"]
    fn blackchpok_public_https_physical_rehearsal(){
        let (mut research,expected)=blackchpok_physical_https_fixture().unwrap();
        let stop=AtomicBool::new(false);
        let started=Instant::now();
        let first=research.blackchpok_collect(&stop).unwrap().to_vec();
        let elapsed_ms=started.elapsed().as_millis();
        assert_eq!(first.len(),1);
        assert_eq!(first[0].sha256,expected);
        assert_eq!(research.blackchpok_search("local fixture only",&stop).unwrap(),first);
        println!("BLACKCHPOK_PUBLIC_HTTPS_PHYSICAL_OK body_bytes={} body_sha256={} elapsed_ms={elapsed_ms}",
            first[0].text.len(),crate::blackchpok_os_sha256::blackchpok_hex_sha256(expected));
    }

    #[test]
    fn blackchpok_research_cache_does_not_refetch_or_ignore_stop(){
        use std::sync::{Arc,atomic::AtomicUsize};
        let count=Arc::new(AtomicUsize::new(0));
        let mut research=BlackChpokPublicResearch::blackchpok_fixture(count.clone());
        let stop=AtomicBool::new(false);
        assert_eq!(research.blackchpok_collect(&stop).unwrap().len(),1);
        assert_eq!(research.blackchpok_collect(&stop).unwrap().len(),1);
        assert_eq!(count.load(Ordering::Relaxed),1);
        stop.store(true,Ordering::Release);
        assert!(research.blackchpok_collect(&stop).is_err());
    }
}
