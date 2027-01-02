//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Callable authenticated history transport, isolated until independent admission.
//! Reuse the exact existing TLS policy and native history envelope. No keys
//! are generated, loaded from disk, published or enrolled here.
#![forbid(unsafe_code)]
use std::{io::{self,Read,Write},net::{SocketAddr,TcpListener,TcpStream},sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
use rustls::{Connection,sign::CertifiedKey,SignatureScheme};
use crate::{
    blackchpok_history_exchange::{BlackChpokHistoryRequest,BlackChpokRetainedRole,BlackChpokHistorySync},
    blackchpok_service_control::BlackChpokServiceControl,
    blackchpok_native_role_service::{blackchpok_native_resume_service_with,blackchpok_native_retained_service_with},
    blackchpok_storage_lease::{
        blackchpok_adaptive_archive::BlackChpokVerifiedSegmentSource,
        blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        blackchpok_recovery_anchor_store::{BlackChpokHistoryReceipt,BlackChpokHistoryRetention},
    },
};
use crate::blackchpok_tls_channel::*;
type K=io::ErrorKind;
struct BlackChpokHistoryLink<'a>{
    channel:BlackChpokTlsChannel,deadline:Instant,stop:&'a AtomicBool,authorized:&'a dyn Fn()->bool,
}
fn blackchpok_check(deadline:Instant,stop:&AtomicBool,authorized:&dyn Fn()->bool)->io::Result<()>{
    // Interrupted would be retried by std::io::read_exact/write_all.
    if stop.load(Ordering::Acquire){return Err(K::ConnectionAborted.into());}
    if Instant::now()>=deadline{return Err(K::TimedOut.into());}
    if !authorized(){return Err(K::PermissionDenied.into());}
    Ok(())
}
fn blackchpok_key_check(key:&CertifiedKey,peer:&[u8])->io::Result<()>{
    let local=key.key.public_key().ok_or(K::PermissionDenied)?;
    if peer.is_empty()||peer.len()>BLACKCHPOK_HANDSHAKE_PIN_MAX||local.as_ref()==peer
        ||key.cert.len()!=1||key.cert[0].as_ref()!=local.as_ref()
        ||key.key.choose_scheme(&[SignatureScheme::ML_DSA_65]).is_none(){
        return Err(K::PermissionDenied.into());
    }
    Ok(())
}
impl<'a> BlackChpokHistoryLink<'a>{
    fn blackchpok_open(conn:Connection,stream:TcpStream,peer:Vec<u8>,deadline:Instant,
        stop:&'a AtomicBool,authorized:&'a dyn Fn()->bool)->io::Result<Self>{
        blackchpok_check(deadline,stop,authorized)?;
        if deadline.saturating_duration_since(Instant::now())>Duration::from_secs(60){
            return Err(K::InvalidInput.into());
        }
        // This isolated native candidate is limited to actual local TCP.
        // External routing/listener and production trust remain unadmitted.
        if !stream.peer_addr()?.ip().is_loopback()||!stream.local_addr()?.ip().is_loopback(){
            return Err(K::PermissionDenied.into());
        }
        stream.set_nodelay(true)?;stream.set_nonblocking(true)?;
        let mut gate=BlackChpokHandshakeGate::blackchpok_new(conn,stream,peer).map_err(|_|K::PermissionDenied)?;
        gate.deadline=gate.deadline.min(deadline);
        loop{
            blackchpok_check(deadline,stop,authorized)?;
            let done=gate.blackchpok_step().map_err(|e|match e{
                BlackChpokHandshakeError::Timeout=>K::TimedOut,
                BlackChpokHandshakeError::Io(k)=>k,
                _=>K::PermissionDenied,
            })?;
            if done{break;}
            std::thread::sleep(Duration::from_millis(1));
        }
        blackchpok_check(deadline,stop,authorized)?;
        let (mut conn,io)=gate.blackchpok_take_authenticated().map_err(|_|K::PermissionDenied)?;
        conn.set_buffer_limit(Some(BLACKCHPOK_TLS_CHANNEL_BUFFER));
        Ok(Self{channel:BlackChpokTlsChannel{channel:Some((conn,io)),pin:None},deadline,stop,authorized})
    }
    fn blackchpok_check(&mut self)->io::Result<()>{
        if let Err(e)=blackchpok_check(self.deadline,self.stop,self.authorized){
            self.channel.channel=None;return Err(e);
        }
        Ok(())
    }
    fn blackchpok_wire(&mut self,readable:bool)->io::Result<()>{
        self.blackchpok_check()?;
        self.channel.blackchpok_service_wire(readable,true)?;
        std::thread::sleep(Duration::from_millis(1));
        self.blackchpok_check()
    }
}
impl Read for BlackChpokHistoryLink<'_>{
    fn read(&mut self,buf:&mut [u8])->io::Result<usize>{
        if buf.is_empty(){return Ok(0);}
        loop{
            self.blackchpok_check()?;
            match self.channel.read(buf){
                Err(e) if matches!(e.kind(),K::WouldBlock|K::Interrupted)=>self.blackchpok_wire(true)?,
                result=>return result,
            }
        }
    }
}
impl Write for BlackChpokHistoryLink<'_>{
    fn write(&mut self,buf:&[u8])->io::Result<usize>{
        if buf.is_empty(){return Ok(0);}
        loop{
            self.blackchpok_check()?;
            match self.channel.write(buf){
                Err(e) if matches!(e.kind(),K::WouldBlock|K::Interrupted)=>self.blackchpok_wire(false)?,
                result=>return result,
            }
        }
    }
    fn flush(&mut self)->io::Result<()>{
        loop{
            self.blackchpok_check()?;
            match self.channel.flush(){
                Err(e) if matches!(e.kind(),K::WouldBlock|K::Interrupted)=>self.blackchpok_wire(false)?,
                result=>return result,
            }
        }
    }
}
/// Exact independently provisioned peer and local transport key, one
/// authenticated exchange. The authorization callback must check current
/// independent pin/route authority and return promptly. It is not a
/// substitute for durable anti-rollback, nor does TLS prove finality.
pub fn blackchpok_fetch_history(stream:TcpStream,key:Arc<CertifiedKey>,peer:Vec<u8>,
    request:&BlackChpokHistoryRequest,deadline:Instant,stop:&AtomicBool,
    authorized:&dyn Fn()->bool)->io::Result<Vec<u8>>{
    blackchpok_check(deadline,stop,authorized)?;blackchpok_key_check(&key,&peer)?;
    let conn=Connection::Client(blackchpok_client(Some(key),peer.clone(),false));
    let mut link=BlackChpokHistoryLink::blackchpok_open(conn,stream,peer,deadline,stop,authorized)?;
    let mut ready=[0;1];link.read_exact(&mut ready)?;
    if ready!=[1]{return Err(K::InvalidData.into());}
    let envelope=request.blackchpok_fetch_envelope(&mut link)?;
    link.blackchpok_check()?;
    Ok(envelope)
}
/// Serve one independently selected canonical range; no remotely supplied
/// path, floor, key or authority. The export callback must be bounded by
/// the same deadline; revocation is checked again before any disclosure.
pub fn blackchpok_serve_history(stream:TcpStream,key:Arc<CertifiedKey>,peer:Vec<u8>,
    request:&BlackChpokHistoryRequest,deadline:Instant,stop:&AtomicBool,
    authorized:&dyn Fn()->bool,export:impl FnOnce()->io::Result<Vec<u8>>)->io::Result<()>{
    let mut link=blackchpok_open_source(stream,key,peer,request,deadline,stop,authorized)?;
    let bytes=export()?;
    link.blackchpok_check()?;
    request.blackchpok_write_response(&mut link,&bytes)?;
    link.flush()
}
fn blackchpok_open_source<'a>(stream:TcpStream,key:Arc<CertifiedKey>,peer:Vec<u8>,
    request:&BlackChpokHistoryRequest,deadline:Instant,stop:&'a AtomicBool,
    authorized:&'a dyn Fn()->bool)->io::Result<BlackChpokHistoryLink<'a>>{
    blackchpok_check(deadline,stop,authorized)?;blackchpok_key_check(&key,&peer)?;
    let conn=Connection::Server(blackchpok_server(key,peer.clone()));
    let mut link=BlackChpokHistoryLink::blackchpok_open(conn,stream,peer,deadline,stop,authorized)?;
    link.write_all(&[1])?;link.flush()?;
    request.blackchpok_read_query(&mut link)?;
    link.blackchpok_check()?;
    Ok(link)
}
/// No intermediate local process or duplicated archive. The caller owns
/// the existing independently retained Chain source and its resource gate.
pub fn blackchpok_serve_segmented_history(stream:TcpStream,key:Arc<CertifiedKey>,peer:Vec<u8>,
    request:&BlackChpokHistoryRequest,source:&BlackChpokVerifiedSegmentSource<'_>,
    deadline:Instant,stop:&AtomicBool,authorized:&dyn Fn()->bool)->io::Result<()>{
    let current=||authorized()&&source.blackchpok_check_disclosure().is_ok();
    let mut link=blackchpok_open_source(stream,key,peer,request,deadline,stop,&current)?;
    request.blackchpok_write_segmented(&mut link,source)
}
/// Drive the actual retained Light Node's bounded synchronization cycle,
/// using its existing durable verifier, independent receipts and Explorer
/// publication path. The host provides an independently verified plan,
/// current peer authorization and a bounded connected loopback socket
/// factory; neither a TLS peer nor this adapter selects the next head.
/// Retry is owned by the existing read-only coordinator, never by apply.
pub fn blackchpok_run_retained_history(role:&mut BlackChpokRetainedRole<'_>,
    sync:&mut BlackChpokHistorySync,retention:&mut BlackChpokHistoryRetention,
    identities:&[BlackChpokPhaseBlockIdentity],max_steps:usize,key:Arc<CertifiedKey>,peer:Vec<u8>,
    deadline:Instant,stop:&AtomicBool,authorized:&dyn Fn()->bool,
    mut connect:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<TcpStream>,
    publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>
    )->io::Result<usize>{
    blackchpok_check(deadline,stop,authorized)?;
    if deadline.saturating_duration_since(Instant::now())>Duration::from_secs(60){
        return Err(K::InvalidInput.into());
    }
    blackchpok_key_check(&key,&peer)?;
    role.blackchpok_run(sync,retention,identities,max_steps,
        ||stop.load(Ordering::Acquire)||Instant::now()>=deadline,
        |request,attempt|{
            blackchpok_check(deadline,stop,authorized)?;
            let socket=connect(request,attempt)?;
            let envelope=blackchpok_fetch_history(socket,key.clone(),peer.clone(),request,deadline,stop,authorized)?;
            blackchpok_check(deadline,stop,authorized)?;
            Ok(envelope)
        },publish)
}


