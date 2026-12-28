//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-CABINET-WIRE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: strict public status and bounded signed approval framing.
//! INVARIANT: no private key, no arbitrary command input, no implicit freshness.
//! BOUNDARY: trusted provisioned native role and independently pinned profile.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::io::{self,Read,Write};
const BLACKCHPOK_DEVICE_IPC_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:IPC:v1\0";
pub const BLACKCHPOK_DEVICE_SIGNATURE_BYTES:usize=3309;
const BLACKCHPOK_DEVICE_FRAME_MAX:usize=8192;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokCabinetDeviceStatus{
    pub revision:u64,pub registry:String,pub height:u64,pub record:String,pub budget:u64,
    pub reconnect:Option<BlackChpokCabinetReconnect>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokCabinetReconnect{
    pub revision:u64,pub digest:String,pub target:u64,pub state:String,
}
pub fn blackchpok_device_hex(value:&str,width:usize)->bool{
    value.len()==width*2&&value.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
}
pub fn blackchpok_device_encode(bytes:&[u8])->String{
    const BLACKCHPOK_HEX:&[u8;16]=b"0123456789abcdef";
    let mut result=String::with_capacity(bytes.len()*2);
    for &b in bytes{result.push(BLACKCHPOK_HEX[(b>>4)as usize]as char);result.push(BLACKCHPOK_HEX[(b&15)as usize]as char);}
    result
}
pub fn blackchpok_device_decode(value:&str,width:usize)->io::Result<Vec<u8>>{
    if !blackchpok_device_hex(value,width){return Err(io::ErrorKind::InvalidData.into());}
    let nibble=|b:u8|if b.is_ascii_digit(){b-b'0'}else{b-b'a'+10};
    Ok(value.as_bytes().chunks_exact(2).map(|b|(nibble(b[0])<<4)|nibble(b[1])).collect())
}
fn blackchpok_device_number(value:&str)->Option<u64>{
    if value.is_empty()||value.len()>20||(value.len()>1&&value.starts_with('0'))||!value.bytes().all(|b|b.is_ascii_digit()){
        return None;
    }
    value.parse().ok()
}
impl BlackChpokCabinetDeviceStatus{
    pub fn blackchpok_parse(bytes:&[u8])->io::Result<Self>{
        let bad=||io::Error::from(io::ErrorKind::InvalidData);
        if bytes.len()>512{return Err(bad());}
        let line=std::str::from_utf8(bytes).map_err(|_|bad())?.strip_suffix('\n').ok_or_else(bad)?;
        let mut lines=line.split('\n');
        let fields:Vec<_>=lines.next().ok_or_else(bad)?.split(' ').collect();
        let ["BLACKCHPOK_DEVICE_STATUS_V1",revision,registry,height,record,budget]=fields.as_slice()else{return Err(bad());};
        let revision=blackchpok_device_number(revision).ok_or_else(bad)?;
        let height=blackchpok_device_number(height).ok_or_else(bad)?;
        let budget=blackchpok_device_number(budget).ok_or_else(bad)?;
        if !(1..=2).contains(&revision)||height>4096||budget==0
            ||![*registry,*record].iter().all(|v|blackchpok_device_hex(v,48)&&v.bytes().any(|b|b!=b'0')){
            return Err(bad());
        }
        let reconnect=if let Some(line)=lines.next(){
            let fields:Vec<_>=line.split(' ').collect();
            let ["BLACKCHPOK_RECONNECT_STATUS_V1",rev,digest,target,state]=fields.as_slice()else{return Err(bad());};
            let rev=blackchpok_device_number(rev).ok_or_else(bad)?;
            let target=blackchpok_device_number(target).ok_or_else(bad)?;
            if !blackchpok_device_hex(digest,48)||!digest.bytes().any(|b|b!=b'0')||target==0||target>4096
                ||!matches!((rev,*state),(2,"revoked")|(1,"ready"|"waiting"|"copied"|"complete"|"disabled"))
                ||(*state=="complete"&&height!=target)||(*state=="copied"&&height>=target){return Err(bad());}
            Some(BlackChpokCabinetReconnect{revision:rev,digest:(*digest).into(),target,state:(*state).into()})
        }else{None};
        if lines.next().is_some(){return Err(bad());}
        Ok(Self{revision,registry:(*registry).into(),height,record:(*record).into(),budget,reconnect})
    }
    pub fn blackchpok_revoked_from(&self,prior:&Self)->bool{
        prior.revision==1&&self.revision==2&&self.registry!=prior.registry
            &&self.height==prior.height&&self.record==prior.record&&self.budget==prior.budget
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceSetupReceipt{
    pub pin:String,pub status:BlackChpokCabinetDeviceStatus,
}
impl BlackChpokDeviceSetupReceipt{
    pub fn blackchpok_parse(bytes:&[u8],budget:u64)->io::Result<Self>{
        let bad=||io::Error::from(io::ErrorKind::InvalidData);
        if bytes.len()>512{return Err(bad());}
        let text=std::str::from_utf8(bytes).map_err(|_|bad())?;
        let (header,body)=text.split_once('\n').ok_or_else(bad)?;
        let pin=header.strip_prefix("BLACKCHPOK_DEVICE_PROFILE_V1 ").ok_or_else(bad)?;
        if !blackchpok_device_hex(pin,48)||!pin.bytes().any(|b|b!=b'0'){return Err(bad());}
        let status=BlackChpokCabinetDeviceStatus::blackchpok_parse(body.as_bytes())?;
        if status.revision!=1||status.height!=0||status.budget!=budget||status.reconnect.is_some(){
            return Err(bad());
        }
        Ok(Self{pin:pin.into(),status})
    }
}
/// The predecessor must be exactly the displayed status transitioned to
/// terminal revocation, or the same terminal status for receipt recovery.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceRotationReceipt{
    pub predecessor:BlackChpokCabinetDeviceStatus,pub successor:BlackChpokDeviceSetupReceipt,
}
impl BlackChpokDeviceRotationReceipt{
    pub fn blackchpok_parse(bytes:&[u8],prior:&BlackChpokCabinetDeviceStatus,recover:bool)->io::Result<Self>{
        let bad=||io::Error::from(io::ErrorKind::InvalidData);
        if bytes.len()>768{return Err(bad());}
        let text=std::str::from_utf8(bytes).map_err(|_|bad())?;
        let (head,body)=text.split_once('\n').ok_or_else(bad)?;
        let fields:Vec<_>=head.split(' ').collect();
        let ["BLACKCHPOK_DEVICE_ROTATION_V1","2",registry,height,record]=fields.as_slice()else{return Err(bad());};
        if !blackchpok_device_hex(registry,48)||!registry.bytes().any(|b|b!=b'0')
            ||*record!=prior.record||blackchpok_device_number(height)!=Some(prior.height)
            ||if recover{prior.revision!=2||*registry!=prior.registry}else{prior.revision!=1||*registry==prior.registry}{
            return Err(bad());
        }
        let successor=BlackChpokDeviceSetupReceipt::blackchpok_parse(body.as_bytes(),prior.budget)?;
        if successor.status.registry==*registry||successor.status.registry==prior.registry{return Err(bad());}
        let mut predecessor=prior.clone();predecessor.revision=2;predecessor.registry=(*registry).into();predecessor.reconnect=None;
        Ok(Self{predecessor,successor})
    }
}
pub fn blackchpok_cabinet_read_challenge(input:&mut impl Read)->io::Result<Vec<u8>>{
    let mut domain=[0u8;BLACKCHPOK_DEVICE_IPC_DOMAIN.len()];input.read_exact(&mut domain)?;
    let mut header=[0u8;5];input.read_exact(&mut header)?;
    let len=u32::from_be_bytes(header[1..].try_into().map_err(|_|io::ErrorKind::InvalidData)?)as usize;
    if domain!=BLACKCHPOK_DEVICE_IPC_DOMAIN||header[0]!=1||len==0||len>BLACKCHPOK_DEVICE_FRAME_MAX{
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes=vec![0u8;len];input.read_exact(&mut bytes)?;Ok(bytes)
}
/// Independently check that the request is revoke, with exactly the
/// displayed retained policy/progress, nonzero scope/nonce, no path or
/// native volume. Signature verification stays in the native service.
pub fn blackchpok_cabinet_revoke_challenge(bytes:&[u8],prior:&BlackChpokCabinetDeviceStatus)->io::Result<()>{
    let domain=b"BLACKCHPOK:DEVICE:SERVICE:v1\0";
    let rest=bytes.strip_prefix(domain).ok_or(io::ErrorKind::InvalidData)?;
    if rest.len()!=214||prior.revision!=1{return Err(io::ErrorKind::InvalidData.into());}
    if rest[..48]==[0;48]||rest[48..96]==[0;48]||rest[96..104]!=prior.revision.to_be_bytes()
        ||rest[104..152]!=blackchpok_device_decode(&prior.registry,48)?
        ||rest[152..160]!=prior.height.to_be_bytes()||rest[160..208]!=blackchpok_device_decode(&prior.record,48)?
        ||rest[208..]!=[3,0,0,0,0,0]{return Err(io::ErrorKind::InvalidData.into());}
    Ok(())
}
pub fn blackchpok_cabinet_write_signature(output:&mut impl Write,signature:&[u8])->io::Result<()>{
    if signature.len()!=BLACKCHPOK_DEVICE_SIGNATURE_BYTES{return Err(io::ErrorKind::InvalidData.into());}
    output.write_all(BLACKCHPOK_DEVICE_IPC_DOMAIN)?;
    output.write_all(&[2])?;output.write_all(&(signature.len()as u32).to_be_bytes())?;
    output.write_all(signature)?;output.flush()
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_rotation_receipt_is_exact(){
        let prior=BlackChpokCabinetDeviceStatus::blackchpok_parse(format!(
            "BLACKCHPOK_DEVICE_STATUS_V1 1 {} 2 {} 1024\n","11".repeat(48),"22".repeat(48)).as_bytes()).unwrap();
        let bytes=format!("BLACKCHPOK_DEVICE_ROTATION_V1 2 {} 2 {}\nBLACKCHPOK_DEVICE_PROFILE_V1 {}\nBLACKCHPOK_DEVICE_STATUS_V1 1 {} 0 {} 1024\n",
            "33".repeat(48),"22".repeat(48),"44".repeat(48),"55".repeat(48),"66".repeat(48));
        let receipt=BlackChpokDeviceRotationReceipt::blackchpok_parse(bytes.as_bytes(),&prior,false).unwrap();
        assert!(BlackChpokDeviceRotationReceipt::blackchpok_parse(bytes.as_bytes(),&receipt.predecessor,true).is_ok());
        assert!(BlackChpokDeviceRotationReceipt::blackchpok_parse(bytes.as_bytes(),&prior,true).is_err());
        assert!(BlackChpokDeviceRotationReceipt::blackchpok_parse(bytes.replace(&"22".repeat(48),&"77".repeat(48)).as_bytes(),&prior,false).is_err());
        assert!(BlackChpokDeviceRotationReceipt::blackchpok_parse(format!("{bytes}extra\n").as_bytes(),&prior,false).is_err());
    }
    #[test]
    fn blackchpok_setup_receipt_is_exact(){
        let body=format!("BLACKCHPOK_DEVICE_STATUS_V1 1 {} 0 {} 1024\n","11".repeat(48),"22".repeat(48));
        let bytes=format!("BLACKCHPOK_DEVICE_PROFILE_V1 {}\n{body}","33".repeat(48));
        assert!(BlackChpokDeviceSetupReceipt::blackchpok_parse(bytes.as_bytes(),1024).is_ok());
        assert!(BlackChpokDeviceSetupReceipt::blackchpok_parse(bytes.as_bytes(),1025).is_err());
        assert!(BlackChpokDeviceSetupReceipt::blackchpok_parse(bytes.replace(" 0 "," 1 ").as_bytes(),1024).is_err());
        assert!(BlackChpokDeviceSetupReceipt::blackchpok_parse(format!("{bytes}extra\n").as_bytes(),1024).is_err());
    }
    #[test]
    fn blackchpok_status_and_revoke_are_exact(){
        let line=format!("BLACKCHPOK_DEVICE_STATUS_V1 1 {} 2 {} 100\n","11".repeat(48),"22".repeat(48));
        let prior=BlackChpokCabinetDeviceStatus::blackchpok_parse(line.as_bytes()).unwrap();
        assert!(BlackChpokCabinetDeviceStatus::blackchpok_parse(line.replace(" 1 "," 01 ").as_bytes()).is_err());
        let mut challenge=b"BLACKCHPOK:DEVICE:SERVICE:v1\0".to_vec();
        challenge.extend_from_slice(&[1;48]);challenge.extend_from_slice(&[2;48]);
        challenge.extend_from_slice(&1u64.to_be_bytes());challenge.extend_from_slice(&[0x11;48]);
        challenge.extend_from_slice(&2u64.to_be_bytes());challenge.extend_from_slice(&[0x22;48]);
        challenge.extend_from_slice(&[3,0,0,0,0,0]);
        assert!(blackchpok_cabinet_revoke_challenge(&challenge,&prior).is_ok());
        let end=challenge.len();challenge[end-6]=4;
        assert!(blackchpok_cabinet_revoke_challenge(&challenge,&prior).is_err());
    }
}
