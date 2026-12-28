//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-IPC; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded one-shot signed approval exchange on trusted inherited pipes.
//! INVARIANT: exact prepared challenge, fixed-width signature, no client paths or commands.
//! BOUNDARY: host-owned private pipe endpoints and timeout; no listener, encryption,
//! server authentication, OS peer credential or production signer provisioning.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use super::*;
use std::io::{Read,Write};

const BLACKCHPOK_DEVICE_IPC_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:IPC:v1\0";
const BLACKCHPOK_DEVICE_IPC_MAX:usize=8192;

fn blackchpok_ipc_write(output:&mut impl Write,kind:u8,body:&[u8])->Result<(),BlackChpokDeviceError>{
    use BlackChpokDeviceError as E;
    if body.is_empty()||body.len()>BLACKCHPOK_DEVICE_IPC_MAX{return Err(E::Layout);}
    output.write_all(BLACKCHPOK_DEVICE_IPC_DOMAIN).and_then(|_|output.write_all(&[kind]))
        .and_then(|_|output.write_all(&(body.len() as u32).to_be_bytes()))
        .and_then(|_|output.write_all(body)).and_then(|_|output.flush()).map_err(|e|E::Io(e.kind()))
}
fn blackchpok_ipc_read(input:&mut impl Read,kind:u8,maximum:usize)->Result<Vec<u8>,BlackChpokDeviceError>{
    use BlackChpokDeviceError as E;
    let mut domain=[0;BLACKCHPOK_DEVICE_IPC_DOMAIN.len()];
    input.read_exact(&mut domain).map_err(|e|E::Io(e.kind()))?;
    let mut header=[0;5];input.read_exact(&mut header).map_err(|e|E::Io(e.kind()))?;
    let len=u32::from_be_bytes(header[1..].try_into().map_err(|_|E::Layout)?) as usize;
    if domain!=BLACKCHPOK_DEVICE_IPC_DOMAIN||header[0]!=kind||len==0||len>maximum||len>BLACKCHPOK_DEVICE_IPC_MAX{
        return Err(E::Layout);
    }
    let mut body=vec![0;len];input.read_exact(&mut body).map_err(|e|E::Io(e.kind()))?;
    Ok(body)
}
/// Cabinet-side: receive only bounded challenge bytes. The independently
/// trusted signer must inspect the exact operation/scope/path and approve it;
/// this adapter never signs or holds a private key.
pub fn blackchpok_read_device_challenge(input:&mut impl Read)->Result<Vec<u8>,BlackChpokDeviceError>{
    blackchpok_ipc_read(input,1,BLACKCHPOK_DEVICE_IPC_MAX)
}
pub fn blackchpok_write_device_signature(output:&mut impl Write,signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    ->Result<(),BlackChpokDeviceError>{
    blackchpok_ipc_write(output,2,signature)
}
impl BlackChpokDeviceService{
    /// Automatic selection of the next bounded batch, with the same
    /// single-use signed approval as a manually selected operation.
    /// None means no new retained progress is required, not verified media.
    pub fn blackchpok_exchange_latest(&mut self,source:&dyn BlackChpokCertifiedSource,root:&Path,
        volume:Option<&BlackChpokNativeVolume>,input:&mut impl Read,output:&mut impl Write,
        gate:&BlackChpokResourceGate,available:u64)->Result<Option<BlackChpokDeviceOutcome>,BlackChpokDeviceError>{
        let result=(||{
            let Some(challenge)=self.blackchpok_prepare_latest(source,root,volume)? else{return Ok(None);};
            self.blackchpok_exchange_prepared(&challenge,input,output,Some(source),gate,available).map(Some)
        })();
        self.blackchpok_cancel();
        result
    }
    fn blackchpok_exchange_prepared(&mut self,challenge:&[u8],input:&mut impl Read,output:&mut impl Write,
        source:Option<&dyn BlackChpokCertifiedSource>,gate:&BlackChpokResourceGate,available:u64)
        ->Result<BlackChpokDeviceOutcome,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        blackchpok_ipc_write(output,1,challenge)?;
        let body=blackchpok_ipc_read(input,2,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES)?;
        let signature:[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]=body.try_into().map_err(|_|E::Layout)?;
        self.blackchpok_execute(&signature,source,gate,available)
    }
    /// One-shot exchange on separately provisioned private pipes. Caller
    /// owns cancellation/deadline enforcement and closes both endpoints.
    /// No command, path, key or retained floor is parsed from the client.
    pub fn blackchpok_exchange(&mut self,operation:BlackChpokDeviceOperation,root:Option<&Path>,
        volume:Option<&BlackChpokNativeVolume>,input:&mut impl Read,output:&mut impl Write,
        source:Option<&dyn BlackChpokCertifiedSource>,gate:&BlackChpokResourceGate,available:u64)
        ->Result<BlackChpokDeviceOutcome,BlackChpokDeviceError>{
        let result=(||{
            let challenge=self.blackchpok_prepare(operation,root,volume)?;
            self.blackchpok_exchange_prepared(&challenge,input,output,source,gate,available)
        })();
        self.blackchpok_cancel();
        result
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_frame_rejects_wrong_kind_and_oversize(){
        let mut wire=Vec::new();blackchpok_ipc_write(&mut wire,1,b"challenge").unwrap();
        assert_eq!(blackchpok_read_device_challenge(&mut wire.as_slice()).unwrap(),b"challenge");
        assert!(blackchpok_ipc_read(&mut wire.as_slice(),2,8192).is_err());
        let start=BLACKCHPOK_DEVICE_IPC_DOMAIN.len()+1;
        wire[start..start+4].copy_from_slice(&8193u32.to_be_bytes());
        assert!(blackchpok_read_device_challenge(&mut wire.as_slice()).is_err());
        assert!(blackchpok_read_device_challenge(&mut &wire[..3]).is_err());
    }
}


/// Two anonymous OS pipes with opposite directions; endpoints are owned,
/// not named/listening sockets. The trusted host must pass the cabinet end
/// only to its approved signer. No automatic signature or process launch.
pub struct BlackChpokDevicePipeEnd{
    pub input:std::io::PipeReader,pub output:std::io::PipeWriter,
}
pub fn blackchpok_device_pipe_pair()->Result<(BlackChpokDevicePipeEnd,BlackChpokDevicePipeEnd),BlackChpokDeviceError>{
    let (a_read,a_write)=std::io::pipe().map_err(|e|BlackChpokDeviceError::Io(e.kind()))?;
    let (b_read,b_write)=std::io::pipe().map_err(|e|BlackChpokDeviceError::Io(e.kind()))?;
    Ok((BlackChpokDevicePipeEnd{input:a_read,output:b_write},
        BlackChpokDevicePipeEnd{input:b_read,output:a_write}))
}
