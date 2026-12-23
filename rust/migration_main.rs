//! Explicit native inventory audit, no Python or source execution.
use blackchpok_point_edit::native_migration::{inventory,Endpoint,CatalogRule,catalog_models,synthetic_probe_payload,verify_synthetic_reply};
use std::{env,process::{Command,ExitCode,Stdio},io::{Read,Write},path::Path,net::{IpAddr,Ipv4Addr,ToSocketAddrs}};

// SM-11: owner free-only migration policy (AGENTS.md, 2026-12-21).
// A historical Free Tier attestation is not permission to use a personal key.
// Retain the reviewed adapter for compatibility, but no setting overrides this gate.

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
    use blackchpok_point_edit::native_discovery::{free_access,free_rule};
    if free_rule(endpoint).is_none(){return Err(format!("Free API policy: {}",free_access(endpoint).label()));}
    if !curl.is_absolute()||!curl.is_file(){return Err("Explicit trusted absolute curl executable required".into());}
    // AI Horde has a different fixed anonymous protocol; this generic
    // diagnostic never impersonates its volunteer-specific admission.
    if endpoint.horde(){return Err("AI Horde requires its dedicated synthetic-only adapter".into());}
    let url=if payload.is_some(){endpoint.completion_url()}else{endpoint.catalog_url()};
    let timeout=blackchpok_point_edit::blackchpok_discovery::blackchpok_request_timeout_seconds(payload);
    request_url(curl,endpoint,&url,payload,4*1024*1024,&timeout.to_string(),"application/json")
}
// Reuse the pinned HTTPS transport for fixed official reference GETs.
// Only trusted internal callers construct URLs; no model-supplied addresses.
fn request_url(curl:&Path,endpoint:&Endpoint,url:&str,payload:Option<&str>,limit:usize,timeout:&str,accept:&str)->Result<Vec<u8>,String>{
    request_url_inner(curl,endpoint,url,payload,limit,timeout,accept,None)
}
fn request_url_inner(curl:&Path,endpoint:&Endpoint,url:&str,payload:Option<&str>,limit:usize,timeout:&str,accept:&str,gemini_key:Option<&str>)->Result<Vec<u8>,String>{
    if gemini_key.is_some(){
        use blackchpok_point_edit::native_discovery::{GEMINI_BASE,GEMINI_FREE_TEXT_MODELS};
        let allowed=endpoint.url()==GEMINI_BASE&&if payload.is_none(){
            url==format!("{GEMINI_BASE}/models?pageSize=100")||url.starts_with(&format!("{GEMINI_BASE}/models?pageSize=100&pageToken="))
        }else{GEMINI_FREE_TEXT_MODELS.iter().any(|model|url==format!("{GEMINI_BASE}/models/{model}:generateContent"))};
        if !allowed{return Err("Free API policy: credential destination refused".into());}
    }
    if !curl.is_absolute()||!curl.is_file(){return Err("Explicit trusted absolute curl executable required".into());}
    if !url.starts_with(&format!("https://{}/",endpoint.host())){return Err("URL host mismatch".into());}
    let ip=pinned_v4(endpoint)?;
    let resolve=format!("{}:443:{ip}",endpoint.host());
    let limit_arg=limit.to_string();
    let accept_header=format!("Accept: {accept}");
    let mut cmd=Command::new(curl);
    cmd.env_clear();
    #[cfg(windows)]
    if let Some(root)=env::var_os("SystemRoot"){cmd.env("SystemRoot",root);}
    // -q first: ignore curl config. No proxy, redirect, netrc, credentials,
    // arbitrary header or caller-supplied request body.
    cmd.args(["-q","--silent","--show-error","--noproxy","*","--proxy","","--proto","=https",
        "--proto-redir","=https","--max-redirs","0","--connect-timeout","5","--max-time",timeout,
        "--max-filesize",&limit_arg,"--resolve",&resolve,"--header",&accept_header,
        "--write-out","\n%{http_code}\n%header{retry-after}"]);
    if gemini_key.is_some(){cmd.args(["--config","-"]);}
    if payload.is_some(){cmd.args(["--request","POST","--header","Content-Type: application/json"]);if gemini_key.is_none(){cmd.args(["--data-binary","@-"]);}}
    let mut child=cmd.arg("--url").arg(url).stdin(if payload.is_some()||gemini_key.is_some(){Stdio::piped()}else{Stdio::null()})
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"curl unavailable")?;
    if let Some(key)=gemini_key{
        let config=gemini_curl_config(key,payload);
        let wrote=config.and_then(|buf|child.stdin.take().ok_or("curl input unavailable").and_then(|mut w|w.write_all(&buf.0).map_err(|_|"curl input failed")));
        if let Err(e)=wrote{let _=child.kill();let _=child.wait();return Err(e.into());}
    }else if let Some(body)=payload{
        let wrote=child.stdin.take().ok_or("curl input unavailable").and_then(|mut w|w.write_all(body.as_bytes()).map_err(|_|"curl input failed"));
        if let Err(e)=wrote{let _=child.kill();let _=child.wait();return Err(e.into());}
    }
    let mut raw=Vec::new();
    let read=child.stdout.take().ok_or("curl output unavailable")?.take(limit as u64+257).read_to_end(&mut raw);
    if read.is_err()||raw.len()>limit+256{let _=child.kill();let _=child.wait();return Err("HTTP response exceeds bound".into());}
    let status=child.wait().map_err(|_|"curl failed")?;
    if !status.success(){
        // A curl timeout cannot establish that all models on the host failed.
        return Err(match status.code(){
            Some(28)=>"HTTPS request timeout",
            Some(35|51|58|59|60|77|83|90|91)=>"TLS handshake failed",
            Some(6)=>"DNS resolution failed",
            _=>"HTTPS transport failed",
        }.into());
    }
    let body=parse_http_output(raw)?;
    if body.len()>limit{return Err("HTTP response exceeds bound".into());}
    Ok(body)
}

// curl 7.84+ write-out header contract. Only an exact decimal delta-seconds
// Retry-After is actionable. HTTP-date, invalid or absent values remain a
// manual quota fence. Never parse instructions from a remote header.
fn parse_http_output(mut raw:Vec<u8>)->Result<Vec<u8>,String>{
    let last=raw.iter().rposition(|&b|b==b'\n').ok_or("HTTP status unavailable")?;
    let status_start=last.checked_sub(4).ok_or("HTTP status unavailable")?;
    if raw[status_start]!=b'\n'||!raw[status_start+1..last].iter().all(u8::is_ascii_digit){
        return Err("HTTP status unavailable".into());
    }
    let status=std::str::from_utf8(&raw[status_start+1..last]).map_err(|_|"HTTP status unavailable")?;
    if status!="200"{
        if status=="429"{
            let header=std::str::from_utf8(&raw[last+1..]).unwrap_or("").trim();
            if !header.is_empty()&&header.bytes().all(|b|b.is_ascii_digit()){
                if let Some(ms)=header.parse::<u64>().ok().and_then(|n|n.checked_mul(1000)){
                    return Err(format!("HTTP status 429 retry-ms {}",ms.max(1)));
                }
            }
        }
        return Err(format!("HTTP status {status}"));
    }
    if status_start>4*1024*1024{return Err("HTTP response exceeds bound".into());}
    raw.truncate(status_start);Ok(raw)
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
        let rule=blackchpok_point_edit::blackchpok_discovery::blackchpok_free_rule(&endpoint).ok_or("Free API policy refused")?;
        let models=catalog_models(&request(curl,&endpoint,None)?,rule).map_err(|_|"Invalid catalog response")?;
        if !models.iter().any(|model|model==option){return Err("Model not eligible in free catalog".into());}
        let payload=synthetic_probe_payload(option).map_err(|_|"Invalid model")?;
        verify_synthetic_reply(&request(curl,&endpoint,Some(&payload))?,option).map_err(|_|"Synthetic response refused")?;
        println!("Synthetic reply verified: {} / {option}; no source-sharing or billing permission granted",endpoint.url());
    }
    Ok(())
}

// Existing Python secrets.py DPAPI format, same-user decryption. No key in
// argv, environment, URL, disk, debug output, or public migration prompt.
struct Secret(Vec<u8>);
impl Drop for Secret{fn drop(&mut self){for b in &mut self.0{unsafe{std::ptr::write_volatile(b,0);}}}}
fn gemini_curl_config(key:&str,body:Option<&str>)->Result<Secret,&'static str>{
    if !blackchpok_point_edit::native_discovery::GeminiConfig::valid_key_format(key){return Err("Credential refused");}
    let mut raw=Secret(Vec::new());raw.0.extend_from_slice(b"header = \"x-goog-api-key: ");raw.0.extend_from_slice(key.as_bytes());raw.0.extend_from_slice(b"\"\n");
    if let Some(body)=body{
        if !body.starts_with('{')||body.len()>1024*1024||body.chars().any(|c|c.is_control()){return Err("Request body refused");}
        raw.0.extend_from_slice(b"data-binary = \"");
        for b in body.bytes(){if matches!(b,b'\\'|b'"'){raw.0.push(b'\\');}raw.0.push(b);}
        raw.0.extend_from_slice(b"\"\n");
    }
    Ok(raw)
}
#[cfg(windows)]
fn decrypt_gemini(cipher:&[u8])->Option<Secret>{
    use std::{ffi::c_void,ptr};
    #[repr(C)]struct Blob{len:u32,data:*mut u8}
    #[link(name="crypt32")]extern "system"{
        fn CryptUnprotectData(input:*const Blob,description:*mut *mut u16,entropy:*const Blob,reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut Blob)->i32;
    }
    #[link(name="kernel32")]extern "system"{fn LocalFree(p:*mut c_void)->*mut c_void;}
    let mut input=cipher.to_vec();let source=Blob{len:u32::try_from(input.len()).ok()?,data:input.as_mut_ptr()};
    let mut out=Blob{len:0,data:ptr::null_mut()};
    // SAFETY: bounded input, no UI or entropy, output freed by LocalFree.
    let ok=unsafe{CryptUnprotectData(&source,ptr::null_mut(),ptr::null(),ptr::null_mut(),ptr::null_mut(),1,&mut out)};
    if ok==0||out.data.is_null(){return None;}
    let key=if (1..=256).contains(&out.len){
        let bytes=unsafe{std::slice::from_raw_parts_mut(out.data,out.len as usize)};
        let result=Secret(bytes.to_vec());for b in bytes{unsafe{ptr::write_volatile(b,0);}}Some(result)
    }else{None};
    unsafe{LocalFree(out.data.cast());}key
}
#[cfg(not(windows))]
fn decrypt_gemini(_:&[u8])->Option<Secret>{None}
type CatalogResult=Result<Vec<u8>,blackchpok_point_edit::native_discovery::Failure>;
#[derive(Default)]
struct GeminiCatalog(std::sync::Mutex<Option<(std::time::Instant,Vec<u8>)>>);
impl GeminiCatalog{
    fn pages(pause:impl Fn()->bool,mut fetch:impl FnMut(&str)->CatalogResult)->CatalogResult{
        use blackchpok_point_edit::native_discovery::{self as d,Failure};
        let mut found=std::collections::BTreeSet::new();let mut next=None;
        let mut tokens=std::collections::BTreeSet::new();
        for _ in 0..5{
            if pause(){return Err(Failure::CatalogStopped);}
            let url=format!("{}/models?pageSize=100{}",d::GEMINI_BASE,next.take().map(|s:String|format!("&pageToken={s}")).unwrap_or_default());
            let raw=fetch(&url)?;
            // Preserve transport failures (particularly 429) even if stop races the reply.
            if pause(){return Err(Failure::CatalogStopped);}
            let (models,token)=d::gemini_catalog_page(&raw)?;found.extend(models);next=token;
            let Some(token)=next.as_ref()else{break};
            if !tokens.insert(token.clone()){return Err(Failure::Rejected);}
        }
        if next.is_some()||found.is_empty(){return Err(Failure::Rejected);}
        Ok(d::gemini_catalog_wire(&found))
    }
    fn read(&self,now:std::time::Instant,authorized:bool,fetch:impl FnOnce()->CatalogResult)->CatalogResult{
        use blackchpok_point_edit::native_discovery::Failure;
        // One cache per immutable configured session. Never cache a key,
        // permission, failed page or response from another provider.
        let mut entry=self.0.lock().map_err(|_|Failure::Worker)?;
        if !authorized{*entry=None;return Err(Failure::Authorization);}
        if let Some((at,wire))=entry.as_ref(){
            if now.checked_duration_since(*at).is_some_and(|age|age.as_secs()<300){
                return Ok(wire.clone());
            }
        }
        *entry=None;
        let wire=fetch()?;
        *entry=Some((now,wire.clone()));
        Ok(wire)
    }
}
struct GeminiSession{path:std::path::PathBuf,config:blackchpok_point_edit::native_discovery::GeminiConfig,catalog:GeminiCatalog}
impl GeminiSession{
    fn open(profile:&Path)->Option<Self>{
        use blackchpok_point_edit::native_discovery::GeminiConfig;
        // Only the native private-profile opt-in. No legacy credential fallback.
        let path=GeminiConfig::owner_path(profile).ok()?;
        let config=GeminiConfig::load(&path).ok()?;
        let session=Self{path,config,catalog:GeminiCatalog::default()};session.key()?;Some(session)
    }
    fn key(&self)->Option<Secret>{
        use blackchpok_point_edit::native_discovery::GeminiConfig;
        let current=GeminiConfig::load(&self.path).ok()?;
        if current!=self.config{return None;}
        let secret=decrypt_gemini(current.ciphertext())?;
        let key=std::str::from_utf8(&secret.0).ok()?;
        current.confirms(key).then_some(secret)
    }
}
struct Curl<'a>(&'a Path);
struct ConfiguredCurl<'a>{curl:&'a Path,gemini:Option<GeminiSession>,paused:&'a (dyn Fn(&Endpoint)->bool+Sync)}
impl blackchpok_point_edit::native_discovery::Transport for ConfiguredCurl<'_>{
    fn configured_public_route(&self,e:&Endpoint)->bool{
        e.url()==blackchpok_point_edit::native_discovery::GEMINI_BASE&&self.gemini.as_ref().is_some_and(|s|s.key().is_some())
    }
    fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,blackchpok_point_edit::native_discovery::Failure>{
        use blackchpok_point_edit::native_discovery::{self as d,Failure};
        if e.url()!=d::GEMINI_BASE{return request(self.curl,e,None).map_err(classify);}
        let session=self.gemini.as_ref().ok_or(Failure::Authorization)?;
        session.catalog.read(std::time::Instant::now(),session.key().is_some(),||{
            GeminiCatalog::pages(||(self.paused)(e),|url|{
                let key=session.key().ok_or(Failure::Authorization)?;
                let key=std::str::from_utf8(&key.0).map_err(|_|Failure::Authorization)?;
                request_url_inner(self.curl,e,url,None,4*1024*1024,"25","application/json",Some(key)).map_err(classify)
            })
        })
    }
    fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,blackchpok_point_edit::native_discovery::Failure>{
        use blackchpok_point_edit::native_discovery::{self as d,Failure};
        if e.url()!=d::GEMINI_BASE{return request(self.curl,e,Some(body)).map_err(classify);}
        let session=self.gemini.as_ref().ok_or(Failure::Authorization)?;
        let key=session.key().ok_or(Failure::Authorization)?;
        let key=std::str::from_utf8(&key.0).map_err(|_|Failure::Authorization)?;
        let (model,payload)=d::gemini_payload(body)?;
        let url=format!("{}/models/{model}:generateContent",d::GEMINI_BASE);
        let raw=request_url_inner(self.curl,e,&url,Some(&payload),4*1024*1024,"75","application/json",Some(key)).map_err(classify)?;
        d::gemini_reply(&raw,&model)
    }
}

fn classify(error:String)->blackchpok_point_edit::native_discovery::Failure{
    use blackchpok_point_edit::native_discovery::Failure;
    if let Some(ms)=error.strip_prefix("HTTP status 429 retry-ms ").and_then(|s|s.parse::<u64>().ok()){
        return Failure::QuotaRetry(ms);
    }
    match error.as_str(){
        "HTTP status 429"=>Failure::Quota,
        "HTTP status 401"|"HTTP status 403"|"HTTP status 402"|"HTTP status 407"=>Failure::Authorization,
        e if e.starts_with("Free API policy: ")=>Failure::Authorization,
        "HTTPS request timeout"=>Failure::Timeout,
        "DNS resolution failed"|"No public IPv4 target"=>Failure::Dns,
        "Non-public target refused"=>Failure::UnsafeTarget,
        "TLS handshake failed"=>Failure::Tls,
        _=>match error.strip_prefix("HTTP status ").and_then(|v|v.parse::<u16>().ok()){
            Some(code @ (400|404|405|406|409|410|415|422|501))=>Failure::HttpRejected(code),
            Some(code @ (408|500..=599))=>Failure::HttpTemporary(code),
            _=>Failure::Unavailable,
        },
    }
}
impl blackchpok_point_edit::native_discovery::Transport for Curl<'_>{
    fn catalog(&self,e:&Endpoint)->Result<Vec<u8>,blackchpok_point_edit::native_discovery::Failure>{request(self.0,e,None).map_err(classify)}
    fn probe(&self,e:&Endpoint,body:&str)->Result<Vec<u8>,blackchpok_point_edit::native_discovery::Failure>{request(self.0,e,Some(body)).map_err(classify)}
}
fn free_routes(raw:&[u8])->Result<Vec<blackchpok_point_edit::native_discovery::Route>,String>{
    use blackchpok_point_edit::native_discovery::{parse_manifest,route_policy,free_access};
    let all=parse_manifest(raw).map_err(|e|format!("Invalid route manifest: {e:?}"))?;
    let mut allowed=Vec::new();
    for route in &all{
        if let Some(r)=route_policy(route){allowed.push(r);}
        else{println!("DISCOVERY_POLICY\t{}\t{}\tconfigured-rule={:?}",route.endpoint.url(),free_access(&route.endpoint).label(),route.rule);}
    }
    if allowed.is_empty(){return Err("No documented anonymous free route; local work independent".into());}
    Ok(allowed)
}
fn probe_pool(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_discovery::{self,Event};
    if args.len()!=3{return Err("Usage: --probe-pool <trusted absolute curl> <operator-approved routes.tsv>".into());}
    let curl=Path::new(&args[1]);
    if !curl.is_absolute()||!curl.is_file(){return Err("Explicit trusted absolute curl executable required".into());}
    let mut raw=Vec::new();
    std::fs::File::open(&args[2]).map_err(|_|"Cannot open approved route manifest")?
        .take(1024*1024+1).read_to_end(&mut raw).map_err(|_|"Cannot read route manifest")?;
    let routes=free_routes(&raw)?;
    let summaries=native_discovery::audit(&routes,&Curl(curl),|event|{
        match event{
            e @ (Event::CatalogModel{..}|Event::RequestStarted{..}|Event::RequestMeasured{..})=>cloud_ui_event(&e),
            Event::Catalog{endpoint,models}=>println!("CATALOG\t{endpoint}\t{models}"),
            Event::Started{endpoint,model}=>println!("PROBE\t{endpoint}\t{model}"),
            Event::Verified{endpoint,model,latency_ms}=>println!("VERIFIED_SYNTHETIC\t{endpoint}\t{model}\t{latency_ms}ms"),
            Event::KnowledgeScore{endpoint,model,passed,total,missed,latency_ms}=>println!("KNOWLEDGE_SCORE\t{endpoint}\t{model}\t{passed}/{total}\tmissed={missed}\t{latency_ms}ms"),
            Event::Failed{endpoint,model,reason}=>println!("FAILED\t{endpoint}\t{}\t{reason:?}",model.as_deref().unwrap_or("-")),
            Event::Held{endpoint,model}=>println!("HELD\t{endpoint}\t{model}"),
            e @ Event::PublicExhausted{..}=>cloud_ui_event(&e),
            e @ Event::ModelCooldown{..}=>cloud_ui_event(&e),
            Event::PublicSaved{endpoint,model}=>println!("PUBLIC_DRAFT\t{endpoint}\t{model}"),
            Event::PublicPointSaved{endpoint,model}=>println!("PUBLIC_POINT\t{endpoint}\t{model}"),
            Event::PublicCalibrated{endpoint,model,score}=>println!("PUBLIC_CALIBRATION\t{endpoint}\t{model}\t{score:?}"),
            Event::PublicFailed{endpoint,model,reason}=>println!("PUBLIC_FAILED\t{endpoint}\t{model}\t{reason:?}"),
            Event::Finished(s)=>println!("ENDPOINT\t{}\teligible={}\tattempted={}\tverified={}\tavailable={}\trejected={}\theld={}\tfence={:?}",
                s.endpoint,s.eligible,s.attempted,s.verified,s.available,s.rejected,s.held,s.fenced),
        }
    }).map_err(|e|format!("Probe audit incomplete: {e:?}"))?;
    let available=summaries.iter().map(|s|s.available).sum::<usize>();
    println!("Audit only: {} endpoints; {} exact synthetic replies; {} currently unfenced models; no translation or source-sharing authorization",
        summaries.len(),summaries.iter().map(|s|s.verified).sum::<usize>(),available);
    if available==0{return Err("No unfenced model verified in this audit".into());}
    Ok(())
}