// Literal loopback only; no name resolution, arbitrary dial, public
// listener or discovery authority. Native service integration remains
// isolated pending independent transport and host security admission.
fn blackchpok_loopback(addr:SocketAddr)->bool{
    addr.port()!=0&&addr.ip().is_loopback()&&match addr{
        SocketAddr::V4(_)=>true,
        SocketAddr::V6(a)=>a.scope_id()==0&&a.flowinfo()==0,
    }
}
fn blackchpok_service_pause(stop:&AtomicBool,duration:Duration){
    let until=Instant::now()+duration;
    while !stop.load(Ordering::Acquire){
        let remaining=until.saturating_duration_since(Instant::now());
        if remaining.is_zero(){break;}
        std::thread::park_timeout(remaining.min(Duration::from_millis(25)));
    }
}

/// Own one already bound loopback listener and one immutable verified
/// segmented source for the native service lifetime. At most one
/// handshake and response are resident. Authorization and the original
/// resource reservation fence every wire operation. Failed peers do not
/// acquire a new trust pin or alter the archive; rate-limit new attempts.
/// Readiness is local retained-service readiness, never live finality.
pub fn blackchpok_serve_segmented_loopback(
    listener:TcpListener,source:&BlackChpokVerifiedSegmentSource<'_>,
    allowed:&[BlackChpokHistoryRequest],key:Arc<CertifiedKey>,peer:Vec<u8>,
    mut control:BlackChpokServiceControl<'_>,authorized:&dyn Fn()->bool)->io::Result<()>{
    let stop=control.blackchpok_stop_flag();
    if !blackchpok_loopback(listener.local_addr()?)||allowed.is_empty()||allowed.len()>64{
        return Err(K::InvalidInput.into());
    }
    blackchpok_key_check(&key,&peer)?;
    if !authorized(){return Err(K::PermissionDenied.into());}
    let mut seen=std::collections::BTreeSet::new();
    for request in allowed{
        request.blackchpok_check_segmented_scope(source)?;
        if !seen.insert(request.blackchpok_query_frame()?){return Err(K::InvalidInput.into());}
    }
    let check_source=||source.blackchpok_verify_retained_tail().map_err(|_|io::Error::from(K::PermissionDenied));
    check_source()?;
    listener.set_nonblocking(true)?;
    if stop.load(Ordering::Acquire){return Ok(());}
    control.blackchpok_ready()?;
    let mut next_check=Instant::now()+Duration::from_secs(30);
    let current=||authorized()&&source.blackchpok_check_disclosure().is_ok();
    while !stop.load(Ordering::Acquire){
        if !current(){return Err(K::PermissionDenied.into());}
        if Instant::now()>=next_check{
            check_source()?;
            next_check=Instant::now()+Duration::from_secs(30);
        }
        match listener.accept(){
            Ok((socket,addr))=>{
                if blackchpok_loopback(addr){
                    let result=(||{
                        let conn=Connection::Server(blackchpok_server(key.clone(),peer.clone()));
                        let mut link=BlackChpokHistoryLink::blackchpok_open(conn,socket,peer.clone(),
                            Instant::now()+Duration::from_secs(15),stop,&current)?;
                        link.write_all(&[1])?;link.flush()?;
                        let request=BlackChpokHistoryRequest::blackchpok_read_allowed_query(&mut link,allowed)?;
                        request.blackchpok_write_segmented(&mut link,source)
                    })();
                    if stop.load(Ordering::Acquire){break;}
                    if result.is_err(){
                        // Do not treat revoked resources or a damaged
                        // retained tail as an ordinary remote failure.
                        if !current(){return Err(K::PermissionDenied.into());}
                        check_source()?;
                    }
                }
                // Bound admission churn even for fast failures. A queued
                // client waits; no worker proliferation or retry storm.
                blackchpok_service_pause(stop,Duration::from_millis(250));
            }
            Err(e) if matches!(e.kind(),K::WouldBlock|K::Interrupted)=>{
                blackchpok_service_pause(stop,Duration::from_millis(25));
            }
            Err(e)=>return Err(e),
        }
    }
    check_source()
}

