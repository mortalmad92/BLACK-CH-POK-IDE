//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PUBLIC-MEDIA; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded, create-only public archive files on selected portable media.
//! INVARIANT: no private storage policy relaxation, credentials or overwrites.
//! BOUNDARY: selected dedicated local mount directory and separate trusted registry;
//! not a hostile filesystem sandbox, volume identity, filesystem quota or OS eject.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::{fs::{self,File,Metadata,OpenOptions},io::{Read,Write},path::{Path,PathBuf}};
use super::{blackchpok_link,blackchpok_same_file,blackchpok_candidate_count,BLACKCHPOK_LEASE_NAME};
use super::blackchpok_device_manager::BlackChpokDeviceError as E;
use blackchpok_chain_core::blackchpok_checkpoint_store::BlackChpokCheckpointSync;
use crate::blackchpok_public_archive::BLACKCHPOK_PUBLIC_MAX_BYTES;

/// Public-only adapter. Unlike the private checkpoint store it does not
/// demand Unix mode 0700/0600: FAT-style mounts may synthesize permissions.
/// Never use for wallet, signer, registry, private metadata or live ledger.
pub(super) struct BlackChpokPublicMedia{root:PathBuf,identity:Metadata}

fn blackchpok_public_regular(info:&Metadata)->Result<(),E>{
    if !info.is_file()||blackchpok_link(info){return Err(E::Layout);}
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink()!=1{return Err(E::Layout);}
    }
    Ok(())
}
fn blackchpok_public_options(write:bool)->OpenOptions{
    let mut options=OpenOptions::new();
    options.read(true).write(write);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).custom_flags(0x00200000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
impl BlackChpokPublicMedia{
    pub(super) fn blackchpok_open(root:&Path)->Result<Self,E>{
        if !cfg!(any(windows,target_os="linux",target_os="macos"))||!root.is_absolute(){
            return Err(E::Scope);
        }
        let before=fs::symlink_metadata(root).map_err(|e|E::Io(e.kind()))?;
        if !before.is_dir()||blackchpok_link(&before){return Err(E::Layout);}
        let root=root.canonicalize().map_err(|e|E::Io(e.kind()))?;
        let identity=fs::symlink_metadata(&root).map_err(|e|E::Io(e.kind()))?;
        if !identity.is_dir()||blackchpok_link(&identity){return Err(E::Layout);}
        blackchpok_same_file(&before,&identity).map_err(|_|E::Scope)?;
        Ok(Self{root,identity})
    }
    pub(super) fn blackchpok_root(&self)->&Path{&self.root}
    pub(super) fn blackchpok_check(&self)->Result<(),E>{
        let info=fs::symlink_metadata(&self.root).map_err(|e|E::Io(e.kind()))?;
        if !info.is_dir()||blackchpok_link(&info)
            ||self.root.canonicalize().map_err(|e|E::Io(e.kind()))?!=self.root{return Err(E::Scope);}
        blackchpok_same_file(&self.identity,&info).map_err(|_|E::Scope)
    }
    pub(super) fn blackchpok_count(&self,maximum:u64)->Result<u64,E>{
        self.blackchpok_check()?;
        // A public portable root is not a private live-storage root.
        match fs::symlink_metadata(self.root.join(BLACKCHPOK_LEASE_NAME)){
            Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},
            Err(error)=>return Err(E::Io(error.kind())),
            Ok(_)=>return Err(E::Conflict),
        }
        blackchpok_candidate_count(&self.root,maximum).map_err(E::Directory)
    }
    fn blackchpok_path(&self,revision:u64)->Result<PathBuf,E>{
        self.blackchpok_check()?;
        if revision==0{return Err(E::Layout);}
        Ok(self.root.join(format!("blackchpok_review_{revision:016x}.bin")))
    }
    pub(super) fn blackchpok_size(&self,revision:u64,maximum:usize)->Result<u64,E>{
        let info=fs::symlink_metadata(self.blackchpok_path(revision)?).map_err(|e|E::Io(e.kind()))?;
        blackchpok_public_regular(&info)?;
        if info.len()==0||info.len()>maximum as u64{return Err(E::Layout);}
        Ok(info.len())
    }
    fn blackchpok_read_handle(&self,revision:u64,maximum:usize,write:bool)->Result<(File,Vec<u8>),E>{
        if maximum==0||maximum>BLACKCHPOK_PUBLIC_MAX_BYTES{return Err(E::Budget);}
        let path=self.blackchpok_path(revision)?;
        let before=fs::symlink_metadata(&path).map_err(|e|E::Io(e.kind()))?;
        blackchpok_public_regular(&before)?;
        if before.len()==0||before.len()>maximum as u64{return Err(E::Layout);}
        let mut file=blackchpok_public_options(write).open(&path).map_err(|e|E::Io(e.kind()))?;
        let actual=file.metadata().map_err(|e|E::Io(e.kind()))?;
        blackchpok_public_regular(&actual)?;
        blackchpok_same_file(&before,&actual).map_err(|_|E::Scope)?;
        if before.len()!=actual.len(){return Err(E::Conflict);}
        let len=usize::try_from(actual.len()).map_err(|_|E::Budget)?;
        let mut bytes=Vec::new();
        bytes.try_reserve_exact(len).map_err(|_|E::Budget)?;
        bytes.resize(len,0);
        file.read_exact(&mut bytes).map_err(|e|E::Io(e.kind()))?;
        let mut extra=[0;1];
        if file.read(&mut extra).map_err(|e|E::Io(e.kind()))?!=0{return Err(E::Conflict);}
        let after=fs::symlink_metadata(&path).map_err(|e|E::Io(e.kind()))?;
        blackchpok_public_regular(&after)?;
        blackchpok_same_file(&actual,&after).map_err(|_|E::Scope)?;
        if after.len()!=actual.len(){return Err(E::Conflict);}
        self.blackchpok_check()?;
        Ok((file,bytes))
    }
    pub(super) fn blackchpok_read(&self,revision:u64,maximum:usize)->Result<Vec<u8>,E>{
        Ok(self.blackchpok_read_handle(revision,maximum,false)?.1)
    }
    pub(super) fn blackchpok_write(&self,revision:u64,bytes:&[u8])->Result<BlackChpokCheckpointSync,E>{
        if bytes.is_empty()||bytes.len()>BLACKCHPOK_PUBLIC_MAX_BYTES{return Err(E::Budget);}
        let path=self.blackchpok_path(revision)?;
        let mut file=blackchpok_public_options(true).create_new(true).open(&path).map_err(|e|E::Io(e.kind()))?;
        file.write_all(bytes).map_err(|e|E::Io(e.kind()))?;
        file.sync_all().map_err(|e|E::Io(e.kind()))?;
        drop(file);
        // Exact readback through a new checked handle. Never overwrite
        // uncertain/torn data; preserve prior accepted records.
        self.blackchpok_resync(revision,bytes)
    }
    /// Re-sync only an exact existing candidate. No repair by overwrite.
    pub(super) fn blackchpok_resync(&self,revision:u64,bytes:&[u8])->Result<BlackChpokCheckpointSync,E>{
        if bytes.is_empty()||bytes.len()>BLACKCHPOK_PUBLIC_MAX_BYTES{return Err(E::Budget);}
        let (file,read)=self.blackchpok_read_handle(revision,bytes.len(),true)?;
        if read!=bytes{return Err(E::Conflict);}
        file.sync_all().map_err(|e|E::Io(e.kind()))?;
        drop(file);
        self.blackchpok_check()?;
        #[cfg(unix)]
        {
            File::open(&self.root).and_then(|dir|dir.sync_all()).map_err(|e|E::Io(e.kind()))?;
            self.blackchpok_check()?;
            Ok(BlackChpokCheckpointSync::FileAndDirectorySynced)
        }
        #[cfg(not(unix))]
        {
            Ok(BlackChpokCheckpointSync::FileSyncedOnly)
        }
    }
}