// Stable, metadata-only UI projection of existing discovery events.
fn cloud_ui_history(h:&blackchpok_point_edit::native_discovery_state::History){
    use blackchpok_point_edit::native_discovery_state::Hold;
    let hold=if h.in_flight{Some(Hold::Interrupted)}else{h.hold};
    println!("UI_CLOUD_SCHEDULE\t{}\t{}\t{}",h.endpoint,h.next_due_ms,hold.map_or("-",Hold::text));
}
fn cloud_ui_event(event:&blackchpok_point_edit::native_discovery::Event){
    use blackchpok_point_edit::native_discovery::Event;
    let row=match event{
        Event::CatalogModel{endpoint,model}=>Some((endpoint,model,"catalog",String::new())),
        Event::RequestStarted{endpoint,model}=>Some((endpoint,model,"probe",String::new())),
        Event::Started{endpoint,model}=>Some((endpoint,model,"queued",String::new())),
        Event::Verified{endpoint,model,latency_ms}=>Some((endpoint,model,"verified",latency_ms.to_string())),
        Event::Failed{endpoint,model:Some(model),reason}=>Some((endpoint,model,"failed",format!("{reason:?}"))),
        Event::Held{endpoint,model}=>Some((endpoint,model,"held",String::new())),
        Event::PublicExhausted{endpoint,model}=>Some((endpoint,model,"held","no_eligible_work".into())),
        Event::ModelCooldown{endpoint,model,retry_ms,streak}=>Some((endpoint,model,"cooldown",format!("{retry_ms} {streak}"))),
        Event::PublicSaved{endpoint,model}=>Some((endpoint,model,"draft",String::new())),
        Event::PublicPointSaved{endpoint,model}=>Some((endpoint,model,"point",String::new())),
        Event::PublicCalibrated{endpoint,model,..}=>Some((endpoint,model,"calibrated",String::new())),
        Event::PublicFailed{endpoint,model,reason}=>Some((endpoint,model,"failed",format!("{reason:?}"))),
        _=>None,
    };
    if let Some((endpoint,model,status,detail))=row{
        if !endpoint.chars().any(char::is_control)&&!model.chars().any(char::is_control){
            println!("UI_CLOUD_MODEL\t{endpoint}\t{model}\t{status}\t{detail}");
        }
    }
    if let Event::RequestMeasured{endpoint,model,latency_ms,usage}=event{
        if !endpoint.chars().any(char::is_control)&&!model.chars().any(char::is_control){
            let (input,output)=usage.map(|(p,o)|(p.to_string(),o.to_string())).unwrap_or(("-".into(),"-".into()));
            println!("UI_CLOUD_REQUEST\t{endpoint}\t{model}\t{latency_ms}\t{input}\t{output}");
        }
    }
    if let Event::Finished(s)=event{
        if !s.endpoint.chars().any(char::is_control){
            use blackchpok_point_edit::native_discovery::Failure;
            let tag=match s.fenced{
                Some(Failure::Dns)=>"dns",
                Some(Failure::Tls)=>"tls",
                Some(Failure::UnsafeTarget)=>"target",
                Some(Failure::Rejected) if s.attempted==0=>"catalog",
                Some(Failure::QuotaRetry(_))=>"quota",
                Some(Failure::HttpTemporary(_)|Failure::Timeout)=>"temporary",
                _=>"-",
            };
            println!("UI_CLOUD_CYCLE\t{}\t{}\t{tag}",s.endpoint,s.fenced.is_some());
        }
    }
}

fn watch_pool(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_discovery,native_discovery_state::{self,WatchEvent}};
    let knowledge=args[0]=="--knowledge-once";
    let once=args[0]=="--watch-once"||knowledge;
    if args.len()!=5{return Err("Usage: --watch-pool|--watch-once|--knowledge-once <trusted absolute curl> <approved routes.tsv> <existing private profile> <refresh seconds>".into());}
    let curl=Path::new(&args[1]);
    if !curl.is_absolute()||!curl.is_file(){return Err("Explicit trusted absolute curl executable required".into());}
    let mut raw=Vec::new();
    std::fs::File::open(&args[2]).map_err(|_|"Cannot open approved route manifest")?
        .take(1024*1024+1).read_to_end(&mut raw).map_err(|_|"Cannot read route manifest")?;
    let routes=free_routes(&raw)?;
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    let refresh=args[4].to_str().and_then(|s|s.parse::<u64>().ok()).and_then(|n|n.checked_mul(1000))
        .filter(|&n|n>0).ok_or("Positive provider-authorized refresh interval required")?;
    let stop_path=profile.join("STOP-DISCOVERY");
    let stop=||match std::fs::symlink_metadata(&stop_path){Err(e) if e.kind()==std::io::ErrorKind::NotFound=>false,_=>true};
    let kind=if knowledge{native_discovery::ProbeKind::Knowledge}else{native_discovery::ProbeKind::Health};
    if knowledge{println!("KNOWLEDGE_VERSION\t{}",blackchpok_point_edit::blackchpok_agent_knowledge::QUALITY_VERSION);}
    let histories=native_discovery_state::watch_kind(&profile,&routes,refresh,once,&Curl(curl),|e|{
        match e{
            WatchEvent::Probe(event)=>{
                cloud_ui_event(&event);
                if knowledge{
                    if let native_discovery::Event::KnowledgeScore{endpoint,model,passed,total,missed,..}=&event{
                        use blackchpok_point_edit::blackchpok_agent_knowledge::{KnowledgeIdentity,KnowledgeScore,blackchpok_save_score as save_score};
                        let score=KnowledgeScore{passed:*passed,total:*total,missed:*missed};
                        match save_score(&profile,&KnowledgeIdentity::cloud(endpoint,model),score){
                            Ok(())=>println!("KNOWLEDGE_PROFILE_SAVED\t{endpoint}\t{model}\tweak={:?}",score.weak_topics()),
                            Err(e)=>eprintln!("KNOWLEDGE_PROFILE_HELD\t{endpoint}\t{model}\t{e}"),
                        }
                    }
                }
                println!("{}\t{event:?}",if knowledge{"KNOWLEDGE"}else{"DISCOVERY"});
            },
            WatchEvent::History(h)=>{cloud_ui_history(&h);println!("HISTORY\t{h:?}");},
            WatchEvent::ReviewRequired{endpoint,hold}=>println!("REVIEW_REQUIRED\t{endpoint}\t{hold:?}"),
            WatchEvent::StorageFault{endpoint}=>eprintln!("STORAGE_FAULT\t{endpoint}"),
            WatchEvent::ActivityFault{endpoint}=>eprintln!("ACTIVITY_HISTORY_UNAVAILABLE\t{endpoint}"),
        }
    },stop,kind).map_err(|e|format!("Discovery watch incomplete: {e}"))?;
    println!("Discovery ended: {} historical endpoint records; no source-sharing permission",histories.len());
    Ok(())
}
fn history_command(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_discovery_state::{inspect,acknowledge};
    if args.len()!=3{return Err("Usage: --discovery-history|--acknowledge-discovery <private profile> <HTTPS API base>".into());}
    let endpoint=Endpoint::parse(args[2].to_str().ok_or("Invalid endpoint")?).map_err(|_|"Invalid endpoint")?;
    let path=Path::new(&args[1]);
    let history=if args[0]=="--discovery-history"{inspect(path,&endpoint)}else{acknowledge(path,&endpoint)}
        .map_err(|e|format!("History unavailable: {e}"))?;
    println!("{history:?}");Ok(())
}

// Explicit local file-to-inert-draft command. Source and output are chosen
// by the trusted operator, never by model output. No execution or overwrite.
fn local_draft(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_local_model::Client;
    use std::{sync::atomic::AtomicBool,time::Duration,fs::{File,OpenOptions}};
    if args.len()!=6{return Err("Usage: --local-draft <loopback port> <exact model id> <source.py> <new draft.rs.txt> <max output tokens>".into());}
    let port=args[1].to_str().and_then(|s|s.parse::<u16>().ok()).ok_or("Invalid port")?;
    let model=args[2].to_str().ok_or("Invalid model id")?.to_owned();
    let source=Path::new(&args[3]);let output=Path::new(&args[4]);
    if source.extension().and_then(|s|s.to_str())!=Some("py")||
        !output.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.ends_with(".rs.txt")){
        return Err("Expected Python source and new inert .rs.txt draft".into());
    }
    if std::fs::symlink_metadata(output).is_ok(){return Err("Draft already exists".into());}
    let tokens=args[5].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output token budget")?;
    let mut bytes=Vec::new();File::open(source).map_err(|_|"Source unavailable")?
        .take(1024*1024+1).read_to_end(&mut bytes).map_err(|_|"Source read failed")?;
    if bytes.len()>1024*1024{return Err("Source exceeds bound".into());}
    let code=String::from_utf8(bytes).map_err(|_|"Source must be UTF-8")?;
    let key=env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default();
    let stop=AtomicBool::new(false);
    let client=Client::connect(port,key,model,Duration::from_secs(900),&stop).map_err(|e|format!("Local model not ready: {e:?}"))?;
    let result=client.translate(&code,tokens,&stop).map_err(|e|format!("Local generation failed: {e:?}"))?;
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut file=opts.open(output).map_err(|_|"Draft creation refused")?;
    file.write_all(result.text.as_bytes()).and_then(|_|file.sync_all()).map_err(|_|"Draft write failed; review incomplete output")?;
    println!("LOCAL_DRAFT prompt_tokens={} generated_tokens={} output_budget={}; uncompiled, not accepted",
        result.prompt_tokens,result.generated_tokens,result.output_budget);
    Ok(())
}

fn git_bytes(root:&Path,args:&[&str],limit:usize)->Result<Vec<u8>,String>{
    // No checkout, shell, hooks, textconv or replacement objects.
    let mut child=Command::new("git").arg("--no-pager").arg("--no-replace-objects").arg("-C").arg(root)
        .args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|"Git unavailable")?;
    let mut raw=Vec::new();
    let result=child.stdout.take().ok_or("Git output unavailable")?.take(limit as u64+1).read_to_end(&mut raw);
    if result.is_err()||raw.len()>limit{let _=child.kill();let _=child.wait();return Err("Git object exceeds bound or read failed".into());}
    if !child.wait().map_err(|_|"Git failed")?.success(){return Err("Git object unavailable".into());}
    Ok(raw)
}
fn local_pass(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_local_model::{Client,Error},native_migration_drafts::{Store,Status}};
    use std::{sync::atomic::AtomicBool,time::Duration};
    if args.len()!=7{return Err("Usage: --local-pass <trusted repository> <full commit SHA> <existing private profile> <loopback port> <exact model id> <max output tokens>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate directories".into());}
    let port=args[4].to_str().and_then(|s|s.parse::<u16>().ok()).ok_or("Invalid port")?;
    let model=args[5].to_str().ok_or("Invalid model id")?.to_owned();
    let tokens=args[6].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output budget")?;
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?)
        .map_err(|_|"Invalid commit identity")?.trim()!=revision{return Err("Not an exact commit identity".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?)
        .map_err(|_|"Invalid pinned inventory")?;
    let store=Store::open(&profile,revision,&sources).map_err(|e|format!("Draft store refused: {e}"))?;
    let stop_path=profile.join("STOP-MIGRATION");
    let stopping=||match std::fs::symlink_metadata(&stop_path){Err(e) if e.kind()==std::io::ErrorKind::NotFound=>false,_=>true};
    if stopping(){return Err("STOP-MIGRATION is present".into());}
    let stop=AtomicBool::new(false);
    let key=env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default();
    let client=Client::connect(port,key,model,Duration::from_secs(900),&stop).map_err(|e|format!("Local model unavailable: {e:?}"))?.with_knowledge_profile(&profile);
    let (mut retained,mut created,mut review,mut failed)=(0usize,0usize,0usize,0usize);
    for (i,s) in sources.iter().enumerate(){
        if stopping(){break;}
        match store.status(i).map_err(|e|format!("Draft evidence unavailable: {e}"))?{
            Status::VerifiedDraft=>{retained+=1;continue;},
            Status::ReviewRequired=>{review+=1;println!("REVIEW_REQUIRED\t{}\t{}",i+1,s.path);continue;},
            Status::Pending=>(),
        }
        let bytes=match git_bytes(&root,&["cat-file","blob",&s.blob],1024*1024){
            Ok(b)=>b,Err(_)=>{failed+=1;println!("SOURCE_UNAVAILABLE\t{}\t{}",i+1,s.path);continue;},
        };
        let code=match String::from_utf8(bytes){Ok(c)=>c,Err(_)=>{failed+=1;println!("SOURCE_ENCODING\t{}\t{}",i+1,s.path);continue;}};
        if code.trim().is_empty()||code.contains('\0'){failed+=1;println!("SOURCE_EMPTY_OR_BINARY\t{}\t{}",i+1,s.path);continue;}
        if stopping(){break;}
        store.begin(i).map_err(|e|format!("Cannot persist draft intent: {e}"))?;
        println!("LOCAL_GENERATING\t{}/{}\t{}",i+1,sources.len(),s.path);
        match client.translate(&code,tokens,&stop){
            Ok(result)=>{
                store.finish(i,&result).map_err(|e|format!("Draft publication failed: {e}"))?;
                created+=1;println!("LOCAL_DRAFT\t{}\t{}\t{}\t{}",i+1,s.path,result.prompt_tokens,result.generated_tokens);
            },
            Err(e)=>{
                failed+=1;println!("LOCAL_FAILED\t{}\t{}\t{e:?}",i+1,s.path);
                // Do not mark interrupted/invalid candidates as completed.
                // A dead or changed model stops the pass instead of hammering it.
                if matches!(e,Error::Unavailable|Error::WrongModel|Error::Cancelled){break;}
            },
        }
    }
    println!("PASS\tinventory={}\tretained={retained}\tnew={created}\treview={review}\tfailed={failed}\taccepted=0",sources.len());
    println!("Inert drafts: {}; no compilation or integration",store.root().display());
    if failed!=0||review!=0||stopping(){return Err("Pass incomplete; inspect retained evidence".into());}
    Ok(())
}