// Validate transport admission before opening any native role store.
// Keep the same limits for clean startup and interrupted recovery.
fn blackchpok_retained_transport_admission(endpoint:SocketAddr,key:&CertifiedKey,peer:&[u8],
    poll:Duration,max_steps:usize,authorized:&dyn Fn()->bool)->io::Result<()>{
    if !blackchpok_loopback(endpoint){return Err(K::PermissionDenied.into());}
    if !(Duration::from_millis(250)..=Duration::from_secs(60)).contains(&poll)
        ||!(1..=64).contains(&max_steps){return Err(K::InvalidInput.into());}
    blackchpok_key_check(key,peer)?;
    if !authorized(){return Err(K::PermissionDenied.into());}
    Ok(())
}

/// Native service-managed retained Light Node over one preprovisioned
/// loopback endpoint. No remote head is accepted as a plan; the trusted
/// selector supplies independently verified identities. Reuse the
/// existing read-only retry/backoff and durable commit/recovery cycle.
pub fn blackchpok_serve_retained_loopback(
    role:BlackChpokRetainedRole<'_>,sync:&mut BlackChpokHistorySync,
    retention:&mut BlackChpokHistoryRetention,endpoint:SocketAddr,
    key:Arc<CertifiedKey>,peer:Vec<u8>,control:BlackChpokServiceControl<'_>,
    poll:Duration,max_steps:usize,authorized:&dyn Fn()->bool,
    mut select:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)
        ->io::Result<Option<Vec<BlackChpokPhaseBlockIdentity>>>,
    mut publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>
    )->io::Result<()>{
    blackchpok_retained_transport_admission(endpoint,&key,&peer,poll,max_steps,authorized)?;
    let stop=control.blackchpok_stop_flag();
    // Recheck the trusted host grant at the readiness and publication
    // boundaries as well as on the wire. A completed canonical commit is
    // never rolled back or replayed if publication authority is revoked.
    let mut ready=||{
        if !authorized(){return Err(K::PermissionDenied.into());}
        (control.ready)()
    };
    let guarded=BlackChpokServiceControl::blackchpok_from_host(stop,&mut ready);
    role.blackchpok_serve_managed(sync,retention,guarded,poll,max_steps,
        |receipt,identity|{
            if !authorized(){return Err(K::PermissionDenied.into());}
            let plan=select(receipt,identity)?;
            if !authorized(){return Err(K::PermissionDenied.into());}
            Ok(plan)
        },
        |request,_|{
            let deadline=Instant::now()+Duration::from_secs(15);
            blackchpok_check(deadline,stop,authorized)?;
            let socket=TcpStream::connect_timeout(&endpoint,Duration::from_millis(500))?;
            let envelope=blackchpok_fetch_history(socket,key.clone(),peer.clone(),request,deadline,stop,authorized)?;
            blackchpok_check(deadline,stop,authorized)?;
            Ok(envelope)
        },|receipt,identity,snapshot|{
            if !authorized(){return Err(K::PermissionDenied.into());}
            publish(receipt,identity,snapshot)
        })
}

