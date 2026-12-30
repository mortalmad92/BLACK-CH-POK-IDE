//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Callable authenticated history transport, isolated until independent admission.
//! Reuse the exact existing TLS policy and native history envelope. No keys
//! are generated, loaded from disk, published or enrolled here.
#![forbid(unsafe_code)]
use std::{io::{self,Read,Write},net::TcpStream,sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
use rustls::{Connection,sign::CertifiedKey,SignatureScheme};
use blackchpok_crypto::{
    blackchpok_history_exchange::{BlackChpokHistoryRequest,BlackChpokRetainedRole,BlackChpokHistorySync},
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
    let mut link=blackchpok_open_source(stream,key,peer,request,deadline,stop,authorized)?;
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