fn compile_pass(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{blackchpok_verification_compiler::{Compiler,State,Error},native_migration_drafts::{Store,Status}};
    if args.len()!=4{return Err("Usage: --compile-pass <trusted repository> <full commit SHA> <existing private profile>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let store=Store::open(&profile,revision,&sources).map_err(|e|format!("Draft store refused: {e}"))?;
    let mut compiler=Compiler::from_env(&profile).map_err(|e|format!("Guardian compiler unavailable: {e:?}"))?;
    let stop_path=profile.join("STOP-MIGRATION");
    let stop=||!matches!(std::fs::symlink_metadata(&stop_path),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
    let (mut compiled,mut failed,mut held)=(0,0,0);
    for (i,s) in sources.iter().enumerate(){
        if stop(){break;}
        if store.status(i).map_err(|e|e.to_string())?!=Status::VerifiedDraft{held+=1;continue;}
        let receipt=match store.compile_receipt(i,compiler.image()).map_err(|e|e.to_string())?{
            Some(r)=>r,
            None=>{
                let code=store.verified_draft(i).map_err(|e|e.to_string())?;
                println!("COMPILING\t{}/{}\t{}",i+1,sources.len(),s.path);
                match compiler.check(&code,&stop){
                    Ok(r) if r.state!=State::Blocked=>{store.save_compile_receipt(i,&r).map_err(|e|e.to_string())?;r},
                    Ok(_)|Err(Error::Policy|Error::CandidateIncomplete)=>{held+=1;println!("COMPILER_BLOCKED\t{}",s.path);continue;},
                    Err(e)=>return Err(format!("Compiler stopped: {e:?}; no host fallback")),
                }
            }
        };
        match receipt.state{
            State::Compiled=>compiled+=1,State::Failed=>failed+=1,State::Blocked=>held+=1,
        }
        println!("METADATA\t{}\t{:?}\t{}",s.path,receipt.state,receipt.codes.join(","));
    }
    println!("COMPILE_PASS compiled={compiled} failed={failed} held={held} accepted=0; metadata only, no execution");
    if failed!=0||held!=0||stop(){return Err("Metadata pass incomplete; retain drafts and diagnostics".into());}
    Ok(())
}

fn repair_pass(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{blackchpok_verification_compiler::{Compiler,State,Error},native_migration_drafts::{Store,Status},native_local_model::Client};
    use std::{sync::atomic::AtomicBool,time::Duration};
    if args.len()!=8{return Err("Usage: --repair-pass <trusted repository> <full commit SHA> <private profile> <loopback port> <exact model id> <output tokens> <attempt number>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let port=args[4].to_str().and_then(|s|s.parse::<u16>().ok()).ok_or("Invalid port")?;
    let model=args[5].to_str().ok_or("Invalid model")?.to_owned();
    let tokens=args[6].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output tokens")?;
    let attempt=args[7].to_str().and_then(|s|s.parse::<u64>().ok()).filter(|n|*n>0).ok_or("Invalid attempt")?;
    let store=Store::open(&profile,revision,&sources).map_err(|e|e.to_string())?;
    let mut compiler=Compiler::from_env(&profile).map_err(|e|format!("Guardian unavailable: {e:?}"))?;
    let image=compiler.image().to_owned();
    let stop_path=profile.join("STOP-MIGRATION");
    let stop=||!matches!(std::fs::symlink_metadata(&stop_path),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
    if stop(){return Err("STOP-MIGRATION present".into());}
    let cancel=AtomicBool::new(false);
    let client=Client::connect(port,env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),model,Duration::from_secs(900),&cancel)
        .map_err(|e|format!("Local model unavailable: {e:?}"))?.with_knowledge_profile(&profile);
    let (mut checked,mut compiled,mut held)=(0,0,0);
    for (i,s) in sources.iter().enumerate(){
        if stop(){break;}
        if store.status(i).map_err(|e|e.to_string())?!=Status::VerifiedDraft{continue;}
        let Some(receipt)=store.compile_receipt(i,&image).map_err(|e|e.to_string())? else{continue;};
        if receipt.state!=State::Failed{continue;}
        match store.repair_status(i,&image,attempt).map_err(|e|e.to_string())?{
            Status::VerifiedDraft=>{
                let r=store.repair_receipt(i,&image,attempt).map_err(|e|e.to_string())?;
                checked+=1;if r.state==State::Compiled{compiled+=1;}
                println!("REPAIR_RETAINED\t{}\t{:?}",s.path,r.state);continue;
            },
            Status::ReviewRequired=>{held+=1;continue;},
            Status::Pending=>(),
        }
        let original=String::from_utf8(git_bytes(&root,&["cat-file","blob",&s.blob],1024*1024)?).map_err(|_|"Source encoding")?;
        let draft=store.verified_draft(i).map_err(|e|e.to_string())?;
        store.begin_repair(i,&image,attempt).map_err(|e|e.to_string())?;
        println!("REPAIR_GENERATING\t{}\t{}",s.path,receipt.codes.join(","));
        let result=match client.repair(&original,&draft,&receipt,tokens,&cancel){
            Ok(r)=>r,Err(e)=>{held+=1;println!("REPAIR_FAILED\t{}\t{e:?}",s.path);
                if matches!(e,blackchpok_point_edit::native_local_model::Error::Unavailable|blackchpok_point_edit::native_local_model::Error::WrongModel){break;}
                continue;}
        };
        store.save_repair_draft(i,&image,attempt,&result).map_err(|e|e.to_string())?;
        match compiler.check(&result.text,&stop){
            Ok(r) if r.state!=State::Blocked=>{
                store.finish_repair(i,&image,attempt,&r).map_err(|e|e.to_string())?;
                checked+=1;if r.state==State::Compiled{compiled+=1;}
                println!("REPAIR_METADATA\t{}\t{:?}\t{}",s.path,r.state,r.codes.join(","));
            },
            Ok(_)|Err(Error::Policy|Error::CandidateIncomplete)=>{held+=1;println!("REPAIR_BLOCKED\t{}",s.path);},
            Err(e)=>return Err(format!("Repair compiler stopped: {e:?}")),
        }
    }
    println!("REPAIR_PASS checked={checked} metadata_compiled={compiled} held={held} accepted=0; original drafts unchanged");
    if checked!=compiled||held!=0||stop(){return Err("Repair pass incomplete".into());}
    Ok(())
}

fn export_migration(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_migration_drafts::Store;
    if args.len()!=6{return Err("Usage: --migration-export <trusted repository> <full commit SHA> <private profile> <compiler image sha256:...> <new export name>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    if !profile.join(format!("native-drafts-{revision}")).is_dir(){return Err("Existing native migration run required".into());}
    let store=Store::open(&profile,revision,&sources).map_err(|e|e.to_string())?;
    let (path,n,invalid)=store.export_compiled(args[4].to_str().ok_or("Invalid compiler image")?,args[5].to_str().ok_or("Invalid export name")?).map_err(|e|e.to_string())?;
    println!("MIGRATION_HANDOFF_HELD\tinvalid_evidence={invalid}");
    println!("MIGRATION_HANDOFF\tmetadata_compiled={n}\taccepted=0\t{}",path.display());
    Ok(())
}
// Separate review from acceptance export. The active writer remains running.
fn blackchpok_export_review(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_migration_drafts::BlackchpokReviewReader;
    if args.len()!=6{return Err("Usage: --migration-review-export <trusted repository> <full commit SHA> <private profile> <compiler image sha256:...> <new export name>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let reader=BlackchpokReviewReader::blackchpok_open(&profile,revision,&sources).map_err(|e|e.to_string())?;
    let (path,count,held)=reader.blackchpok_export(args[4].to_str().ok_or("Invalid compiler image")?,args[5].to_str().ok_or("Invalid export name")?).map_err(|e|e.to_string())?;
    println!("MIGRATION_REVIEW_EXPORT\toriginal_candidates={count}\theld={held}\taccepted=0\t{}",path.display());
    Ok(())
}
fn blackchpok_audit_review(args:&[std::ffi::OsString])->Result<(),String>{
    if args.len()!=5{return Err("Usage: --migration-review-audit <trusted repository> <full commit SHA> <private review snapshot directory> <expected compiler image sha256:...>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let report=blackchpok_point_edit::blackchpok_migration_drafts::blackchpok_audit_review(
        Path::new(&args[3]),revision,&sources,args[4].to_str().ok_or("Invalid compiler image")?,|source|{
            let bytes=git_bytes(&root,&["cat-file","blob",&source.blob],1024*1024).map_err(std::io::Error::other)?;
            String::from_utf8(bytes).map_err(std::io::Error::other)
        }).map_err(|e|format!("Review audit refused: {e}"))?;
    println!("MIGRATION_REVIEW_AUDIT\tinventory={}\toriginals={}\trepairs={}\tcompiled={}\tfailed={}\tunchecked={}\theld={}\tstub_hints={}\tmissing_hints={}\taccepted=0",
        sources.len(),report.originals,report.repairs,report.compiled,report.failed,report.unchecked,report.held,report.stub_candidates,report.missing_candidates);
    for (code,count) in report.diagnostics{println!("MIGRATION_REVIEW_DIAGNOSTIC\tcode={code}\tcandidates={count}");}
    for (kind,counts) in report.findings{
        println!("MIGRATION_REVIEW_FINDING\tkind={kind}\tcompiled={}\tfailed={}\tunchecked={}\taccepted=0",
            counts.compiled,counts.failed,counts.unchecked);
    }
    Ok(())
}
fn verify_migration_handoff(args:&[std::ffi::OsString])->Result<(),String>{
    if args.len()!=5{return Err("Usage: --migration-verify-handoff <trusted repository> <full commit SHA> <handoff directory> <expected compiler image sha256:...>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let count=blackchpok_point_edit::blackchpok_migration_drafts::blackchpok_verify_handoff(Path::new(&args[3]),revision,&sources,args[4].to_str().ok_or("Invalid image")?)
        .map_err(|e|format!("Handoff verification refused: {e}"))?;
    println!("MIGRATION_HANDOFF_VERIFIED\tmetadata_compiled={count}\taccepted=0; integrity only, independent compiler and parity acceptance required");
    Ok(())
}
// Retrying local read-only inference is safe; never retry uncertain
// compiler effects. Explicit continuous mode only, stop remains responsive.
fn retry_local<T>(repeated:bool,stop:&std::sync::atomic::AtomicBool,
    mut operation:impl FnMut()->Result<T,blackchpok_point_edit::native_local_model::Error>)
    ->Result<T,blackchpok_point_edit::native_local_model::Error>{
    use blackchpok_point_edit::native_local_model::Error;
    use std::{sync::atomic::Ordering,time::{Duration,Instant}};
    let mut delay=1u64;
    loop{
        if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
        match operation(){
            Err(Error::Unavailable) if repeated=>{
                println!("LOCAL_RECONNECT\tbackoff_seconds={delay}");
                let start=Instant::now();
                while start.elapsed()<Duration::from_secs(delay){
                    if stop.load(Ordering::Acquire){return Err(Error::Cancelled);}
                    std::thread::sleep(Duration::from_millis(100));
                }
                delay=(delay*2).min(30);
            }
            result=>return result,
        }
    }
}
#[cfg(windows)]
struct Awake(bool);
#[cfg(windows)]
impl Awake{
    fn start()->Self{
        #[link(name="kernel32")] extern "system"{fn SetThreadExecutionState(flags:u32)->u32;}
        // SAFETY: documented scalar Windows thread execution state API.
        let ok=unsafe{SetThreadExecutionState(0x80000001)}!=0;
        println!("MIGRATION_POWER\tidle_sleep_inhibited={ok}");
        Self(ok)
    }
}
#[cfg(windows)]
impl Drop for Awake{
    fn drop(&mut self){
        #[link(name="kernel32")] extern "system"{fn SetThreadExecutionState(flags:u32)->u32;}
        // SAFETY: clears this same thread's temporary requirement only.
        if self.0{let _=unsafe{SetThreadExecutionState(0x80000000)};}
    }
}
// Staging-volume admission only: Docker's separate VM storage and
// physical I/O failures retain their own fences. Never delete evidence.
fn migration_storage_ready(profile:&Path,reserve:u64,cancel:&std::sync::atomic::AtomicBool)->bool{
    use blackchpok_point_edit::native_resources::{profile_storage,storage_below_reserve};
    use std::{sync::atomic::Ordering,time::{Duration,Instant}};
    let mut waiting=false;
    loop{
        if cancel.load(Ordering::Acquire){return false;}
        let space=profile_storage(profile);
        if storage_below_reserve(space,reserve)!=Some(true){
            if waiting{println!("MIGRATION_STORAGE_RESUMED\tknown={}",space.is_some());}
            return true;
        }
        println!("MIGRATION_STORAGE_WAIT\tavailable_bytes={}\treserve_bytes={reserve}",space.unwrap().available_to_caller);
        waiting=true;
        let until=Instant::now()+Duration::from_secs(30);
        while Instant::now()<until{
            if cancel.load(Ordering::Acquire){return false;}
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
// Shared sampled governor, not an OS scheduler or GPU power controller.
// Fixed installed system locations, no PATH/workspace/model commands.
fn nvidia_tool()->Option<std::path::PathBuf>{
    let mut candidates=Vec::new();
    #[cfg(windows)]{
        if let Some(root)=env::var_os("SystemRoot"){candidates.push(std::path::PathBuf::from(root).join("System32/nvidia-smi.exe"));}
        if let Some(root)=env::var_os("ProgramFiles"){candidates.push(std::path::PathBuf::from(root).join("NVIDIA Corporation/NVSMI/nvidia-smi.exe"));}
    }
    #[cfg(target_os="linux")]{candidates.push(std::path::PathBuf::from("/usr/bin/nvidia-smi"));}
    #[cfg(not(any(windows,target_os="linux")))]{candidates.push(std::path::PathBuf::new());}
    candidates.into_iter().find(|p|p.is_absolute()&&p.is_file())
}
fn nvidia_sample(tool:&Path,done:&std::sync::atomic::AtomicBool)->Option<blackchpok_point_edit::native_resources::NvidiaSample>{
    use std::{sync::atomic::Ordering,time::{Duration,Instant}};
    let mut cmd=Command::new(tool);
    cmd.env_clear().args(["--query-gpu=temperature.gpu,memory.free,utilization.gpu","--format=csv,noheader,nounits"])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Windows NVML initialization requires ProgramFiles even for System32/nvidia-smi.
    #[cfg(windows)]
    if let Some(dir)=env::var_os("ProgramFiles"){cmd.env("ProgramFiles",dir);}
    for k in ["SystemRoot","WINDIR","TEMP","TMP"]{if let Some(v)=env::var_os(k){cmd.env(k,v);}}
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let mut child=cmd.spawn().ok()?;
    let until=Instant::now()+Duration::from_secs(3);
    loop{
        match child.try_wait(){
            Ok(Some(status))=>{
                if !status.success(){return None;}
                let mut raw=Vec::new();
                child.stdout.take()?.take(4097).read_to_end(&mut raw).ok()?;
                return blackchpok_point_edit::blackchpok_resources::blackchpok_parse_nvidia_sample(&raw);
            },
            Ok(None) if Instant::now()<until&&!done.load(Ordering::Acquire)=>std::thread::sleep(Duration::from_millis(50)),
            _=>{let _=child.kill();let _=child.wait();return None;},
        }
    }
}
struct MigrationLoad{
    pressure:std::sync::Mutex<blackchpok_point_edit::native_resources::MemoryPressure>,
    changed:std::sync::Condvar,
    cpu_paced:std::sync::atomic::AtomicBool,
    gpu_hot:std::sync::atomic::AtomicBool,
}
impl MigrationLoad{
    fn new()->Self{Self{pressure:std::sync::Mutex::new(Default::default()),changed:std::sync::Condvar::new(),
        cpu_paced:std::sync::atomic::AtomicBool::new(false),gpu_hot:std::sync::atomic::AtomicBool::new(false)}}
    fn update_gpu(&self,sample:Option<blackchpok_point_edit::native_resources::NvidiaSample>,held:bool){
        self.gpu_hot.store(held,std::sync::atomic::Ordering::Release);
        println!("MIGRATION_GPU_SAMPLE\theld={held}\ttemperature_c={:?}\tfree_mib={:?}\tbusy_percent={:?}",
            sample.map(|s|s.hottest_c),sample.and_then(|s|s.min_free_mib),sample.and_then(|s|s.max_busy_percent));
    }
    fn inference_turn(&self,cancel:&std::sync::atomic::AtomicBool)->bool{
        use std::{sync::atomic::Ordering,time::Duration};
        loop{
            if !self.ready(cancel){return false;}
            if !self.gpu_hot.load(Ordering::Acquire){return true;}
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    fn update_cpu(&self,busy:Option<u8>,paced:bool){
        use std::sync::atomic::Ordering;
        if self.cpu_paced.swap(paced,Ordering::AcqRel)!=paced{
            println!("MIGRATION_CPU_PACING\tactive={paced}\tbusy_percent={busy:?}");
        }
    }
    /// Yield CPU to the local model/desktop under sustained measured load.
    /// Never wait for idle CPU forever; keep compiling and preserve the
    /// original Guardian CPU, memory, sandbox and timeout bounds.
    fn compiler_turn(&self,cancel:&std::sync::atomic::AtomicBool)->bool{
        use std::{sync::atomic::Ordering,time::Duration};
        if self.cpu_paced.load(Ordering::Acquire){
            for _ in 0..10{
                if cancel.load(Ordering::Acquire){return false;}
                if !self.cpu_paced.load(Ordering::Acquire){break;}
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        self.ready(cancel)
    }
    fn update(&self,p:blackchpok_point_edit::native_resources::MemoryPressure){
        let mut current=self.pressure.lock().unwrap_or_else(|e|e.into_inner());
        if *current!=p{
            *current=p;
            println!("MIGRATION_MEMORY_PRESSURE\t{p:?}");
            self.changed.notify_all();
        }
    }
    fn ready(&self,cancel:&std::sync::atomic::AtomicBool)->bool{
        use blackchpok_point_edit::native_resources::MemoryPressure;
        use std::{sync::atomic::Ordering,time::Duration};
        let mut state=self.pressure.lock().unwrap_or_else(|e|e.into_inner());
        while *state==MemoryPressure::Hold&&!cancel.load(Ordering::Acquire){
            let (next,_)=self.changed.wait_timeout(state,Duration::from_millis(200)).unwrap_or_else(|e|e.into_inner());
            state=next;
        }
        !cancel.load(Ordering::Acquire)
    }
}
/// Export inert candidate evidence with the existing store and manifest
/// verifier. A concurrent unfinished receipt is never counted as compiled.
fn migration_snapshot(store:&blackchpok_point_edit::native_migration_drafts::Store,image:&str,kind:&str)->bool{
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d|d.as_nanos()).unwrap_or(0);
    let name=format!("{kind}-{}-{stamp}",std::process::id());
    match store.export_compiled(image,&name){
        Ok((path,n,invalid))=>{
            println!("MIGRATION_HANDOFF_HELD\tinvalid_evidence={invalid}");
            println!("MIGRATION_HANDOFF\tmetadata_compiled={n}\taccepted=0\t{}",path.display());
            if let Ok(manifest)=std::fs::read_to_string(path.join("handoff.tsv")){
                for row in manifest.lines().skip(2){
                    let parts:Vec<_>=row.split('\t').collect();
                    if let [_,blob,source,digest,_,name,_]=parts.as_slice(){
                        println!("UI_FILE_EXPORT\t{source}\t{blob}\t{digest}\t{}",path.join(name).display());
                    }
                }
            }
            true
        },
        Err(e)=>{eprintln!("Local handoff incomplete: {e}");false}
    }
}
// The aggregate is a projection of distinct slots, not a sum of turns.
fn blackchpok_contract_totals(by_slot:&std::collections::BTreeMap<usize,[usize;4]>)->[usize;4]{
    let mut counts=[0usize;4];
    for value in by_slot.values(){for (i,n) in value.iter().enumerate(){counts[i]+=n;}}
    counts
}
fn blackchpok_restored_contract_slot(supported:bool,screen:Option<blackchpok_point_edit::native_migration_drafts::Screen>)->Option<[usize;4]>{
    use blackchpok_point_edit::native_migration_drafts::Screen;
    if !supported{return None;}
    let mut count=[0;4];
    count[match screen?{Screen::Passed=>0,Screen::Failed=>1,Screen::Pending=>2,Screen::Unsupported=>3}]=1;
    Some(count)
}
fn screen_local_candidates(store:&blackchpok_point_edit::native_migration_drafts::Store,
    compiler:&mut impl blackchpok_point_edit::blackchpok_migration_pipeline::Compiler,stop:&impl Fn()->bool,
    repair:Option<(&dyn blackchpok_point_edit::blackchpok_migration_pipeline::Model,u64)>,
    read:&impl Fn(&blackchpok_point_edit::native_migration::Source)->Result<String,std::io::Error>,focus:Option<usize>)->Result<[usize;4],String>{
    use blackchpok_point_edit::native_migration_drafts::Screen;
    use blackchpok_point_edit::native_migration_contract as contract;
    let mut counts=[0usize;4];
    for (i,s) in store.sources().iter().enumerate(){
        if stop(){break;}
        if focus.is_some_and(|slot|slot!=i){continue;}
        if let Some((model,_))=repair{
            match store.review_static(i,compiler,model,stop,||read(s)){
                Ok(())=>(),
                Err(e) if e.kind()==std::io::ErrorKind::InvalidData=>eprintln!("Static review evidence held: {}",s.path),
                Err(e)=>return Err(e.to_string()),
            }
        }
        // Only the existing exact reviewed contract is executable as a
        // compile-time screen. Do not claim parity on all other files.
        let Some(cases)=contract::cases(&s.path,&s.blob)else{continue;};
        let result=if let Some((model,round))=repair{
            read(s).and_then(|source|store.repair_screened(i,&source,compiler,model,round,stop))
        }else{store.screen_compiled(i,compiler)};
        match result{
            Ok(Some(status))=>{
                let slot=match status{Screen::Passed=>0,Screen::Failed=>1,Screen::Pending=>2,Screen::Unsupported=>3};
                counts[slot]+=1;
                println!("MIGRATION_CONTRACT\t{}\t{status:?}\tcases={}\taccepted=0",s.path,cases);
            },
            Ok(None)=>(),
            Err(e) if e.kind()==std::io::ErrorKind::InvalidData=>{counts[3]+=1;eprintln!("Contract evidence held: {}",s.path);},
            Err(e)=>return Err(e.to_string()),
        }
    }
    if focus.is_none(){println!("MIGRATION_CONTRACT_SUMMARY\tpassed={}\tfailed={}\tpending={}\theld={}\taccepted=0",counts[0],counts[1],counts[2],counts[3]);}
    Ok(counts)
}
// SM-18: bounded diagnostic uses the existing native pipeline and exact
// reference files, not a second model runtime. A fresh draft namespace
// protects production evidence; Guardian retains the parent profile fence.
fn native_trial_sources(mut sources:Vec<blackchpok_point_edit::native_migration::Source>)->Result<Vec<blackchpok_point_edit::native_migration::Source>,String>{
    sources.retain(|s|TRIAL_FILES.contains(&s.path.as_str()));
    if sources.len()!=TRIAL_FILES.len()||TRIAL_FILES.iter().any(|p|sources.iter().filter(|s|s.path.as_str()==*p).count()!=1){
        return Err("Required real Python diagnostic files missing or ambiguous".into());
    }
    Ok(sources)
}
fn blackchpok_pinned_source_schedule(root:&Path,revision:&str,sources:&[blackchpok_point_edit::native_migration::Source],planning_stop:&impl Fn()->bool)
    ->Result<blackchpok_point_edit::blackchpok_rust_migration_plan::SourceSchedule,String>{
    use blackchpok_point_edit::blackchpok_rust_migration_plan::{Plan,SourceSchedule};
    let plan_ref=format!("{revision}:docs/NATIVE_MODULE_PLAN.json");
    let mut schedule=match git_bytes(root,&["cat-file","blob",&plan_ref],4*1024*1024)
        .ok().and_then(|raw|Plan::parse(&raw).ok()).and_then(|plan|plan.schedule(sources).ok()){
        Some(s)=>s,
        None=>{println!("MIGRATION_SCHEDULE_FALLBACK\tpinned_plan_unavailable_or_invalid");SourceSchedule::inventory(sources)}
    };
    // SR-09: exact Git static-import scheduling is independent of
    // model inference and compiler acceptance. Unknown input stays in
    // the inventory. Stop requests during the local scan prevent launch.
    if planning_stop(){return Err("STOP-MIGRATION present".into());}
    match schedule.prefer_imports(sources,|s|{
        if planning_stop(){return None;}
        git_bytes(root,&["cat-file","blob",&s.blob],512*1024).ok().and_then(|raw|String::from_utf8(raw).ok())
    }){
        Ok(c)=>println!("MIGRATION_IMPORT_PRIORITY\tscanned={}\tunavailable={}\tedges={}\taccepted=0",c.scanned,c.unavailable,c.edges),
        Err(e)=>println!("MIGRATION_IMPORT_PRIORITY\tfallback={e}\taccepted=0"),
    }
    if planning_stop(){return Err("STOP-MIGRATION present; no queue started".into());}
    println!("MIGRATION_SCHEDULE\texact={}\tstale={}\tunknown={}\tfallback={}\tindex=inventory_slot\taccepted=0",
        schedule.exact,schedule.stale,schedule.unknown,schedule.fallback);
    Ok(schedule)
}
fn pipeline_pass(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_migration_pipeline as pipeline,
        native_migration_drafts::Store,native_local_model::{Client,Completion,Error as ModelError},
        blackchpok_verification_compiler::{Compiler,Receipt,Error as CompilerError}};
    use std::{sync::atomic::{AtomicBool,Ordering},time::Duration};
    let repeated=args[0]=="--pipeline-watch"||args[0]=="--pipeline-native-watch";
    let diagnostic=args[0]=="--pipeline-native-trial";
    let embedded=args[0]=="--pipeline-native-watch"||diagnostic;
    let paced=repeated||diagnostic;
    if args.len()!=8{return Err("Usage: --pipeline-pass|--pipeline-watch|--pipeline-native-watch|--pipeline-native-trial <trusted repository> <full commit SHA> <private profile> <loopback port or native://blackchpok> <exact model id or GGUF path> <output tokens> <repair attempt>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let sources=if diagnostic{native_trial_sources(sources)?}else{sources};
    let port=if embedded{
        if args[4]!="native://blackchpok"{return Err("Expected native://blackchpok".into());}0
    }else{args[4].to_str().and_then(|s|s.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?};
    let model=args[5].to_str().ok_or("Invalid model")?.to_owned();
    let tokens=args[6].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output tokens")?;
    let attempt=args[7].to_str().and_then(|s|s.parse::<u64>().ok()).filter(|n|*n>0).ok_or("Invalid attempt")?;
    let planning_stop=||!matches!(std::fs::symlink_metadata(profile.join("STOP-MIGRATION")),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
    let schedule=blackchpok_pinned_source_schedule(&root,revision,&sources,&planning_stop)?;
    // The diagnostic may not create a new compiler approval or bypass
    // the existing parent Guardian lease/fence. Only draft data is separate.
    if diagnostic&&attempt!=1{return Err("Native diagnostic requires initial attempt 1".into());}
    let draft_profile=if diagnostic{
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"Invalid clock")?.as_nanos();
        let dir=profile.join(format!("native-diagnostic-{}-{stamp}",std::process::id()));
        let mut builder=std::fs::DirBuilder::new();
        #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
        builder.create(&dir).map_err(|e|format!("Fresh diagnostic directory unavailable: {e}"))?;
        println!("NATIVE_DIAGNOSTIC_DIRECTORY\t{}",dir.display());
        for s in &sources{println!("NATIVE_DIAGNOSTIC_SOURCE\t{}\t{}",s.path,s.blob);}
        dir
    }else{profile.clone()};
    let store=Store::open(&draft_profile,revision,&sources).map_err(|e|e.to_string())?;
    if repeated&&!diagnostic{
        let mut prior=Vec::new();
        for entry in std::fs::read_dir(&profile).map_err(|e|e.to_string())?{
            let entry=entry.map_err(|e|e.to_string())?;
            let name=entry.file_name();
            let Some(old)=name.to_str().and_then(|n|n.strip_prefix("native-drafts-"))else{continue;};
            if old==revision||old.len()!=revision.len()||!old.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){continue;}
            let kind=entry.file_type().map_err(|e|e.to_string())?;
            if !kind.is_dir()||kind.is_symlink(){continue;}
            prior.push((entry.metadata().and_then(|m|m.modified()).ok(),old.to_owned()));
        }
        prior.sort_by(|a,b|b.cmp(a));
        for (_,old) in prior{
            if planning_stop(){return Err("STOP-MIGRATION present; existing drafts retained".into());}
            if git_bytes(&root,&["merge-base","--is-ancestor",&old,revision],128).is_err(){continue;}
            let Ok(raw)=git_bytes(&root,&["ls-tree","-rz",&old],64*1024*1024)else{continue;};
            let Ok(previous)=inventory(&raw)else{continue;};
            match store.reuse_originals_from(&old,&previous,|s|{
                let raw=git_bytes(&root,&["cat-file","blob",&s.blob],1024*1024).map_err(std::io::Error::other)?;
                String::from_utf8(raw).map_err(|_|std::io::Error::new(std::io::ErrorKind::InvalidData,"Invalid Python source"))
            },&planning_stop){
                Ok((drafts,parts,held)) if drafts>0||parts>0||held>0=>println!("MIGRATION_REUSED\t{old}\tdrafts={drafts}\tparts={parts}\theld={held}\taccepted=0"),
                Ok(_)=>(),
                Err(e) if e.kind()==std::io::ErrorKind::InvalidData=>println!("MIGRATION_REUSE_HELD\t{old}\taccepted=0"),
                Err(e)=>return Err(format!("Draft recovery stopped; previous evidence retained: {e}")),
            }
        }
    }
    // Reuse the public manifest, exact pinned sources and current Guardian.
    // No dependency on the independent cloud process being online.
    let cloud_work=if repeated{
        use blackchpok_point_edit::native_public_migration::{Manifest,Work};
        Manifest::embedded().ok().and_then(|manifest|{
            let fragments=sources.iter().filter(|s|manifest.eligible(s)).filter_map(|s|
                git_bytes(&root,&["cat-file","blob",&s.blob],blackchpok_point_edit::native_public_migration::BLACKCHPOK_PUBLIC_PARENT_LIMIT)
                    .ok().and_then(|raw|manifest.blackchpok_admit_parent(s,&raw))).collect::<Vec<_>>();
            if fragments.is_empty(){None}else{match Work::open(&profile,fragments){
                Ok(w)=>Some(w),Err(e)=>{eprintln!("Cloud assembly unavailable: {e}");None}
            }}
        })
    }else{None};
    let reserve=if paced{
        match env::var("BLACKCHPOK_MIGRATION_DISK_RESERVE_MIB"){
            Ok(v)=>v.parse::<u64>().ok().filter(|n|*n>0).and_then(|n|n.checked_mul(1024*1024)).ok_or("Invalid staging disk reserve")?,
            Err(env::VarError::NotPresent)=>1024*1024*1024,
            Err(_)=>return Err("Invalid staging disk reserve".into()),
        }
    }else{0};
    if paced{
        let space=blackchpok_point_edit::blackchpok_resources::blackchpok_profile_storage(&profile);
        println!("MIGRATION_STORAGE\tavailable_bytes={:?}\treserve_bytes={reserve}",space.map(|s|s.available_to_caller));
    }
    let image=Compiler::configured_image().ok();
    let mut compiler=if repeated{None}else{Some(Compiler::from_env(&profile).map_err(|e|format!("Guardian unavailable: {e:?}"))?)};
    if repeated&&image.is_none(){println!("MIGRATION_COMPILER_DEFERRED\tApproval");}
    let stop_path=profile.join("STOP-MIGRATION");
    let stopping=||!matches!(std::fs::symlink_metadata(&stop_path),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
    if stopping(){return Err("STOP-MIGRATION present".into());}
    let cancel=AtomicBool::new(false);let done=AtomicBool::new(false);
    let deadline_hit=AtomicBool::new(false);
    let deadline=diagnostic.then(||std::time::Instant::now()+Duration::from_secs(600));
    let load=MigrationLoad::new();
    let mut governor=blackchpok_point_edit::native_resources::MemoryGovernor::default();
    if paced{load.update(governor.observe(blackchpok_point_edit::native_resources::HostMemory::detect()));}
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_>{fn drop(&mut self){self.0.store(true,Ordering::Release);}}
    struct Local<'a>{client:std::cell::RefCell<Option<Client>>,tokens:u32,cancel:&'a AtomicBool,
        repeated:bool,paced:bool,port:u16,key:String,model:String,profile:&'a Path,reserve:u64,load:&'a MigrationLoad}
    impl pipeline::Model for Local<'_>{
        fn translate(&self,source:&str)->Result<Completion,ModelError>{
            self.infer(|c|c.translate(source,self.tokens,self.cancel))
        }
        fn translate_with_strategy(&self,source:&str,strategy:blackchpok_point_edit::native_migration_point::GenerationStrategy)->Result<Completion,ModelError>{
            self.infer(|c|c.translate_with_strategy(source,self.tokens,self.cancel,strategy))
        }
        fn translate_part(&self,source:&str,strategy:blackchpok_point_edit::native_migration_point::GenerationStrategy,context:&str)->Result<Completion,ModelError>{
            self.infer(|c|c.translate_part(source,self.tokens,self.cancel,strategy,context))
        }
        fn repair(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
            self.infer(|c|c.repair(source,draft,receipt,self.tokens,self.cancel))
        }
        fn repair_with_strategy(&self,source:&str,draft:&str,receipt:&Receipt,strategy:blackchpok_point_edit::native_migration_point::RepairStrategy)->Result<Completion,ModelError>{
            self.infer(|c|c.repair_with_strategy(source,draft,receipt,self.tokens,self.cancel,strategy))
        }
        fn repair_with_interface(&self,source:&str,draft:&str,receipt:&Receipt,strategy:blackchpok_point_edit::native_migration_point::RepairStrategy,
            linked:Option<&blackchpok_point_edit::blackchpok_rust_migration_plan::InterfaceDiagnostics>)->Result<Completion,ModelError>{
            self.infer(|c|c.repair_with_interface(source,draft,receipt,self.tokens,self.cancel,strategy,linked))
        }
        fn blackchpok_repair_with_experience(&self,source:&str,draft:&str,receipt:&Receipt,strategy:blackchpok_point_edit::native_migration_point::RepairStrategy,
            linked:Option<&blackchpok_point_edit::blackchpok_rust_migration_plan::InterfaceDiagnostics>,learned:&[String])->Result<Completion,ModelError>{
            self.infer(|c|c.blackchpok_repair_with_experience(source,draft,receipt,self.tokens,self.cancel,strategy,linked,learned))
        }
        fn review_compiled(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
            self.infer(|c|c.review_compiled(source,draft,receipt,self.tokens,self.cancel))
        }
    }
    impl Local<'_>{
        fn connect(&self)->Result<Client,ModelError>{
            let client=if self.port==0{Client::embedded(Path::new(&self.model),self.cancel)}
                else{Client::connect(self.port,self.key.clone(),self.model.clone(),Duration::from_secs(900),self.cancel)};
            client.map(|c|c.with_knowledge_profile(self.profile))
        }
        fn infer(&self,mut op:impl FnMut(&Client)->Result<Completion,ModelError>)->Result<Completion,ModelError>{
            retry_local(self.repeated,self.cancel,||{
                if self.paced&&(!migration_storage_ready(self.profile,self.reserve,self.cancel)||!self.load.inference_turn(self.cancel)){return Err(ModelError::Cancelled);}
                let mut slot=self.client.borrow_mut();
                if slot.is_none(){
                    println!("UI_LOCAL_STATE\tloading");
                    let client=match self.connect(){Ok(c)=>c,Err(e)=>{println!("UI_LOCAL_STATE\tfailed\t{e:?}");return Err(e);}};
                    Self::report_connection(&client);
                    *slot=Some(client);
                }
                let c=slot.as_ref().unwrap();
                c.reset_generation_metrics();
                let started=std::time::Instant::now();
                println!("UI_LOCAL_STATE\tgenerating");
                let result=op(c);
                match &result{
                    Ok(_)=>println!("UI_LOCAL_STATE\tresponse"),
                    Err(e)=>{
                        println!("UI_LOCAL_STATE\tfailed\t{e:?}");
                        println!("MIGRATION_LOCAL_OPERATION\toutcome={e:?}\telapsed_ms={}\tcompleted_inference={}",started.elapsed().as_millis(),c.last_generation_metrics().is_some());
                    },
                }
                // A completed inference may still fail exact output
                // validation. Count its measured tokens, not a success.
                Self::report_metrics(c);
                if matches!(&result,Err(ModelError::Unavailable)){*slot=None;}
                result
            })
        }
        fn report_connection(client:&Client){
            let cpu=client.host_cpu();
            println!("LOCAL_RUNTIME\taddress={}\tcontext={}",client.address(),client.context_window());
            println!("ADAPTIVE_CPU os={} arch={} threads={:?} avx2={} avx512f={} neon={} context_window={} storage=unprobed",cpu.os,cpu.arch,cpu.threads,cpu.avx2,cpu.avx512f,cpu.neon,client.context_window());
            adaptive_memory();adaptive_gpu();
        }
        fn report_metrics(client:&Client){
            if let Some(m)=client.last_generation_metrics(){
                println!("LOCAL_INFERENCE prompt_tokens={} output_tokens={} completion_request_ms={} output_tokens_per_second={:?}",m.prompt_tokens,m.generated_tokens,m.request_elapsed.as_millis(),m.output_tokens_per_second());
                if let Some(t)=m.backend {println!("LOCAL_BACKEND_TIMINGS prompt_processed={} prompt_cached={} prefill_ms={} decode_ms={} decode_tokens_per_second={}",t.prompt_processed,t.prompt_cached,t.prefill_ms,t.decode_ms,t.decode_tokens_per_second);}
            }
        }
    }
    struct Isolated<'a>{compiler:Compiler,cancel:&'a AtomicBool}
    impl pipeline::Compiler for Isolated<'_>{
        fn image(&self)->&str{self.compiler.image()}
        fn check(&mut self,source:&str)->Result<Receipt,CompilerError>{let cancel=self.cancel;self.compiler.check(source,&||cancel.load(Ordering::Acquire))}
        fn dependency_trial(&mut self,source:&str,meta:&Receipt)->Result<Option<blackchpok_point_edit::blackchpok_verification_compiler::DependencyReceipt>,CompilerError>{
            let cancel=self.cancel;self.compiler.check_dependency(source,meta,&||cancel.load(Ordering::Acquire))
        }
    }
    // Reconnect in the compiler consumer, not on the GPU producer thread.
    // Retry only errors whose effect is known absent or cleaned up. Every
    // reopen enforces the durable compiler fence and same approved image.
    struct Recovering<'a>{compiler:Option<Compiler>,profile:&'a Path,image:String,cancel:&'a AtomicBool,reserve:u64,load:&'a MigrationLoad}
    impl Recovering<'_>{
        fn checked<T>(&mut self,mut op:impl FnMut(&mut Compiler,&AtomicBool)->Result<T,CompilerError>)->Result<T,CompilerError>{
            let mut delay=1u64;
            loop{
                if !migration_storage_ready(self.profile,self.reserve,self.cancel)||!self.load.compiler_turn(self.cancel){return Err(CompilerError::Cancelled);}
                let result=(||{
                    if self.compiler.is_none(){
                        let c=Compiler::from_env(self.profile)?;
                        if c.image()!=self.image{return Err(CompilerError::Approval);}
                        c.verify_environment(&||self.cancel.load(Ordering::Acquire))?;
                        self.compiler=Some(c);
                        println!("MIGRATION_PREFLIGHT\tguardian=verified");
                    }
                    let cancel=self.cancel;
                    op(self.compiler.as_mut().unwrap(),cancel)
                })();
                match result{
                    Err(CompilerError::Preflight|CompilerError::Transport)=>{
                        self.compiler=None;
                        println!("MIGRATION_COMPILER_RECONNECT\tbackoff_seconds={delay}");
                        let until=std::time::Instant::now()+Duration::from_secs(delay);
                        while std::time::Instant::now()<until{
                            if self.cancel.load(Ordering::Acquire){return Err(CompilerError::Cancelled);}
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        delay=(delay*2).min(30);
                    },
                    result=>return result,
                }
            }
        }
    }
    impl pipeline::Compiler for Recovering<'_>{
        fn image(&self)->&str{&self.image}
        fn check(&mut self,source:&str)->Result<Receipt,CompilerError>{
            self.checked(|compiler,cancel|compiler.check(source,&||cancel.load(Ordering::Acquire)))
        }
        fn dependency_trial(&mut self,source:&str,meta:&Receipt)->Result<Option<blackchpok_point_edit::blackchpok_verification_compiler::DependencyReceipt>,CompilerError>{
            // A missing profile is normal and cannot authorize a new
            // dependency environment. Reuse the same reconnect/fence port.
            if !Compiler::dependency_profile_configured(){return Ok(None);}
            self.checked(|compiler,cancel|compiler.check_dependency(source,meta,&||cancel.load(Ordering::Acquire)))
        }
    }
    let mut restored_contract_by_slot=std::collections::BTreeMap::<usize,[usize;4]>::new();
    println!("Eligible Python source files: {}",sources.len());
    for (index,s) in store.sources().iter().enumerate(){
        println!("UI_FILE_INVENTORY\t{}\t{}\t{}",index+1,s.path,s.blob);
        if store.status(index).ok()==Some(blackchpok_point_edit::native_migration_drafts::Status::VerifiedDraft){
            println!("PIPELINE\tDraftRecovered\t{}/{}\t{}",index+1,sources.len(),s.path);
            if let Some(image)=image.as_deref(){
                use blackchpok_point_edit::{native_migration_drafts::Screen,native_migration_compiler::State};
                let (metadata,contract)=match store.blackchpok_saved_file_stages(index,image){
                    Ok((state,screen))=>{
                        // Use the same exact reviewed contract eligibility
                        // as screen_local_candidates. Unsupported ordinary
                        // files and unchecked drafts do not become contracts.
                        if let Some(count)=blackchpok_restored_contract_slot(
                            blackchpok_point_edit::native_migration_contract::cases(&s.path,&s.blob).is_some(),screen){
                            restored_contract_by_slot.insert(index,count);
                        }
                        let metadata=match state{Some(State::Compiled)=>"compiled",Some(State::Failed)=>"failed",
                            Some(State::Blocked)=>"held",None=>"unchecked"};
                        let contract=match screen{Some(Screen::Passed)=>"passed",Some(Screen::Failed)=>"failed",
                            _=>"waiting"};
                        (metadata,contract)
                    },
                    Err(_)=>("held","waiting"),
                };
                println!("UI_FILE_RESTORED\t{}\t{}\t{}\t{metadata}\t{contract}",index+1,s.path,s.blob);
            }
        }
        if planning_stop(){break;}
        // Project existing chunk evidence before the scheduler reaches this file.
        // No source read for ordinary files with no saved chunk plan.
        match store.chunk_started(index){
            Ok(false)=>(),
            Ok(true)=>{
                let replay=(||->std::io::Result<(usize,usize)>{
                    let raw=git_bytes(&root,&["cat-file","blob",&s.blob],1024*1024).map_err(std::io::Error::other)?;
                    let text=String::from_utf8(raw).map_err(std::io::Error::other)?;
                    if !blackchpok_point_edit::blackchpok_migration_parts::blackchpok_source_matches(s,&text){
                        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"Pinned source identity mismatch"));
                    }
                    store.replay_saved_chunks(index,&text,&planning_stop,|ordinal,total,saved|{
                        let state=if saved{"saved"}else{"held"};
                        println!("UI_FILE_CHUNK\t{}\t{ordinal}\t{total}\t{state}",s.path);
                    })
                })();
                match replay{
                    Ok((saved,held)) if saved>0||held>0=>println!("MIGRATION_CHUNKS_RESTORED\tsaved={saved}\theld={held}\taccepted=0"),
                    Ok(_)=>(),
                    Err(_)=>println!("MIGRATION_CHUNK_RESTORE_HELD\taccepted=0"),
                }
            },
            Err(_)=>println!("MIGRATION_CHUNK_RESTORE_HELD\taccepted=0"),
        }
    }
    #[cfg(windows)]
    let _awake=paced.then(Awake::start);
    #[cfg(not(windows))]
    if paced{println!("MIGRATION_POWER\tidle_sleep_inhibited=unknown");}
    let snapshot_slots=std::sync::Mutex::new(std::collections::BTreeSet::<usize>::new());
    let snapshot_contract=std::sync::Mutex::new(
        if repeated&&image.is_some()&&!planning_stop(){Some(blackchpok_contract_totals(&restored_contract_by_slot))}else{None});
    if let Some(counts)=*snapshot_contract.lock().unwrap_or_else(|e|e.into_inner()){
        println!("MIGRATION_CONTRACT_SUMMARY\tpassed={}\tfailed={}\tpending={}\theld={}\taccepted=0",counts[0],counts[1],counts[2],counts[3]);
    }
    let result=std::thread::scope(|scope|->Result<pipeline::Report,String>{
        let _done=Done(&done);
        let stopped_report=||pipeline::Report{total:sources.len(),stopped:true,..Default::default()};
        let operator_stop=||paced&&pipeline::clean_operator_stop(&profile);
        if let (true,Some(image))=(repeated,image.as_ref()){
            let store=&store;let done=&done;let cancel=&cancel;
            let profile=&profile;let slots=&snapshot_slots;let contract=&snapshot_contract;
            scope.spawn(move||{
                use std::time::Instant;
                let mut last_count=None;let mut last_export=None;
                let extra=(store.sources().len() as u64).saturating_mul(4*1024*1024+65536)
                    .saturating_add(64*1024*1024);
                while !done.load(Ordering::Acquire)&&!cancel.load(Ordering::Acquire){
                    let n=(slots.lock().unwrap_or_else(|e|e.into_inner()).len(),*contract.lock().unwrap_or_else(|e|e.into_inner()));
                    if last_count!=Some(n)&&last_export.is_none_or(|t:Instant|t.elapsed()>=Duration::from_secs(300)){
                        if blackchpok_point_edit::blackchpok_resources::blackchpok_storage_below_reserve(
                            blackchpok_point_edit::blackchpok_resources::blackchpok_profile_storage(profile),reserve.saturating_add(extra))!=Some(true){
                            if migration_snapshot(store,image,"live"){last_count=Some(n);}
                        }else{println!("MIGRATION_HANDOFF_DEFERRED\tstorage_reserve");}
                        last_export=Some(Instant::now());
                    }
                    for _ in 0..10{
                        if done.load(Ordering::Acquire)||cancel.load(Ordering::Acquire){return;}
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }
        scope.spawn(||{
            while !done.load(Ordering::Acquire){
                if stopping(){cancel.store(true,Ordering::Release);break;}
                if deadline.is_some_and(|at|std::time::Instant::now()>=at){
                    deadline_hit.store(true,Ordering::Release);
                    cancel.store(true,Ordering::Release);
                    println!("NATIVE_DIAGNOSTIC_LIMIT\treason=deadline\taccepted=0");
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        if paced{
            let load=&load;let done=&done;
            scope.spawn(move||{
                use blackchpok_point_edit::native_resources::{HostMemory,CpuTimes,CpuPacer};
                let mut previous=CpuTimes::detect();
                let mut pacer=CpuPacer::default();
                let mut ticks=0u64;
                while !done.load(Ordering::Acquire){
                    load.update(governor.observe(HostMemory::detect()));
                    let next=CpuTimes::detect();
                    let busy=next.zip(previous).and_then(|(now,old)|now.busy_percent(old));
                    previous=next;
                    load.update_cpu(busy,pacer.observe(busy));
                    ticks=ticks.saturating_add(1);
                    if ticks%10==0{println!("MIGRATION_CPU_SAMPLE\tbusy_percent={busy:?}");}
                    // Independent 1-second observation; no model calls or
                    // locks held across sleep or host measurements.
                    for _ in 0..10{
                        if done.load(Ordering::Acquire){return;}
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }
        if paced{
            let load=&load;let done=&done;
            scope.spawn(move||{
                let Some(tool)=nvidia_tool()else{load.update_gpu(None,false);return;};
                let mut governor=blackchpok_point_edit::native_resources::ThermalGovernor::default();
                while !done.load(Ordering::Acquire){
                    let sample=nvidia_sample(&tool,done);
                    load.update_gpu(sample,governor.observe(sample));
                    for _ in 0..50{
                        if done.load(Ordering::Acquire){return;}
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }
        if let Some(c)=compiler.as_ref(){
            match c.verify_environment(&||cancel.load(Ordering::Acquire)){
                Ok(())=>println!("MIGRATION_PREFLIGHT\tguardian=verified"),
                Err(e) if repeated=>{println!("MIGRATION_COMPILER_DEFERRED\t{e:?}");compiler=None;},
                Err(e)=>return Err(format!("Guardian preflight failed: {e:?}")),
            }
        }
        let local=Local{client:std::cell::RefCell::new(None),tokens,cancel:&cancel,repeated,paced,port,
            key:env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),model,profile:&profile,reserve,load:&load};
        if !repeated||embedded{
            if embedded&&image.is_none(){return Err("Direct native launch requires the existing approved Guardian configuration; no queue started".into());}
            println!("UI_LOCAL_STATE\tloading");
            let client=match local.connect(){
                Ok(c)=>c,
                Err(ModelError::Cancelled) if operator_stop()=>return Ok(stopped_report()),
                Err(e)=>{println!("UI_LOCAL_STATE\tfailed\t{e:?}");return Err(format!("Local model unavailable: {e:?}; no queue started"));}
            };
            Local::report_connection(&client);
            if embedded{
                println!("UI_LOCAL_STATE\tgenerating");
                println!("NATIVE_PREFLIGHT\tgeneration=starting");
                let answer=match client.translate("def add(a: int, b: int) -> int:\n    return a + b\n",256,&cancel){
                    Ok(c)=>c,
                    Err(ModelError::Cancelled) if operator_stop()=>return Ok(stopped_report()),
                    Err(e)=>{println!("UI_LOCAL_STATE\tfailed\t{e:?}");return Err(format!("Direct native inference preflight failed: {e:?}; no queue started"));}
                };
                println!("UI_LOCAL_STATE\tresponse");
                println!("NATIVE_PREFLIGHT\tgeneration=completed\tprompt_tokens={}\toutput_tokens={}\taccepted=0",answer.prompt_tokens,answer.generated_tokens);
                Local::report_metrics(&client);
            }
            *local.client.borrow_mut()=Some(client);
        }
        let inspected=std::sync::Mutex::new(std::collections::BTreeSet::<String>::new());
        let read=|s:&blackchpok_point_edit::native_migration::Source|{
            let text=String::from_utf8(git_bytes(&root,&["cat-file","blob",&s.blob],1024*1024).map_err(std::io::Error::other)?)
                .map_err(std::io::Error::other)?;
            if !blackchpok_point_edit::blackchpok_migration_parts::blackchpok_source_matches(s,&text){
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"Pinned source identity mismatch"));
            }
            if inspected.lock().unwrap_or_else(|e|e.into_inner()).insert(s.path.clone()){
                let o=blackchpok_point_edit::blackchpok_migration_parts::blackchpok_planning_outline(&text);
                println!("MIGRATION_FIDELITY_INVENTORY\t{}\t{}\tdeclarations={}\tui_hints={}\tlexical_finished={}\taccepted=0",s.blob,s.path,o.declarations.len(),o.ui_hints.len(),o.lexical_scan_finished);
            }
            Ok(text)
        };
        let stop=||cancel.load(Ordering::Acquire)||stopping();
        let emit=|e:pipeline::Event|{
            if e.phase==pipeline::Phase::MetadataReady{
                snapshot_slots.lock().unwrap_or_else(|err|err.into_inner()).insert(e.index);
            }
            println!("PIPELINE\t{:?}\t{}/{}\t{}",e.phase,e.index,e.total,e.path);
        };
        let result=if repeated{
            let image_id=image.as_ref().ok_or("Compiler approval missing; no new drafts started; existing evidence retained")?;
            let mut compiler=Recovering{compiler:None,profile:&profile,image:image_id.clone(),cancel:&cancel,reserve,load:&load};
            let mut next=store.resume_round(image_id,attempt).map_err(|e|format!("Repair checkpoint requires review: {e}"))?;
            let order=schedule.indices_for(store.sources()).ok_or("Schedule inventory mismatch")?;
            let mut focus=store.blackchpok_focus_for_attempt_with(image_id,next,||{
                pipeline::blackchpok_initial_focus_with_recovery(&store,&schedule,image_id,Some(next))
                    .map(|initial|(initial,1))
            }).map_err(|e|format!("File focus checkpoint or initial inspection requires review: {e:?}"))?;
            let mut idle=30u64;
            let mut report=pipeline::blackchpok_inventory_report(&store,image_id).map_err(|e|format!("Inventory evidence: {e:?}"))?;
            let mut previous_ready=report.metadata_ready;
            let mut lap_progress=false;
            let mut contract_by_slot=restored_contract_by_slot;
            println!("MIGRATION_ROUND_RESUME\tattempt={next}");
            // Publish the already verified inventory before the first
            // potentially long model request. No extra scan or inference.
            println!("{}",report.blackchpok_inventory_round_line(next));
            println!("MIGRATION_LOCAL_PRIMARY\tgeneration=direct\tcloud_required=0\twindow=1\tfocus=file");
            'rounds:loop{
                if stop(){report.stopped=true;break Ok(report);}
                let (slot,turn)=focus;
                let path=&store.sources().get(slot).ok_or("File focus outside inventory")?.path;
                println!("MIGRATION_FILE_FOCUS\t{}\t{turn}/5\tattempt={next}\taccepted=0",path);
                let retry=std::cell::Cell::new(false);
                let park=std::cell::Cell::new(false);
                let mut repair_turn=pipeline::BlackchpokRepairTurn::default();
                let focused=match pipeline::blackchpok_run_focused(&store,&schedule,slot,&local,&mut compiler,next,&read,&stop,|e|{
                    use pipeline::Phase;
                    repair_turn.blackchpok_observe(e.phase);
                    if matches!(e.phase,Phase::ModelInvalidResponse|Phase::ModelContextFull|Phase::ModelTruncated|Phase::DuplicateRepair){retry.set(true);}
                    if matches!(e.phase,Phase::DependencyReview|Phase::EvidenceHeld|Phase::CompilerIncomplete){park.set(true);}
                    emit(e);
                }){
                    Ok(r)=>r,
                    Err(e) if pipeline::cancelled(&e)&&operator_stop()=>return Ok(stopped_report()),
                    Err(e)=>{
                        // Even a failed focus has useful stage observations.
                        // Emit the fixed projection before the fatal return.
                        println!("{}",repair_turn.blackchpok_exit(next,&e).blackchpok_encode());
                        return Err(format!("Focused pipeline stopped: {e:?}; evidence retained"));
                    },
                };
                println!("{}",repair_turn.blackchpok_summary(next,&focused));
                if focused.stopped||stop(){report.stopped=true;break Ok(report);}
                if focused.metadata_ready>0{
                    let contract=screen_local_candidates(&store,&mut compiler,&stop,Some((&local,next)),&read,Some(slot))?;
                    contract_by_slot.insert(slot,contract);
                    let counts=blackchpok_contract_totals(&contract_by_slot);
                    *snapshot_contract.lock().unwrap_or_else(|e|e.into_inner())=Some(counts);
                    println!("MIGRATION_CONTRACT_SUMMARY\tpassed={}\tfailed={}\tpending={}\theld={}\taccepted=0",counts[0],counts[1],counts[2],counts[3]);
                    if contract[1]>0{retry.set(true);}
                    else{retry.set(false);}
                }
                // Remote lanes generate independently. Any local inference to
                // review their results stays on the same focused source.
                if !stop(){
                    if let Some(work)=&cloud_work{
                        match work.blackchpok_compile_saved_file_round(&mut compiler,&local,next,path,&stop,|path,state|println!("PUBLIC_WHOLE\t{path}\t{state:?}\taccepted=0")){
                            Ok(s)=>println!("PUBLIC_WHOLE_FOCUS\tcompiled={}\tfailed={}\theld={}\trepaired={}\taccepted=0",s.compiled,s.failed,s.held,s.repaired),
                            Err(e)=>eprintln!("Cloud whole-module check deferred; local evidence retained: {e}"),
                        }
                        match work.blackchpok_assemble_file_round(&mut compiler,Some((&local,next)),path,&stop,|path,state|println!("PUBLIC_ASSEMBLY\t{path}\t{state:?}\taccepted=0")){
                            Ok(s)=>println!("PUBLIC_ASSEMBLY_FOCUS\tcompiled={}\tfailed={}\theld={}\tincomplete={}\treused={}\trepaired={}\taccepted=0",s.compiled,s.failed,s.held,s.incomplete,s.reused,s.repaired),
                            Err(e)=>eprintln!("Cloud assembly deferred; local evidence retained: {e}"),
                        }
                    }
                }
                if stop(){report.stopped=true;break Ok(report);}
                report=pipeline::blackchpok_inventory_report(&store,image_id).map_err(|e|format!("Inventory evidence: {e:?}"))?;
                report.drafted=focused.drafted;report.repaired=focused.repaired;
                println!("{}",report.blackchpok_inventory_round_line(next));
                lap_progress|=focused.drafted>0||report.metadata_ready>previous_ready;
                previous_ready=report.metadata_ready;
                let retry_same=!park.get()&&(retry.get()||focused.failed>0);
                let proposed=pipeline::blackchpok_next_focus(order,focus,retry_same).map_err(|e|format!("Focus transition: {e:?}"))?;
                let next_attempt=next.checked_add(1).ok_or("Repair attempt exhausted")?;
                let following=store.blackchpok_focus_for_attempt(image_id,next_attempt,proposed).map_err(|e|format!("File focus checkpoint requires review: {e}"))?;
                let same_turn=following.0==slot&&following.1>turn;
                println!("MIGRATION_FILE_FOCUS_RESULT\t{path}\tmetadata_ready={}\tcontract_passed={}\t{}\taccepted=0",focused.metadata_ready,
                    contract_by_slot.get(&slot).map_or(0,|c|c[0]),if same_turn{"retry_same"}else if focused.metadata_ready>0{"review_candidate"}else{"parked"});
                next=store.advance_round(image_id,next).map_err(|e|format!("Repair checkpoint requires review: {e}"))?;
                focus=following;
                // Pacing applies to a full unsuccessful lap, not to each
                // repair or switch. Completed originals are never regenerated.
                if !same_turn&&focus.0==order[0]{
                    if report.complete(){println!("MIGRATION_IDLE_WATCH\tlocal_metadata_complete=1\taccepted=0");}
                    let progress=lap_progress;lap_progress=false;
                    if let Some(seconds)=pipeline::next_round_wait(&mut idle,progress){
                        println!("MIGRATION_RETRY_WAIT\tseconds={seconds}");
                        let until=std::time::Instant::now()+Duration::from_secs(seconds);
                        while std::time::Instant::now()<until{
                            if stop(){report.stopped=true;break 'rounds Ok(report);}
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            }
        }else{
            let mut isolated=Isolated{compiler:compiler.take().ok_or("Compiler unavailable")?,cancel:&cancel};
            let report=pipeline::run_ordered(&store,&schedule,&local,&mut isolated,attempt,&read,&stop,emit);
            if report.as_ref().is_ok_and(|r|!r.stopped)&&!stop(){
                let contract=screen_local_candidates(&store,&mut isolated,&stop,diagnostic.then_some((&local as &dyn pipeline::Model,attempt)),&read,None)?;
                *snapshot_contract.lock().unwrap_or_else(|e|e.into_inner())=Some(contract);
            }
            if diagnostic&&operator_stop()&&report.as_ref().is_err_and(pipeline::cancelled){return Ok(stopped_report());}
            report
        };
        result.map_err(|e|format!("Pipeline stopped: {e:?}; evidence retained"))
    });
    // Always try to produce a local handoff at continuous-mode exit, even
    // after cancellation or a failed adapter. No uploads or source changes.
    if let (true,Some(image))=(paced,image.as_ref()){
        migration_snapshot(&store,image,"exit");
    }
    if diagnostic{
        println!("NATIVE_DIAGNOSTIC_RESULT\tdeadline={}\tcompleted_sweep={}\taccepted=0",deadline_hit.load(Ordering::Acquire),result.is_ok());
    }
    let result=result?;
    println!("PIPELINE_SUMMARY\tinventory={}\tvisited={}\tnew={}\tmetadata_ready={}\trepaired={}\theld={}\tfailed={}\taccepted=0",
        result.total,result.visited,result.drafted,result.metadata_ready,result.repaired,result.held,result.failed);
    if paced&&result.stopped&&pipeline::clean_operator_stop(&profile){
        println!("MIGRATION_STOPPED\treason=operator\tevidence_retained=1\taccepted=0");
        return Ok(());
    }
    if !result.complete(){return Err("Pipeline incomplete; no migration acceptance".into());}
    if diagnostic{
        let contract=*snapshot_contract.lock().unwrap_or_else(|e|e.into_inner());
        if deadline_hit.load(Ordering::Acquire)||!contract.is_some_and(|c|c[0]>0&&c[1]==0&&c[2]==0&&c[3]==0){
            return Err("Native diagnostic behavioral milestone incomplete; no migration acceptance".into());
        }
        println!("NATIVE_DIAGNOSTIC_MILESTONE\tmetadata_and_reviewed_screen=passed\taccepted=0");
    }
    Ok(())
}

// Finite pre-overnight real-work trial; not a production workload limit.
const TRIAL_FILES:[&str;2]=["blackchpok_ide/context_policy.py","blackchpok_ide/durable_io.py"];
fn real_migration_trial(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_migration_pipeline as pipeline,
        native_migration_drafts::Store,blackchpok_verification_compiler::{Compiler,Receipt,State,Error as CompilerError},
        native_local_model::{Client,Completion,Error as ModelError},
        native_public_migration::{Manifest,Work},native_discovery::{self,Event},native_discovery_state::{self,WatchEvent}};
    use std::{collections::BTreeSet,sync::atomic::{AtomicBool,AtomicUsize,Ordering},time::{Duration,Instant}};
    if args.len()!=10{return Err("Usage: --migration-live-test <repository> <full SHA> <private profile> <loopback port> <exact model ID> <output tokens> <trusted curl> <approved routes.tsv> <refresh seconds>".into());}
    let start=Instant::now();
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let all=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let sources:Vec<_>=all.into_iter().filter(|s|TRIAL_FILES.contains(&s.path.as_str())).collect();
    if sources.len()!=TRIAL_FILES.len(){return Err("Required real Python files missing".into());}
    let port=args[4].to_str().and_then(|s|s.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?;
    let model=args[5].to_str().filter(|s|!s.is_empty()&&s.len()<=4096&&!s.chars().any(char::is_control)).ok_or("Invalid model")?.to_owned();
    let tokens=args[6].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output tokens")?;
    let curl=Path::new(&args[7]);if !curl.is_absolute()||!curl.is_file(){return Err("Trusted absolute curl required".into());}
    let mut raw=Vec::new();std::fs::File::open(&args[8]).map_err(|_|"Approved routes unavailable")?
        .take(1024*1024+1).read_to_end(&mut raw).map_err(|_|"Routes unreadable")?;
    let routes=free_routes(&raw)?;
    let refresh=args[9].to_str().and_then(|s|s.parse::<u64>().ok()).and_then(|n|n.checked_mul(1000))
        .filter(|n|*n>0).ok_or("Provider-authorized refresh required")?;
    let manifest=Manifest::embedded().map_err(|_|"Public manifest invalid")?;
    let mut fragments=Vec::new();
    for s in &sources{
        let raw=git_bytes(&root,&["cat-file","blob",&s.blob],3600)?;
        fragments.push(manifest.admit(s,&raw).ok_or_else(||format!("Real trial file not eligible for public dispatch: {}",s.path))?);
        println!("LIVE_TEST_SOURCE\t{}\t{}",s.path,s.blob);
    }
    let stopping=||["STOP-MIGRATION","STOP-DISCOVERY"].iter().any(|name|
        !matches!(std::fs::symlink_metadata(profile.join(name)),Err(e) if e.kind()==std::io::ErrorKind::NotFound));
    if stopping(){return Err("Stop marker present".into());}
    let mut compiler=Compiler::from_env(&profile).map_err(|e|format!("Guardian unavailable: {e:?}"))?;
    compiler.verify_environment(&stopping).map_err(|e|format!("Guardian preflight failed: {e:?}"))?;
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"Invalid clock")?.as_nanos();
    let trial=profile.join(format!("native-live-test-{}-{stamp}",std::process::id()));
    let mut builder=std::fs::DirBuilder::new();
    #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
    builder.create(&trial).map_err(|e|format!("Fresh test directory unavailable: {e}"))?;
    println!("LIVE_TEST_DIRECTORY\t{}",trial.display());
    let store=Store::open(&trial,revision,&sources).map_err(|e|e.to_string())?;
    let work=Work::open_trial(&profile,&trial,fragments).map_err(|e|e.to_string())?;
    let cancel=AtomicBool::new(false);let done=AtomicBool::new(false);
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_>{fn drop(&mut self){self.0.store(true,Ordering::Release);}}
    struct Local<'a>{client:Client,tokens:u32,cancel:&'a AtomicBool,calls:AtomicUsize}
    impl pipeline::Model for Local<'_>{
        fn translate(&self,s:&str)->Result<Completion,ModelError>{
            let result=self.client.translate(s,self.tokens,self.cancel);
            if result.is_ok(){self.calls.fetch_add(1,Ordering::Relaxed);}
            result
        }
        fn repair(&self,s:&str,d:&str,r:&Receipt)->Result<Completion,ModelError>{
            self.client.repair(s,d,r,self.tokens,self.cancel)
        }
    }
    struct Check<'a>{compiler:&'a mut Compiler,cancel:&'a AtomicBool}
    impl pipeline::Compiler for Check<'_>{
        fn image(&self)->&str{self.compiler.image()}
        fn check(&mut self,s:&str)->Result<Receipt,CompilerError>{self.compiler.check(s,&||self.cancel.load(Ordering::Acquire))}
    }
    let image=compiler.image().to_owned();
    fn contract<C:pipeline::Compiler>(checker:&mut C,dir:&Path,lane:&str,path:&str,blob:&str,code:&str,r:&Receipt)->std::io::Result<bool>{
        use blackchpok_point_edit::{native_migration_contract as test,blackchpok_verification_compiler::blackchpok_sha256 as sha256};
        if path!=test::PATH{return Ok(false);}
        if r.state!=State::Compiled||Receipt::decode(r.encode().as_bytes(),code,checker.image()).is_err(){
            return Err(std::io::Error::other("Invalid original compiler evidence"));
        }
        let Some(probe)=test::probe_source(path,blob,code)else{return Ok(false);};
        let checked=match checker.check(&probe){
            Ok(r)=>r,
            Err(CompilerError::Policy|CompilerError::CandidateIncomplete)=>return Ok(false),
            Err(e)=>return Err(std::io::Error::other(format!("Behavior screen compiler stopped: {e:?}"))),
        };
        Receipt::decode(checked.encode().as_bytes(),&probe,checker.image()).map_err(|_|std::io::Error::other("Invalid behavior screen evidence"))?;
        let name=format!("{lane}-{}-{}.contract",r.sha256,sha256(probe.as_bytes()));
        let record=format!("BC-CONTEXT-CONTRACT-1\nsource_blob={blob}\ncandidate_sha256={}\ncases={}\n{}",r.sha256,test::CASES,checked.encode());
        // Different providers may return identical code. Retain the first
        // exact verified result without overwriting; compare repeated receipt.
        let target=dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&target){
            Ok(mut f)=>{f.write_all(record.as_bytes())?;f.sync_all()?;},
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{
                if std::fs::read(&target)?!=record.as_bytes(){return Err(std::io::Error::other("Conflicting behavior receipt"));}
            },
            Err(e)=>return Err(e),
        }
        let passed=checked.state==State::Compiled;
        println!("LIVE_TEST_CONTRACT\t{lane}\t{path}\tcandidate={}\tcases={}\tpassed={passed}",r.sha256,test::CASES);
        Ok(passed)
    }
    let result=std::thread::scope(|scope|->Result<(usize,usize,usize,usize,bool,bool),String>{
        let _done=Done(&done);
        scope.spawn(||while !done.load(Ordering::Acquire){
            if stopping(){cancel.store(true,Ordering::Release);break;}
            std::thread::sleep(Duration::from_millis(100));
        });
        let stop=||cancel.load(Ordering::Acquire)||stopping();
        let client=Client::connect(port,env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),model.clone(),Duration::from_secs(900),&cancel)
            .map_err(|e|format!("Real local model unavailable: {e:?}"))?;
        println!("LIVE_TEST_MODEL\tlocal={model}\tcontext={}",client.context_window());
        let local=Local{client,tokens,cancel:&cancel,calls:AtomicUsize::new(0)};
        let mut check=Check{compiler:&mut compiler,cancel:&cancel};
        let read=|s:&blackchpok_point_edit::native_migration::Source|
            String::from_utf8(git_bytes(&root,&["cat-file","blob",&s.blob],3600).map_err(std::io::Error::other)?).map_err(std::io::Error::other);
        let report=pipeline::run(&store,&local,&mut check,1,read,&stop,
            |e|println!("LIVE_TEST_LOCAL\t{:?}\t{}",e.phase,e.path)).map_err(|e|format!("Local trial stopped: {e:?}"))?;
        let calls=local.calls.load(Ordering::Relaxed);
        println!("LIVE_TEST_LOCAL_SUMMARY\tfresh_replies={calls}\tmetadata_ready={}\theld={}\tfailed={}",report.metadata_ready,report.held,report.failed);
        if stop(){return Err("Live test cancelled".into());}
        let mut local_contract=false;
        for (index,s) in sources.iter().enumerate(){
            if s.path==blackchpok_point_edit::native_migration_contract::PATH{
                if let Some((code,r,_))=store.compiled_candidate(index,&image).map_err(|e|e.to_string())?{
                    local_contract=contract(&mut check,&trial,"local",&s.path,&s.blob,&code,&r).map_err(|e|e.to_string())?;
                }
            }
        }
        let saved=AtomicUsize::new(0);
        native_discovery_state::watch_public(&profile,&routes,refresh,&Curl(curl),|e|{
            if matches!(&e,WatchEvent::Probe(Event::PublicSaved{..})){saved.fetch_add(1,Ordering::Relaxed);}
            println!("LIVE_TEST_CLOUD\t{e:?}");
        },&stop,&work).map_err(|e|format!("Cloud trial stopped: {e}"))?;
        let fresh=saved.load(Ordering::Relaxed);
        let mut covered=BTreeSet::new();
        let mut cloud_contract=false;
        let cloud=work.compile_with_observer(&mut check,None,&stop,|path,state|{
            if state==State::Compiled{covered.insert(path.to_owned());}
            println!("LIVE_TEST_CLOUD_METADATA\t{path}\t{state:?}");
        },|path,blob,code,r,checker|{
            if contract(checker,&trial,"cloud",path,blob,code,r)?{cloud_contract=true;}
            Ok(())
        }).map_err(|e|format!("Cloud compilation stopped: {e}"))?;
        println!("LIVE_TEST_CLOUD_SUMMARY\tfresh_replies={fresh}\tcompiled_alternatives={}\tcovered_files={}\tfailed={}\theld={}",cloud.compiled,covered.len(),cloud.failed,cloud.held);
        if stop()||report.stopped||cloud.stopped{return Err("Live test cancelled".into());}
        Ok((calls,report.metadata_ready,fresh,covered.len(),local_contract,cloud_contract))
    });
    let (passed,screen,details)=match result{
        Ok((local_replies,local_ready,cloud_replies,cloud_ready,local_contract,cloud_contract))=>{
            let passed=local_replies>=sources.len()&&local_ready==sources.len()&&cloud_replies>=sources.len()&&cloud_ready==sources.len();
            (passed,local_contract&&cloud_contract,format!("local_fresh_replies={local_replies}\nlocal_metadata_ready={local_ready}\ncloud_fresh_replies={cloud_replies}\ncloud_metadata_ready_files={cloud_ready}\nlocal_context_contract={local_contract}\ncloud_context_contract={cloud_contract}\n"))
        },
        Err(e)=>(false,false,format!("failure={}\n",e.replace(['\r','\n']," "))),
    };
    let report=format!("BC-LIVE-MIGRATION-1\nrevision={revision}\nimage={image}\nlocal_model={model}\nfiles={}\n{details}elapsed_ms={}\nmetadata_trial_passed={passed}\ncontext_contract_passed={screen}\nbehavior_parity=unverified\novernight_approved=false\naccepted=0\n",sources.len(),start.elapsed().as_millis());
    let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(trial.join("live-test-report.txt")).map_err(|e|e.to_string())?;
    f.write_all(report.as_bytes()).and_then(|_|f.sync_all()).map_err(|e|e.to_string())?;
    println!("LIVE_TEST_RESULT\tmetadata_trial_passed={passed}\tcontext_contract_passed={screen}\tbehavior_parity=unverified\taccepted=0\t{}",trial.display());
    if !passed||!screen{return Err("Real trial incomplete: inspect actual model replies, quota state, compiler and context contract evidence; no overnight approval".into());}
    Ok(())
}
fn saved_public_work(event:&blackchpok_point_edit::native_discovery::Event)->bool{
    use blackchpok_point_edit::native_discovery::Event;
    matches!(event,Event::PublicSaved{..}|Event::PublicPointSaved{..})
}
fn public_pass(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_public_migration::{Manifest,Work},native_discovery,
        native_discovery_state::{self,WatchEvent}};
    let continuous=args[0]=="--public-watch";
    let repair=args[0]=="--public-local-repair";
    let compile=args[0]=="--public-compile"||repair;
    if args.len()!=if repair{7}else if compile{4}else{7}{return Err("Usage: --public-pass|--public-watch <trusted repository> <full commit SHA> <private profile> <trusted absolute curl> <approved routes.tsv> <refresh seconds> OR --public-compile <repository> <SHA> <profile> OR --public-local-repair <repository> <SHA> <profile> <loopback port> <exact model ID> <output tokens>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let revision=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(revision.len(),40|64)||!revision.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let profile=std::fs::canonicalize(Path::new(&args[3])).map_err(|_|"Private profile unavailable")?;
    if profile.starts_with(&root)||root.starts_with(&profile){return Err("Profile and repository must be separate".into());}
    let commit_ref=format!("{revision}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&commit_ref],128)?).map_err(|_|"Invalid commit")?.trim()!=revision{return Err("Not an exact commit".into());}
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",revision],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let manifest=Manifest::embedded().map_err(|_|"Embedded publication manifest invalid")?;
    let mut fragments=Vec::new();
    for source in sources.iter().filter(|s|manifest.eligible(s)){
        let limit=if continuous||compile{blackchpok_point_edit::native_public_migration::BLACKCHPOK_PUBLIC_PARENT_LIMIT}else{3600};
        if let Ok(raw)=git_bytes(&root,&["cat-file","blob",&source.blob],limit){
            let admitted=if continuous||compile{manifest.blackchpok_admit_parent(source,&raw)}else{manifest.admit(source,&raw)};
            if let Some(f)=admitted{fragments.push(f);}
        }
    }
    if fragments.is_empty(){return Err("No exact public source eligible".into());}
    let work=Work::open(&profile,fragments).map_err(|e|format!("Public draft store refused: {e}"))?;
    let work=if continuous{work.with_specialization()}else{work};
    let work=if continuous{
        let stopped=||["STOP-DISCOVERY","STOP-MIGRATION"].iter().any(|name|
            !matches!(std::fs::symlink_metadata(profile.join(name)),Err(e) if e.kind()==std::io::ErrorKind::NotFound));
        match blackchpok_point_edit::blackchpok_verification_compiler::Compiler::configured_image().ok()
            .zip(blackchpok_pinned_source_schedule(&root,revision,&sources,&stopped).ok()){
            Some((image,schedule))=>work.blackchpok_with_lookahead(revision,&sources,&schedule,image),
            None=>work,
        }
    }else{work};
    println!("PUBLIC_ELIGIBLE\t{}\tverified published source parents; private files remain local",work.count());
    if continuous{println!("PUBLIC_SPECIALIZATION\tpoint_tasks={}\twhole_tasks={}\taccepted=0",work.point_count(),work.blackchpok_whole_count());}
    let stop=||["STOP-DISCOVERY","STOP-MIGRATION"].iter().any(|name|
        !matches!(std::fs::symlink_metadata(profile.join(name)),Err(e) if e.kind()==std::io::ErrorKind::NotFound));
    if stop(){return Err("Stop marker present".into());}
    if continuous{
        match work.replay_saved(&stop,|path,blob,key,kind|println!("UI_FILE_CLOUD\t{path}\t{blob}\t{key}\t{kind}\tsaved")){
            Ok((whole,points,held))=>println!("PUBLIC_RESTORED\twhole={whole}\tpoints={points}\theld={held}\taccepted=0"),
            Err(_)=>println!("PUBLIC_RESTORE_HELD\taccepted=0"),
        }
    }
    if compile{
        use blackchpok_point_edit::{blackchpok_verification_compiler::{Compiler,Receipt,Error},blackchpok_migration_pipeline};
        struct Checker<'a,F>{compiler:Compiler,stop:&'a F}
        impl<F:Fn()->bool> blackchpok_migration_pipeline::Compiler for Checker<'_,F>{
            fn image(&self)->&str{self.compiler.image()}
            fn check(&mut self,source:&str)->Result<Receipt,Error>{self.compiler.check(source,self.stop)}
            fn dependency_trial(&mut self,source:&str,meta:&Receipt)->Result<Option<blackchpok_point_edit::blackchpok_verification_compiler::DependencyReceipt>,Error>{
                self.compiler.check_dependency(source,meta,self.stop)
            }
        }
        let compiler=Compiler::from_env(&profile).map_err(|e|format!("Guardian unavailable: {e:?}"))?;
        let mut checker=Checker{compiler,stop:&stop};
        let report=if repair{
            use blackchpok_point_edit::native_local_model::{Client,Completion,Error as ModelError};
            use std::sync::atomic::{AtomicBool,Ordering};
            struct Local<'a>{client:Client,tokens:u32,cancel:&'a AtomicBool}
            impl blackchpok_migration_pipeline::Model for Local<'_>{
                fn translate(&self,_:&str)->Result<Completion,ModelError>{Err(ModelError::InvalidConfig)}
                fn repair(&self,source:&str,draft:&str,receipt:&Receipt)->Result<Completion,ModelError>{
                    self.client.repair(source,draft,receipt,self.tokens,self.cancel)
                }
            }
            let port=args[4].to_str().and_then(|s|s.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?;
            let model=args[5].to_str().ok_or("Invalid model")?.to_owned();
            let tokens=args[6].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid output tokens")?;
            let cancel=AtomicBool::new(false);let done=AtomicBool::new(false);
            struct Done<'a>(&'a AtomicBool);
            impl Drop for Done<'_>{fn drop(&mut self){self.0.store(true,Ordering::Release);}}
            std::thread::scope(|scope|->Result<_,String>{
                let _done=Done(&done);
                scope.spawn(||while !done.load(Ordering::Acquire){
                    if stop(){cancel.store(true,Ordering::Release);break;}
                    std::thread::sleep(std::time::Duration::from_millis(100));
                });
                checker.compiler.verify_environment(&stop).map_err(|e|format!("Guardian preflight failed: {e:?}"))?;
                let client=retry_local(true,&cancel,||Client::connect(port,env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),
                    model.clone(),std::time::Duration::from_secs(900),&cancel)).map_err(|e|format!("Local model unavailable: {e:?}"))?.with_knowledge_profile(&profile);
                let local=Local{client,tokens,cancel:&cancel};
                work.compile_and_repair(&mut checker,Some(&local),&stop,|path,state|println!("PUBLIC_METADATA\t{path}\t{state:?}")).map_err(|e|e.to_string())
            })?
        }else{work.compile_saved(&mut checker,&stop,|path,state|println!("PUBLIC_METADATA\t{path}\t{state:?}")).map_err(|e|e.to_string())?};
        println!("PUBLIC_COMPILE\t{report:?}\taccepted=0");
        if report.stopped||report.failed!=0||report.held!=0||report.compiled==0{return Err("Public compilation incomplete; no acceptance".into());}
        return Ok(());
    }
    let curl=Path::new(&args[4]);if !curl.is_absolute()||!curl.is_file(){return Err("Trusted absolute curl required".into());}
    let mut raw=Vec::new();std::fs::File::open(&args[5]).map_err(|_|"Approved routes unavailable")?
        .take(1024*1024+1).read_to_end(&mut raw).map_err(|_|"Routes unreadable")?;
    let mut routes=free_routes(&raw)?;
    let gemini=if continuous{GeminiSession::open(&profile)}else{None};
    if gemini.is_some(){
        let endpoint=Endpoint::parse(native_discovery::GEMINI_BASE).map_err(|_|"Configured Gemini route invalid")?;
        // Project-wide quota may apply. Conservative pacing until verified
        // provider-specific limits; never turn an unknown quota into retries.
        routes.push(native_discovery::Route{endpoint,rule:CatalogRule::AnonymousSynthetic,parallel:1,spacing_ms:60_000});
        println!("CONFIGURED_GEMINI\tfree-tier-attestation-present; live catalog required");
    }else if continuous{
        println!("CONFIGURED_GEMINI\tunavailable-or-free-tier-not-confirmed");
    }
    let paused=|endpoint:&Endpoint|stop()||!native_discovery::PublicWork::allowed(&work,endpoint);
    let transport=ConfiguredCurl{curl,gemini,paused:&paused};
    let refresh=args[6].to_str().and_then(|s|s.parse::<u64>().ok()).and_then(|n|n.checked_mul(1000))
        .filter(|n|*n>0).ok_or("Provider-authorized refresh required")?;
    let saved=std::sync::atomic::AtomicUsize::new(0);
    let emit=|e|{
        if matches!(&e,WatchEvent::Probe(event) if saved_public_work(event)){saved.fetch_add(1,std::sync::atomic::Ordering::Relaxed);}
        if let WatchEvent::Probe(event)=&e{cloud_ui_event(event);}
        if let WatchEvent::History(h)=&e{cloud_ui_history(h);}
        println!("PUBLIC_MIGRATION\t{e:?}");
    };
    if continuous{
        native_discovery_state::watch_public_continuous(&profile,&routes,refresh,&transport,emit,stop,&work)
    }else{
        native_discovery_state::watch_public(&profile,&routes,refresh,&Curl(curl),emit,stop,&work)
    }.map_err(|e|format!("Public pass incomplete: {e}"))?;
    let count=saved.load(std::sync::atomic::Ordering::Relaxed);
    println!("PUBLIC_PASS\tsaved={count}\taccepted=0; inert alternatives only; no automatic integration");
    if count==0&&!continuous{return Err("No new public draft saved; inspect quotas, permissions and existing evidence".into());}
    Ok(())
}
fn adaptive_hardware(){
    let c=blackchpok_point_edit::native_local_model::HostCpu::detect();
    println!("ADAPTIVE_CPU os={} arch={} threads={:?} avx2={} avx512f={} neon={} storage=unprobed",c.os,c.arch,c.threads,c.avx2,c.avx512f,c.neon);
    adaptive_memory();
    adaptive_gpu();
}
fn adaptive_gpu(){
    match blackchpok_point_edit::blackchpok_resources::blackchpok_gpu_observations(){
        None=>println!("ADAPTIVE_GPU inventory=unknown"),
        Some(gpus)=>{println!("ADAPTIVE_GPU observed_adapters={}; backend_capability=unprobed",gpus.len());
            for g in gpus {println!("ADAPTIVE_GPU vendor=0x{:04x} device=0x{:04x} dedicated_bytes={:?} unused_device_bytes={:?}; not allocation authority",g.vendor_id,g.device_id,g.dedicated_bytes,g.unused_device_bytes);}
        }
    }
}
fn adaptive_memory(){
    let m=blackchpok_point_edit::native_resources::HostMemory::detect();
    println!("ADAPTIVE_RAM total_bytes={:?} host_available_bytes={:?}; host observation, not allocation authority",m.total_bytes,m.available_bytes);
}
fn adaptive_storage(args:&[std::ffi::OsString])->Result<(),String>{
    if args.len()!=2{return Err("Usage: --adaptive-storage <Windows fixed drive letter>".into());}
    let drive=args[1].to_str().filter(|s|s.len()==1&&s.as_bytes()[0].is_ascii_alphabetic()).ok_or("Invalid drive letter")?.as_bytes()[0];
    let space=blackchpok_point_edit::blackchpok_resources::blackchpok_fixed_drive_space(drive).ok_or("Fixed drive capacity unavailable on this platform or drive")?;
    println!("ADAPTIVE_STORAGE caller_available_bytes={} caller_total_bytes={}; capacity only, SSD type unprobed",space.available_to_caller,space.total_to_caller);
    Ok(())
}
fn adaptive_placement(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_resources::{WeightMemory,plan_weights};
    if args.len()<4{return Err("Usage: --adaptive-placement <weight bytes> unified <shared budget|unknown> OR <weight bytes> discrete <cpu budget|unknown> <gpu budget|unknown>".into());}
    let bytes=args[1].to_str().and_then(|s|s.parse::<u64>().ok()).ok_or("Invalid weight bytes")?;
    let budget=|i:usize|->Result<Option<u64>,String>{
        match args.get(i).and_then(|s|s.to_str()){
            Some("unknown")=>Ok(None),
            Some(s)=>s.parse::<u64>().map(Some).map_err(|_|"Invalid remaining budget".into()),
            None=>Err("Missing remaining budget".into()),
        }
    };
    let mem=match (args[2].to_str(),args.len()){
        (Some("unified"),4)=>WeightMemory::Unified{shared:budget(3)?},
        (Some("discrete"),5)=>WeightMemory::Discrete{cpu:budget(3)?,gpu:budget(4)?},
        _=>return Err("Expected unified or discrete budgets after reserves".into()),
    };
    let plan=plan_weights(bytes,mem).ok_or("Empty weight size")?;
    println!("ADAPTIVE_PLACEMENT {plan:?}; byte feasibility only, no tensor placement or allocation");
    Ok(())
}
fn adaptive_compare(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_local_model::{Client,compare_profiles};
    use std::{sync::atomic::AtomicBool,time::Duration};
    if args.len()!=5||args[4]!="--dedicated-synthetic-servers"{
        return Err("Usage: --adaptive-compare <baseline loopback port> <candidate loopback port> <same exact model id> --dedicated-synthetic-servers".into());
    }
    let port=|i:usize|args[i].to_str().and_then(|s|s.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port");
    let baseline=port(1)?;let candidate=port(2)?;
    if baseline==candidate{return Err("Distinct isolated endpoints required".into());}
    let model=args[3].to_str().ok_or("Invalid model id")?.to_owned();
    let stop=AtomicBool::new(false);
    let key=env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default();
    let sample=|p|->Result<_,String>{
        let mut c=Client::connect(p,key.clone(),model.clone(),Duration::from_secs(120),&stop)
            .map_err(|e|format!("Dedicated endpoint unavailable: {e:?}"))?;
        c.benchmark_profile(&stop).map_err(|e|format!("Synthetic benchmark incomplete: {e:?}"))
    };
    // Sequential requests; both servers must already be independently
    // authorized and safely provisioned by the operator.
    let b=sample(baseline)?;let c=sample(candidate)?;
    println!("ADAPTIVE_COMPARE baseline_ms={:?} candidate_ms={:?} decision={:?}; synthetic recommendation only, no activation",
        b.median_request_ms(),c.median_request_ms(),compare_profiles(&b,&c));
    Ok(())
}
fn migration_model_quality(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_local_model::Client;
    use std::{sync::atomic::AtomicBool,time::Duration};
    if !matches!(args.len(),4|5)||args[3]!="--dedicated-synthetic-server"{
        return Err("Usage: --migration-model-quality <loopback port> <exact model id> --dedicated-synthetic-server [existing private profile]".into());
    }
    let port=args[1].to_str().and_then(|v|v.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?;
    let model=args[2].to_str().ok_or("Invalid model id")?.to_owned();
    let stop=AtomicBool::new(false);
    let client=Client::connect(port,env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),model,Duration::from_secs(120),&stop)
        .map_err(|e|format!("Local model unavailable: {e:?}"))?;
    let quality=client.probe_migration_quality(&stop).map_err(|e|format!("Migration reasoning probe incomplete: {e:?}"))?;
    println!("MIGRATION_MODEL_QUALITY\tpassed={}\ttotal={}\tcontext={}\tweak={:?}\tsynthetic_reasoning_only",quality.passed,quality.total,client.context_window(),quality.weak_topics());
    if let Some(profile)=args.get(4){
        client.save_knowledge_score(Path::new(profile),quality).map_err(|e|format!("Private knowledge profile save refused: {e}"))?;
        println!("KNOWLEDGE_PROFILE_SAVED\tlocal");
    }
    if quality.passed!=quality.total{return Err("Migration reasoning smoke checks incomplete; no migration acceptance".into());}
    Ok(())
}
fn adaptive_runtime(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_local_model::Client;
    use std::{sync::atomic::AtomicBool,time::Duration};
    let probe=args[0]=="--adaptive-cache-probe";
    if (!probe&&args.len()!=3)||(probe&&(args.len()!=4||args[3]!="--dedicated-synthetic-server")){
        return Err("Usage: --adaptive-runtime <loopback port> <exact model id> OR --adaptive-cache-probe <loopback port> <exact model id> --dedicated-synthetic-server (exclusive, synthetic-only server; no private cache persistence)".into());
    }
    let port=args[1].to_str().and_then(|v|v.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?;
    let model=args[2].to_str().ok_or("Invalid model id")?.to_owned();
    let stop=AtomicBool::new(false);
    let mut client=Client::connect(port,env::var("CHPOK_LOCAL_API_KEY").unwrap_or_default(),model,Duration::from_secs(120),&stop)
        .map_err(|e|format!("Local model unavailable: {e:?}"))?;
    if probe{
        let p=client.probe_prompt_cache(&stop).map_err(|e|format!("Synthetic cache probe inconclusive: {e:?}"))?;
        println!("ADAPTIVE_CACHE cold={:?} warm={:?} repeated={:?} identical_output_tokens={} reuse_observed={} faster_prefill_observed={}; synthetic-only, no profile activation",p.cold,p.warm,p.repeated,p.identical_output_tokens,p.reuse_observed(),p.faster_prefill_observed());
    }else{
        println!("ADAPTIVE_RUNTIME {:?}; advertised properties, no backend activation",client.runtime_properties(&stop).map_err(|e|format!("Runtime properties unavailable: {e:?}"))?);
    }
    Ok(())
}
fn adaptive_profile(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_gguf::inspect_layout,native_runtime_profile::*};
    if args.len()!=10{return Err("Usage: --adaptive-profile|--adaptive-profile-catalog <trusted GGUF> <trusted captured llama-server help file> <context> <remaining KV bytes> <f16|q8_0|q4_0> <default|mmap|lazy-mmap> <default|cpu|fit:MIB> <flash|no-flash> <ngram|no-ngram>".into());}
    let layout=inspect_layout(Path::new(&args[1])).map_err(|e|format!("GGUF layout refused: {:?}",e.kind()))?;
    let mut raw=Vec::new();std::fs::File::open(&args[2]).map_err(|_|"Captured help unavailable")?
        .take(1024*1024+1).read_to_end(&mut raw).map_err(|_|"Captured help unreadable")?;
    let help=HelpCaps::parse(std::str::from_utf8(&raw).map_err(|_|"Help must be UTF-8")?).map_err(|e|format!("Help refused: {e:?}"))?;
    let context=args[3].to_str().and_then(|s|s.parse().ok()).ok_or("Invalid context")?;
    let kv_budget_bytes=args[4].to_str().and_then(|s|s.parse().ok()).ok_or("Invalid KV budget")?;
    let cache=match args[5].to_str(){Some("f16")=>CacheChoice::F16,Some("q8_0")=>CacheChoice::Q8,Some("q4_0")=>CacheChoice::Q4,_=>return Err("Unsupported cache format".into())};
    let loading=match args[6].to_str(){Some("default")=>Loading::Default,Some("mmap")=>Loading::Mmap,Some("lazy-mmap")=>Loading::LazyMmap,_=>return Err("Unsupported load mode".into())};
    let placement=match args[7].to_str(){Some("default")=>Placement::Default,Some("cpu")=>Placement::Cpu,
        Some(s) if s.starts_with("fit:")=>Placement::Fit{reserve_mib:s[4..].parse().map_err(|_|"Invalid GPU reserve")?},_=>return Err("Unsupported placement".into())};
    let flash_attention=match args[8].to_str(){Some("flash")=>true,Some("no-flash")=>false,_=>return Err("Expected flash or no-flash".into())};
    let ngram=match args[9].to_str(){Some("ngram")=>true,Some("no-ngram")=>false,_=>return Err("Expected ngram or no-ngram".into())};
    let request=Request{context,kv_budget_bytes,cache,loading,placement,flash_attention,ngram,cpu_moe:false};
    if args[0]=="--adaptive-profile-catalog"{
        let entries=catalog(&layout,request,&help);
        let mut admitted=0usize;
        for (i,entry) in entries.iter().enumerate(){
            if entry.result.is_ok(){admitted+=1;}
            println!("ADAPTIVE_PROFILE_CANDIDATE {} {:?} {:?}",i+1,entry.request,entry.result);
        }
        println!("ADAPTIVE_PROFILE_CATALOG candidates={} eligible={} rejected={}; review-only, no startup or activation",
            entries.len(),admitted,entries.len()-admitted);
        if admitted==0{return Err("No eligible profile under supplied constraints".into());}
    }else{
        let plan=candidate(&layout,request,&help).map_err(|e|format!("Profile refused: {e:?}"))?;
        println!("ADAPTIVE_PROFILE {:?}; review-only argv, not executed or activated",plan);
    }
    Ok(())
}
fn adaptive_layout(args:&[std::ffi::OsString])->Result<(),String>{
    if args.len()!=2{return Err("Usage: --adaptive-layout <trusted local GGUF>".into());}
    let layout=blackchpok_point_edit::blackchpok_gguf::blackchpok_inspect_layout(Path::new(&args[1]))
        .map_err(|e|format!("GGUF layout inspection failed: {:?}: {}",e.kind(),e))?;
    println!("ADAPTIVE_LAYOUT {:?}; extent validation only, no model authentication or allocation",layout);
    Ok(())
}
fn adaptive_model(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::{native_gguf,context_policy::{estimate_kv,KvFormat}};
    if !matches!(args.len(),2|7){return Err("Usage: --adaptive-model <trusted local GGUF> [slots context remaining-KV-bytes key-format value-format]".into());}
    let model=native_gguf::inspect(Path::new(&args[1])).map_err(|e|format!("GGUF metadata inspection failed: {:?}",e.kind()))?;
    println!("ADAPTIVE_MODEL {:?}; metadata only, tensor layout unverified",model);
    if args.len()==7{
        let num=|i:usize|args[i].to_str().and_then(|v|v.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid positive count");
        let fmt=|i:usize|args[i].to_str().and_then(KvFormat::parse).ok_or("Unsupported KV format");
        let slots=num(2)?;let context=num(3)?;
        if model.context_length.is_none_or(|n|context>n){return Err("Context exceeds or lacks declared training context; no automatic extrapolation".into());}
        let budget=args[4].to_str().and_then(|v|v.parse::<u64>().ok()).ok_or("Invalid remaining KV budget")?;
        let shape=model.uniform_kv_shape(slots).ok_or("Uniform attention geometry unavailable")?;
        let plan=estimate_kv(shape,fmt(5)?,fmt(6)?,context,budget).ok_or("Invalid or overflowing KV estimate")?;
        println!("ADAPTIVE_MODEL_KV {plan:?}; payload estimate only, no runtime activation");
    }
    Ok(())
}
fn adaptive_kv(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::context_policy::{KvShape,KvFormat,estimate_kv};
    if args.len()!=9{return Err("Usage: --adaptive-kv-plan <layers> <key-width> <value-width> <slots> <context-per-slot> <remaining-payload-bytes> <f16|q8_0|q4_0> <f16|q8_0|q4_0>".into());}
    let num=|i:usize|args[i].to_str().and_then(|v|v.parse::<u32>().ok()).ok_or("Invalid geometry");
    let shape=KvShape{layers:num(1)?,key_width:num(2)?,value_width:num(3)?,slots:num(4)?};
    let budget=args[6].to_str().and_then(|v|v.parse::<u64>().ok()).ok_or("Invalid remaining budget")?;
    let format=|i:usize|args[i].to_str().and_then(KvFormat::parse).ok_or("Unsupported KV format");
    let result=estimate_kv(shape,format(7)?,format(8)?,num(5)?,budget).ok_or("Invalid or overflowing KV geometry")?;
    println!("KV_ESTIMATE payload_bytes={} bytes_per_token_all_slots={} max_context_by_payload={} fits_payload_budget={}; estimate only, no backend activation",result.payload_bytes,result.bytes_per_token_all_slots,result.max_context_by_payload,result.fits_payload_budget);
    Ok(())
}
fn refresh_knowledge(curl:&Path,stop:&impl Fn()->bool)->(usize,usize){
    use blackchpok_point_edit::blackchpok_agent_knowledge::blackchpok_refresh_online;
    let endpoint=Endpoint::parse("https://raw.githubusercontent.com/v1").expect("fixed reference endpoint");
    let mut fenced=false;
    let result=blackchpok_refresh_online(|url|{
        if fenced||stop(){return None;}
        match request_url(curl,&endpoint,url,None,16384,"8","text/plain"){
            Ok(body)=>Some(body),
            Err(e)=>{
                // A quota or authorization response stops further GETs in
                // this refresh. No proxies, alternate routes or credentials.
                if e.starts_with("HTTP status 429")||matches!(e.as_str(),"HTTP status 401"|"HTTP status 403"){fenced=true;}
                println!("KNOWLEDGE_FETCH_FAILED\t{e}");None
            }
        }
    },stop);
    println!("KNOWLEDGE_REFRESH\tfresh={}\tavailable={}\tpublic_reference_only",result.0,result.1);
    result
}
fn run()->Result<(),String>{
    let args:Vec<_>=env::args_os().skip(1).collect();
    if args.first().is_some_and(|a|a=="--knowledge-refresh"){
        if args.len()!=2{return Err("Usage: --knowledge-refresh <trusted absolute curl>".into());}
        let curl=Path::new(&args[1]);
        if !curl.is_absolute()||!curl.is_file(){return Err("Trusted absolute curl required".into());}
        if refresh_knowledge(curl,&||false).1==0{return Err("No public references retrieved; static knowledge remains available".into());}
        return Ok(());
    }
    let enabled=env::var("BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE").as_deref()==Ok("1");
    let eligible=args.first().and_then(|a|a.to_str()).is_some_and(|a|matches!(a,
        "--local-draft"|"--local-pass"|"--repair-pass"|"--pipeline-pass"|"--pipeline-watch"|"--pipeline-native-watch"|
        "--public-pass"|"--public-local-repair"|"--knowledge-once"|"--migration-live-test"));
    if !enabled||!eligible{return dispatch(&args);}
    let curl=match args.first().and_then(|a|a.to_str()){
        Some("--public-pass")=>args.get(4).cloned(),
        Some("--knowledge-once")=>args.get(1).cloned(),
        Some("--migration-live-test")=>args.get(7).cloned(),
        _=>env::var_os("BLACKCHPOK_MIGRATION_CURL"),
    };
    let Some(curl)=curl.map(std::path::PathBuf::from).filter(|p|p.is_absolute()&&p.is_file())else{
        println!("KNOWLEDGE_OFFLINE\ttrusted curl unavailable; static knowledge retained");
        return dispatch(&args);
    };
    // Baseline knowledge assessment never receives coached online hints.
    if args[0]=="--knowledge-once"{return dispatch(&args);}
    // Cloud public pass primes public context before dispatch; continuous
    // local inference starts immediately.
    if args[0]=="--public-pass"{
        refresh_knowledge(&curl,&||false);
        return dispatch(&args);
    }
    use std::sync::atomic::{AtomicBool,Ordering};
    use std::time::{Duration,Instant};
    let done=AtomicBool::new(false);
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_>{fn drop(&mut self){self.0.store(true,Ordering::Release);}}
    std::thread::scope(|scope|{
        let _done=Done(&done);
        scope.spawn(||{
            while !done.load(Ordering::Acquire){
                refresh_knowledge(&curl,&||done.load(Ordering::Acquire));
                // Fixed low-frequency reference refresh, not an inference
                // throttle; no waiting on this worker during normal work.
                let until=Instant::now()+Duration::from_secs(3600);
                while Instant::now()<until&&!done.load(Ordering::Acquire){std::thread::sleep(Duration::from_millis(100));}
            }
        });
        dispatch(&args)
    })
}
/// Read only the exact tracked plan and inventory; never execute source,
/// dispatch inference, create candidates or modify an existing run.
fn module_migration_plan(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::blackchpok_rust_migration_plan::{Plan,ReviewCounts,ImportIndex,ImportCounts};
    if args.len()!=3{return Err("Usage: --migration-module-plan <trusted repository> <full commit SHA>".into());}
    let root=std::fs::canonicalize(Path::new(&args[1])).map_err(|_|"Repository unavailable")?;
    let rev=args[2].to_str().ok_or("Invalid revision")?;
    if !matches!(rev.len(),40|64)||!rev.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err("Full commit SHA required".into());}
    let reference=format!("{rev}^{{commit}}");
    if std::str::from_utf8(&git_bytes(&root,&["rev-parse","--verify",&reference],128)?).map_err(|_|"Invalid commit")?.trim()!=rev{return Err("Not an exact commit".into());}
    let plan_ref=format!("{rev}:docs/NATIVE_MODULE_PLAN.json");
    let raw=git_bytes(&root,&["cat-file","blob",&plan_ref],4*1024*1024)?;
    let plan=Plan::parse(&raw).map_err(str::to_owned)?;
    let sources=inventory(&git_bytes(&root,&["ls-tree","-rz",rev],64*1024*1024)?).map_err(|_|"Invalid inventory")?;
    let schedule=plan.schedule(&sources).map_err(str::to_owned)?;
    for (position,&i) in schedule.indices_for(&sources).ok_or("Schedule inventory mismatch")?.iter().enumerate(){
        println!("MODULE_SCHEDULE\t{}\t{}\t{}\t{}",position+1,i+1,sources[i].blob,sources[i].path);
    }
    let (mut mapped,mut ambiguous,mut unmapped,mut reviewed,mut stale)=(0,0,0,0,0);
    let (mut exact_map,mut stale_map,mut missing_map)=(0,0,0);
    let (mut scanned,mut incomplete,mut unavailable,mut declarations,mut imports,mut unconfirmed_routes)=(0,0,0,0,0,0);
    let mut coverage=ReviewCounts::default();
    let mut ui_counts=[0usize;4];let mut ui_sources=0usize;
    let import_index=ImportIndex::new(&sources).map_err(str::to_owned)?;
    let mut import_counts=ImportCounts::default();
    let mut modules=std::collections::BTreeMap::<String,ReviewCounts>::new();
    for source in &sources{
        // Read the pinned Git object, never a mutable working-tree file.
        // A planning failure stays visible and cannot authorize generation.
        let text=git_bytes(&root,&["cat-file","blob",&source.blob],1024*1024)
            .ok().and_then(|raw|String::from_utf8(raw).ok());
        let review=text.as_deref().and_then(|s|plan.review_source(source,s));
        coverage.observe(review.as_ref());
        let group=plan.mapped_source(source).map(|m|m.primary_module.as_str()).unwrap_or("UNASSIGNED");
        modules.entry(group.to_owned()).or_default().observe(review.as_ref());
        if let Some(row)=&review{
            for d in &row.declarations{
                println!("MODULE_REVIEW_TASK\t{}\t{}:{}\t{}\t{}\t{}\t{:?}\taccepted=0",source.blob,source.path,d.line,group,d.kind,d.name,d.state);
            }
        }
        let outline=review.as_ref().map(|r|&r.outline);
        if let Some(o)=outline{
            use blackchpok_point_edit::native_migration_parts::UiKind;
            if !o.ui_hints.is_empty(){ui_sources+=1;}
            for h in &o.ui_hints{
                let slot=match h.kind{UiKind::Control=>0,UiKind::Layout=>1,UiKind::Interaction=>2,UiKind::Appearance=>3};
                ui_counts[slot]+=1;
                println!("MODULE_UI_OBLIGATION\t{}\t{}:{}:{}\t{:?}\t{}\tcandidate_only",source.blob,source.path,h.line,h.column,h.kind,h.symbol);
            }
            for r in import_index.inspect(source,o){
                import_counts.observe(&r);
                let candidates=r.candidates.iter().map(|s|format!("{}@{}",s.path,s.blob)).collect::<Vec<_>>().join(",");
                println!("MODULE_IMPORT_REVIEW\t{}\t{}:{}\t{}\t{:?}\t{}\taccepted=0",source.blob,source.path,r.line,r.hint,r.state,candidates);
            }
            if o.lexical_scan_finished{scanned+=1;}else{incomplete+=1;}
            declarations+=o.declarations.len();imports+=o.imports.len();
            println!("MODULE_OUTLINE\t{}\t{}\tlexical_finished={}\tdeclarations={}\timport_hints={}",source.blob,source.path,o.lexical_scan_finished,o.declarations.len(),o.imports.len());
            for d in &o.declarations{
                println!("MODULE_DECLARATION\t{}\t{}:{}\t{}\t{}\tcandidate_only",source.blob,source.path,d.line,d.kind,d.name);
            }
            for (line,name) in &o.imports{
                println!("MODULE_IMPORT_HINT\t{}\t{}:{}\t{}\tunresolved",source.blob,source.path,line,name);
            }
        }else{unavailable+=1;println!("MODULE_OUTLINE_UNAVAILABLE\t{}\t{}",source.blob,source.path);}
        let row=plan.route(source);
        if let Some(m)=plan.mapped_source(source){
            exact_map+=1;
            println!("MODULE_TARGET\t{}\t{}\t{}\t{}\t{}\t{}",source.path,m.primary_module,m.submodule,m.disposition,m.candidate_capabilities.join(","),m.secondary_modules.join(","));
        }else if plan.has_map_path(&source.path){stale_map+=1;println!("MODULE_TARGET_STALE\t{}",source.path);}
        else{missing_map+=1;println!("MODULE_TARGET_MISSING\t{}",source.path);}
        let status=match row.modules.len(){0=>{unmapped+=1;"UNASSIGNED"},1=>{mapped+=1;"FAMILY_HINT"},_=>{ambiguous+=1;"SPLIT_REVIEW"}};
        stale+=row.stale_functions;reviewed+=row.functions.len();
        println!("MODULE_SOURCE\t{}\t{}\t{}\t{}\tstale_functions={}",status,source.blob,source.path,row.modules.join(","),row.stale_functions);
        for f in row.functions{
            if review.as_ref().is_none_or(|r|r.unconfirmed_symbols.contains(&f.source_symbol)){
                unconfirmed_routes+=1;
                println!("MODULE_ROUTE_DECLARATION_UNCONFIRMED\t{}\t{}:{}\t{}",source.blob,source.path,f.start_line,f.source_symbol);
            }
            println!("MODULE_FUNCTION\t{}\t{}\t{}:{}-{}\t{}\t{}\t{}::{}",f.action,source.blob,source.path,f.start_line,f.end_line,f.source_symbol,f.capability,f.target_path,f.target_symbol);
        }
    }
    println!("MODULE_PLAN_SUMMARY\trevision={rev}\tinventory={}\tfamily_hint={mapped}\tsplit_review={ambiguous}\tunassigned={unmapped}\treviewed_routes={reviewed}\tstale_routes={stale}\taccepted=0",sources.len());
    println!("MODULE_MAP_SUMMARY\texact={exact_map}\tstale={stale_map}\tmissing={missing_map}\tmap_rows={}\taccepted=0",plan.mapped_count());
    println!("MODULE_OUTLINE_SUMMARY\tlexical_finished={scanned}\tincomplete={incomplete}\tunavailable={unavailable}\tdeclaration_candidates={declarations}\tunresolved_import_hints={imports}\tunconfirmed_route_declarations={unconfirmed_routes}\taccepted=0");
    for (id,c) in modules{
        println!("MODULE_REVIEW_GROUP\t{id}\tsources={}\tdeclarations={}\treferenced={}\tneeds_route={}\tambiguous={}\tunmapped={}\tnon_product={}\tpartial={}\tincomplete={}\tunavailable={}\tunconfirmed_routes={}\tstale_routes={}\taccepted=0",
            c.sources,c.declarations,c.referenced,c.needs_route,c.ambiguous,c.unmapped,c.non_product,c.partial,c.incomplete,c.unavailable,c.unconfirmed_routes,c.stale_routes);
    }
    println!("MODULE_IMPORT_SUMMARY\ttracked={}\tambiguous={}\tunresolved={}\tself_reference={}\tpartial={}\taccepted=0",
        import_counts.tracked,import_counts.ambiguous,import_counts.unresolved,import_counts.self_reference,import_counts.partial);
    println!("MODULE_UI_SUMMARY\tsources_with_hints={ui_sources}\tcontrols={}\tlayout={}\tinteraction={}\tappearance={}\taccepted=0",ui_counts[0],ui_counts[1],ui_counts[2],ui_counts[3]);
    let c=coverage;
    println!("MODULE_REVIEW_SUMMARY\tsources={}\tdeclarations={}\treferenced={}\tneeds_route={}\tambiguous={}\tunmapped={}\tnon_product={}\tpartial={}\tincomplete={}\tunavailable={}\tunconfirmed_routes={}\tstale_routes={}\taccepted=0",
        c.sources,c.declarations,c.referenced,c.needs_route,c.ambiguous,c.unmapped,c.non_product,c.partial,c.incomplete,c.unavailable,c.unconfirmed_routes,c.stale_routes);
    Ok(())
}

// The old Python discovery already used these two public directories.
// No provider credentials, model prompts, arbitrary URLs or follow-up requests.
fn scan_directories(args:&[std::ffi::OsString])->Result<(),String>{
    use blackchpok_point_edit::native_discovery::{DIRECTORY_SOURCES,directory_candidates,BLACKCHPOK_SEARCH_SOURCES,blackchpok_github_search_hints,blackchpok_web_search_hints,blackchpok_readme_hints};
    if args.len()!=2{return Err("Usage: --discover-directory-hints <trusted absolute curl>".into());}
    let curl=Path::new(&args[1]);
    if !curl.is_absolute()||!curl.is_file(){return Err("Trusted absolute curl required".into());}
    let results=std::thread::scope(|scope|{
        let jobs=DIRECTORY_SOURCES.into_iter().chain(BLACKCHPOK_SEARCH_SOURCES).map(|(host,url)|scope.spawn(move||{
            let result=(||->Result<Vec<String>,String>{
                let endpoint=Endpoint::parse(&format!("https://{host}/v1")).map_err(|_|"Invalid directory host".to_owned())?;
                let accept=match host{"raw.githubusercontent.com"=>"text/plain","html.duckduckgo.com"=>"text/html",_=>"application/json"};
                let raw=request_url(curl,&endpoint,url,None,1024*1024,"12",accept)?;
                match host{
                    "html.duckduckgo.com"=>blackchpok_web_search_hints(&raw).map_err(|_|"Search result markup unavailable".into()),
                    "api.github.com"=>{
                        let hints=blackchpok_github_search_hints(&raw).map_err(|_|"Invalid repository search response")?;
                        let mut found=hints.endpoints;
                        let mut checked=0usize;
                        // One search and at most four official README GETs.
                        // Stop this host on failure; never follow returned URLs.
                        for name in hints.repositories.iter().take(4){
                            let url=format!("https://api.github.com/repos/{name}/readme");
                            match request_url(curl,&endpoint,&url,None,131072,"12","application/vnd.github.raw+json"){
                                Ok(raw)=>match blackchpok_readme_hints(&raw){
                                    Ok(rows)=>{checked+=1;found.extend(rows);},
                                    Err(_)=>{println!("DIRECTORY_SCAN\tgithub-readme\tfailed\tInvalid README");break;}
                                },
                                Err(e)=>{println!("DIRECTORY_SCAN\tgithub-readme\tfailed\t{e}");break;}
                            }
                        }
                        println!("DIRECTORY_SCAN\tgithub-readme\tchecked\t{checked}");
                        Ok(found.into_iter().collect())
                    },
                    _=>directory_candidates(host,&raw).map_err(|_|"Invalid directory response".into()),
                }
            })();
            (host,result)
        })).collect::<Vec<_>>();
        jobs.into_iter().map(|j|j.join().map_err(|_|"Directory worker failed")).collect::<Result<Vec<_>,_>>()
    })?;
    let mut found=std::collections::BTreeSet::new();let mut succeeded=0;
    for (host,result) in results{
        match result{
            Ok(rows)=>{succeeded+=1;println!("DIRECTORY_SCAN\t{host}\tok\t{}",rows.len());found.extend(rows);},
            Err(e)=>println!("DIRECTORY_SCAN\t{host}\tfailed\t{e}"),
        }
    }
    for endpoint in found{println!("DIRECTORY_HINT\t{endpoint}");}
    if succeeded==0{return Err("All search and directory reads failed; existing candidates unaffected".into());}
    Ok(())
}

fn dispatch(args:&[std::ffi::OsString])->Result<(),String>{
    if args.first().is_some_and(|a|a=="--discover-directory-hints"){return scan_directories(args);}
    if args.first().is_some_and(|a|a=="--migration-module-plan"){return module_migration_plan(args);}
    if args.len()==1&&args[0]=="--adaptive-hardware"{adaptive_hardware();return Ok(());}
    if args.first().is_some_and(|a|a=="--adaptive-kv-plan"){return adaptive_kv(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-placement"){return adaptive_placement(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-storage"){return adaptive_storage(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-model"){return adaptive_model(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-layout"){return adaptive_layout(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-profile"||a=="--adaptive-profile-catalog"){return adaptive_profile(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-compare"){return adaptive_compare(&args);}
    if args.first().is_some_and(|a|a=="--migration-model-quality"){return migration_model_quality(&args);}
    if args.first().is_some_and(|a|a=="--adaptive-runtime"||a=="--adaptive-cache-probe"){return adaptive_runtime(&args);}
    if args.first().is_some_and(|a|a=="--migration-live-test"){return real_migration_trial(&args);}
    if args.first().is_some_and(|a|a=="--public-pass"||a=="--public-watch"||a=="--public-compile"||a=="--public-local-repair"){return public_pass(&args);}
    if args.first().is_some_and(|a|a=="--migration-export"){return export_migration(&args);}
    if args.first().is_some_and(|a|a=="--migration-review-export"){return blackchpok_export_review(&args);}
    if args.first().is_some_and(|a|a=="--migration-review-audit"){return blackchpok_audit_review(&args);}
    if args.first().is_some_and(|a|a=="--migration-verify-handoff"){return verify_migration_handoff(&args);}
    if args.first().is_some_and(|a|a=="--pipeline-pass"||a=="--pipeline-watch"||a=="--pipeline-native-watch"||a=="--pipeline-native-trial"){return pipeline_pass(&args);}
    if args.first().is_some_and(|a|a=="--repair-pass"){return repair_pass(&args);}
    if args.first().is_some_and(|a|a=="--compile-pass"){return compile_pass(&args);}
    if args.first().is_some_and(|a|a=="--local-pass"){return local_pass(&args);}
    if args.first().is_some_and(|a|a=="--local-draft"){return local_draft(&args);}
    if args.len()==1&&(args[0]=="--migration-knowledge"||args[0]=="--product-knowledge"){print!("{}",blackchpok_point_edit::blackchpok_agent_knowledge::blackchpok_handbook());return Ok(());}
    if args.first().is_some_and(|a|a=="--model-knowledge-history"){
        use blackchpok_point_edit::blackchpok_agent_knowledge::{KnowledgeIdentity,blackchpok_load_history as load_history,QUALITY_VERSION};
        let id=match args.get(2).and_then(|a|a.to_str()){
            Some("local") if args.len()==6=>{
                let port=args[3].to_str().and_then(|s|s.parse::<u16>().ok()).filter(|n|*n>0).ok_or("Invalid port")?;
                let window=args[4].to_str().and_then(|s|s.parse::<u32>().ok()).filter(|n|*n>0).ok_or("Invalid context")?;
                KnowledgeIdentity::local(port,args[5].to_str().ok_or("Invalid model id")?,window)
            },
            Some("cloud") if args.len()==5=>{
                let endpoint=Endpoint::parse(args[3].to_str().ok_or("Invalid endpoint")?).map_err(|_|"Invalid endpoint")?;
                KnowledgeIdentity::cloud(&endpoint.url(),args[4].to_str().ok_or("Invalid model id")?)
            },
            _=>return Err("Usage: --model-knowledge-history <private profile> local <port> <context> <model> OR --model-knowledge-history <private profile> cloud <HTTPS API base> <model>".into()),
        };
        match load_history(Path::new(&args[1]),&id).map_err(|e|format!("Knowledge history refused: {e}"))?{
            Some(h)=>{println!("KNOWLEDGE_HISTORY\tversion={QUALITY_VERSION}\tsamples={}\tlast_unix={}\tlast={}/{}",h.samples,h.last_unix,h.last.passed,h.last.total);
                for (topic,correct,incorrect) in h.topics(){println!("KNOWLEDGE_TOPIC\t{topic}\tcorrect={correct}\tincorrect={incorrect}");}},
            None=>println!("KNOWLEDGE_HISTORY\tunknown; no observed baseline"),
        }
        return Ok(());
    }
    if args.first().is_some_and(|a|a=="--watch-pool"||a=="--watch-once"||a=="--knowledge-once"){return watch_pool(&args);}
    if args.first().is_some_and(|a|a=="--discovery-history"||a=="--acknowledge-discovery"){return history_command(&args);}
    if args.first().is_some_and(|a|a=="--probe-pool"){return probe_pool(&args);}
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
    fn blackchpok_restored_contract_totals_survive_unrelated_focus_and_replace_same_slot(){
        use blackchpok_point_edit::native_migration_drafts::Screen;
        let mut by_slot=std::collections::BTreeMap::new();
        assert_eq!(blackchpok_restored_contract_slot(false,Some(Screen::Unsupported)),None);
        assert_eq!(blackchpok_restored_contract_slot(true,None),None);
        by_slot.insert(4,blackchpok_restored_contract_slot(true,Some(Screen::Passed)).unwrap());
        by_slot.insert(8,blackchpok_restored_contract_slot(true,Some(Screen::Pending)).unwrap());
        assert_eq!(blackchpok_contract_totals(&by_slot),[1,0,1,0]);
        by_slot.insert(12,[0,0,0,0]);
        assert_eq!(blackchpok_contract_totals(&by_slot),[1,0,1,0]);
        by_slot.insert(8,[0,1,0,0]);
        assert_eq!(blackchpok_contract_totals(&by_slot),[1,1,0,0]);
        by_slot.insert(8,[1,0,0,0]);
        assert_eq!(blackchpok_contract_totals(&by_slot),[2,0,0,0]);
    }
    #[test]
    fn native_diagnostic_selects_only_existing_reference_files(){
        use blackchpok_point_edit::native_migration::Source;
        let source=|path:&str|Source{path:path.into(),blob:"a".repeat(40)};
        let selected=native_trial_sources(vec![source(TRIAL_FILES[0]),source(TRIAL_FILES[1]),source("other.py")]).unwrap();
        assert_eq!(selected.len(),2);
        assert_eq!(selected[0].path,TRIAL_FILES[0]);
        assert_eq!(selected[1].path,TRIAL_FILES[1]);
        assert!(native_trial_sources(vec![source(TRIAL_FILES[0])]).is_err());
        assert!(native_trial_sources(vec![source(TRIAL_FILES[0]),source(TRIAL_FILES[0])]).is_err());
    }
    #[test]
    fn gemini_pages_stop_before_followup_and_detect_cycles(){
        use std::cell::Cell;
        for (cancel,expected) in [(true,1),(false,2)]{
            let n=Cell::new(0);
            let r=GeminiCatalog::pages(||cancel&&n.get()>0,|_|{
                n.set(n.get()+1);
                Ok(br#"{"models":[],"nextPageToken":"same"}"#.to_vec())
            });
            use blackchpok_point_edit::native_discovery::Failure;
            assert_eq!(r,Err(if cancel{Failure::CatalogStopped}else{Failure::Rejected}));
            assert_eq!(n.get(),expected);
        }
    }
    #[test]
    fn gemini_page_pause_never_caches_partial_results_or_discards_quota(){
        use blackchpok_point_edit::native_discovery::Failure;
        let now=std::time::Instant::now();
        let cache=GeminiCatalog::default();
        let paused=std::cell::Cell::new(false);
        let first=br#"{"models":[{"name":"models/gemini-3.8-flash","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"a&b"}"#;
        let second=br#"{"models":[]}"#;
        assert_eq!(cache.read(now,true,||GeminiCatalog::pages(||paused.get(),|_|{
            paused.set(true);Ok(first.to_vec())
        })),Err(Failure::CatalogStopped));
        assert_eq!(GeminiCatalog::pages(||true,|_|panic!("paused")),Err(Failure::CatalogStopped));
        paused.set(false);
        assert_eq!(GeminiCatalog::pages(||paused.get(),|_|{
            paused.set(true);Err(Failure::QuotaRetry(300_000))
        }),Err(Failure::QuotaRetry(300_000)));
        let mut calls=0;
        let wire=cache.read(now,true,||GeminiCatalog::pages(||false,|url|{
            calls+=1;
            match calls{
                1=>Ok(first.to_vec()),
                2=>{assert!(url.ends_with("&pageToken=a%26b"));Ok(second.to_vec())}
                _=>panic!("extra catalog page"),
            }
        })).unwrap();
        assert_eq!(calls,2);
        assert_eq!(cache.read(now,true,||panic!("should reuse complete catalog")).unwrap(),wire);
    }
    #[test]
    fn gemini_session_catalog_matches_python_expiry(){
        use blackchpok_point_edit::native_discovery::Failure;
        let cache=GeminiCatalog::default();
        let start=std::time::Instant::now();
        let t=|s|start+std::time::Duration::from_secs(s);
        assert_eq!(cache.read(t(0),true,||Ok(vec![1])).unwrap(),[1]);
        assert_eq!(cache.read(t(299),true,||Ok(vec![2])).unwrap(),[1]);
        assert_eq!(cache.read(t(300),true,||Err(Failure::Quota)),Err(Failure::Quota));
        assert_eq!(cache.read(t(301),true,||Ok(vec![3])).unwrap(),[3]);
        assert_eq!(GeminiCatalog::default().read(t(301),true,||Ok(vec![4])).unwrap(),[4]);
        assert_eq!(cache.read(t(302),false,||panic!()),Err(Failure::Authorization));
        assert_eq!(cache.read(t(303),true,||Ok(vec![5])).unwrap(),[5]);
    }
    #[test]
    fn saved_cloud_results_exclude_admission(){
        use blackchpok_point_edit::native_discovery::{Event,GEMINI_BASE};
        let endpoint=GEMINI_BASE.to_string();
        let model="fixture".to_string();
        assert!(!saved_public_work(&Event::Verified{endpoint:endpoint.clone(),model:model.clone(),latency_ms:1}));
        assert!(saved_public_work(&Event::PublicSaved{endpoint:endpoint.clone(),model:model.clone()}));
        assert!(saved_public_work(&Event::PublicPointSaved{endpoint,model}));
    }
    #[test]
    #[ignore="physical NVIDIA driver probe"]
    fn live_nvidia_sample(){
        let tool=nvidia_tool().expect("nvidia-smi");
        let sample=nvidia_sample(&tool,&std::sync::atomic::AtomicBool::new(false)).expect("GPU reading");
        println!("{sample:?}");
        assert!(sample.min_free_mib.is_some() && sample.max_busy_percent.is_some());
    }
    #[cfg(windows)]
    #[test]
    fn owner_gemini_dpapi_roundtrip_rotation_and_removal(){
        use blackchpok_point_edit::native_discovery::GeminiConfig;
        use std::{fs,time::{SystemTime,UNIX_EPOCH}};
        let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root=env::temp_dir().join(format!("bc-gemini-test-{}-{stamp}",std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Clean(std::path::PathBuf);
        impl Drop for Clean{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _clean=Clean(root.clone());
        let root=root.canonicalize().unwrap();
        assert!(GeminiSession::open(&root).is_none());
        assert!(GeminiConfig::save_owner_key(&root,"bad\nkey").is_err());
        let fixture="fixture-only-gemini-key-123";
        GeminiConfig::save_owner_key(&root,fixture).unwrap();
        let saved=fs::read(GeminiConfig::owner_path(&root).unwrap()).unwrap();
        assert!(!saved.windows(fixture.len()).any(|w|w==fixture.as_bytes()));
        let first=GeminiSession::open(&root).unwrap();
        assert!(first.key().is_some_and(|s|s.0==fixture.as_bytes()));
        GeminiConfig::save_owner_key(&root,"fixture-only-rotated-key").unwrap();
        assert!(first.key().is_none());
        let second=GeminiSession::open(&root).unwrap();
        assert!(second.key().is_some());
        GeminiConfig::remove_owner_key(&root).unwrap();
        assert!(second.key().is_none());
        assert!(GeminiSession::open(&root).is_none());
    }
    #[test]
    fn migration_account_key_is_refused_outside_explicit_gemini_route(){
        use blackchpok_point_edit::native_discovery::{Failure,Transport,GEMINI_BASE};
        assert!(GeminiSession::open(Path::new("not-an-absolute-profile")).is_none());
        let endpoint=Endpoint::parse(GEMINI_BASE).unwrap();
        let curl=Path::new("not-an-executable");
        let transport=ConfiguredCurl{curl,gemini:None,paused:&|_|false};
        assert!(!transport.configured_public_route(&endpoint));
        assert_eq!(transport.catalog(&endpoint),Err(Failure::Authorization));
        assert_eq!(transport.probe(&endpoint,"{}"),Err(Failure::Authorization));
        // The policy must win before executable validation, DNS or any IO.
        for payload in [None,Some("{}")]{
            let err=request_url_inner(curl,&endpoint,GEMINI_BASE,payload,1024,"1","application/json",Some("fixture_key")).unwrap_err();
            assert_eq!(err,"Free API policy: credential destination refused");
            assert_eq!(classify(err),Failure::Authorization);
        }
        assert_eq!(request_url_inner(curl,&endpoint,GEMINI_BASE,None,1024,"1","application/json",None).unwrap_err(),
            "Explicit trusted absolute curl executable required");
        let wrong=Endpoint::parse("https://example.org/v1").unwrap();
        assert_eq!(request_url_inner(curl,&wrong,"https://example.org/v1/models",None,1024,"1","application/json",Some("fixture_key")).unwrap_err(),"Free API policy: credential destination refused");
        assert_eq!(request_url_inner(curl,&endpoint,&format!("{GEMINI_BASE}/models?pageSize=100"),None,1024,"1","application/json",Some("fixture_key")).unwrap_err(),"Explicit trusted absolute curl executable required");
    }
    #[test]
    fn gemini_secret_is_stdin_only_and_config_escaping_is_bounded(){
        let raw=gemini_curl_config("fixture_key",Some(r#"{"text":"hello\\n\"x\""}"#)).unwrap();
        let config=std::str::from_utf8(&raw.0).unwrap();
        assert!(config.starts_with("header = \"x-goog-api-key: fixture_key\"\n"));
        assert_eq!(config.lines().count(),2);
        assert!(gemini_curl_config("bad\nurl",None).is_err());
        assert!(gemini_curl_config("fixture_key.segment-2",None).is_ok());
        for bad in ["", "x\rheader", "x\"x", "x\\x", "x x", "x\t", "x:1", &"x".repeat(257)]{
            assert!(gemini_curl_config(bad,None).is_err());
        }
        assert!(gemini_curl_config("fixture_key",Some("@file")).is_err());
        assert!(gemini_curl_config("fixture_key",Some("{\n}")).is_err());
    }
    #[test]
    fn transport_failures_keep_endpoint_recovery_scope(){
        for (reason,tag) in [("DNS resolution failed","Dns"),("No public IPv4 target","Dns"),
            ("Non-public target refused","UnsafeTarget"),("TLS handshake failed","Tls")]{
            assert_eq!(format!("{:?}",classify(reason.into())),tag);
        }
    }
    #[test]
    fn retry_after_is_exact_numeric_and_unknown_values_stay_fenced(){
        use blackchpok_point_edit::native_discovery::Failure;
        assert_eq!(parse_http_output(b"{\"data\":[]}\n200\n".to_vec()).unwrap(),b"{\"data\":[]}");
        assert_eq!(classify(parse_http_output(b"{}\n429\n120".to_vec()).unwrap_err()),Failure::QuotaRetry(120000));
        assert_eq!(classify(parse_http_output(b"{}\n429\nSat, 19 Dec 2026 12:00:00 GMT".to_vec()).unwrap_err()),Failure::Quota);
        assert_eq!(classify(parse_http_output(b"{}\n429\n".to_vec()).unwrap_err()),Failure::Quota);
        assert!(parse_http_output(b"{}\n200".to_vec()).is_err());
        for code in [400,404,406,422,501]{assert_eq!(classify(format!("HTTP status {code}")),Failure::HttpRejected(code));}
        for code in [408,500,502,503,504]{assert_eq!(classify(format!("HTTP status {code}")),Failure::HttpTemporary(code));}
        for code in [401,402,403,407]{assert_eq!(classify(format!("HTTP status {code}")),Failure::Authorization);}
    }
    #[test]
    fn diagnostic_rejects_private_reserved_and_documentation_addresses(){
        for s in ["127.0.0.1","10.0.0.1","100.64.0.1","169.254.169.254","172.16.0.1","192.168.1.1",
            "192.0.2.1","198.18.0.1","198.51.100.1","203.0.113.1","224.0.0.1","255.255.255.255"]{
            assert!(!public_v4(s.parse().unwrap()),"{s}");
        }
        assert!(public_v4("8.8.8.8".parse().unwrap()));
    }
}