/// Clean retained startup through the exact native Light Node admission
/// path, followed by the same authenticated managed loop used after
/// recovery. A recovery request cannot be smuggled into this entrypoint.
/// The host already owns the key, peer pin, plan and publication grants.
pub fn blackchpok_start_retained_loopback(
    args:&[std::ffi::OsString],endpoint:SocketAddr,
    key:Arc<CertifiedKey>,peer:Vec<u8>,control:BlackChpokServiceControl<'_>,
    poll:Duration,max_steps:usize,authorized:&dyn Fn()->bool,
    select:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)
        ->io::Result<Option<Vec<BlackChpokPhaseBlockIdentity>>>,
    publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>
    )->io::Result<()>{
    if args.len()!=14{return Err(K::InvalidInput.into());}
    blackchpok_retained_transport_admission(endpoint,&key,&peer,poll,max_steps,authorized)?;
    blackchpok_native_retained_service_with(args,control,false,move|role,sync,retention,_,control|{
        blackchpok_serve_retained_loopback(role,sync,retention,endpoint,key,peer,control,poll,max_steps,
            authorized,select,publish)
    })
}

/// Reopen the native Light Node's existing interrupted receipt, fetch
/// only the independently provisioned successor if still pending, and
/// continue with the same managed role and leases. A completed intent
/// never causes another dial or application. This isolated entrypoint
/// accepts literal loopback only and creates no trust or keys.
pub fn blackchpok_resume_retained_loopback(
    args:&[std::ffi::OsString],endpoint:SocketAddr,
    key:Arc<CertifiedKey>,peer:Vec<u8>,control:BlackChpokServiceControl<'_>,
    poll:Duration,max_steps:usize,authorized:&dyn Fn()->bool,
    select:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)
        ->io::Result<Option<Vec<BlackChpokPhaseBlockIdentity>>>,
    publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>
    )->io::Result<()>{
    blackchpok_retained_transport_admission(endpoint,&key,&peer,poll,max_steps,authorized)?;
    let stop=control.blackchpok_stop_flag();
    let deadline=Instant::now()+Duration::from_secs(60);
    let recovery_key=key.clone();let recovery_peer=peer.clone();
    blackchpok_native_resume_service_with(args,control,
        |request,attempt|{
            blackchpok_check(deadline,stop,authorized)?;
            if attempt>0{
                blackchpok_service_pause(stop,Duration::from_millis(250u64<<attempt.saturating_sub(1).min(2)));
            }
            blackchpok_check(deadline,stop,authorized)?;
            let socket=TcpStream::connect_timeout(&endpoint,Duration::from_millis(500))?;
            let envelope=blackchpok_fetch_history(socket,recovery_key.clone(),recovery_peer.clone(),request,
                deadline.min(Instant::now()+Duration::from_secs(15)),stop,authorized)?;
            blackchpok_check(deadline,stop,authorized)?;
            Ok(envelope)
        },
        move|role,sync,retention,_,control|{
            blackchpok_serve_retained_loopback(role,sync,retention,endpoint,key,peer,control,poll,max_steps,
                authorized,select,publish)
        })
}
