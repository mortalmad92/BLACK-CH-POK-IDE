//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Rustls ML-DSA identity backed by the native OS device-key vault.
//! Private seeds are never exported to the TLS stack; each handshake
//! signature is requested through the existing leased vault boundary.
#![forbid(unsafe_code)]

use std::{fmt,path::{Path,PathBuf},sync::Arc};
use aws_lc_rs::digest::{digest,SHA384};
use rustls::{
    pki_types::{alg_id,CertificateDer,SubjectPublicKeyInfoDer},
    sign::{public_key_to_spki,CertifiedKey,Signer,SigningKey},
    Error,SignatureAlgorithm,SignatureScheme,
};
use crate::{
    BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_storage_lease::{
        blackchpok_device_key_vault::blackchpok_recover_device_key,
        blackchpok_sign_tls_message,
    },
};

struct BlackChpokVaultSigningKey{
    root:PathBuf,
    public:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    spki:Vec<u8>,
}
impl fmt::Debug for BlackChpokVaultSigningKey{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
        f.debug_struct("BlackChpokVaultSigningKey").finish_non_exhaustive()
    }
}
struct BlackChpokVaultSigner{
    root:PathBuf,
    public:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}
impl fmt::Debug for BlackChpokVaultSigner{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
        f.debug_struct("BlackChpokVaultSigner").finish_non_exhaustive()
    }
}
impl SigningKey for BlackChpokVaultSigningKey{
    fn choose_scheme(&self,offered:&[SignatureScheme])->Option<Box<dyn Signer>>{
        offered.contains(&SignatureScheme::ML_DSA_65).then(||Box::new(BlackChpokVaultSigner{
            root:self.root.clone(),public:self.public,
        }) as Box<dyn Signer>)
    }
    fn algorithm(&self)->SignatureAlgorithm{
        // ML-DSA is TLS 1.3 only; Rustls' own PQ signer uses the same
        // reserved TLS 1.2 algorithm identifier.
        SignatureAlgorithm::Unknown(255)
    }
    fn public_key(&self)->Option<SubjectPublicKeyInfoDer<'_>>{
        Some(SubjectPublicKeyInfoDer::from(self.spki.as_slice()))
    }
}
impl Signer for BlackChpokVaultSigner{
    fn sign(&self,message:&[u8])->Result<Vec<u8>,Error>{
        if message.is_empty()||message.len()>8192{
            return Err(Error::General("BlackChpok vault signing input rejected".into()));
        }
        let signature=blackchpok_sign_tls_message(&self.root,&self.public,message)
            .map_err(|_|Error::General("BlackChpok OS key vault unavailable".into()))?;
        if signature.len()!=BLACKCHPOK_ML_DSA_SIGNATURE_BYTES{
            return Err(Error::General("BlackChpok ML-DSA signature width rejected".into()));
        }
        Ok(signature.to_vec())
    }
    fn scheme(&self)->SignatureScheme{SignatureScheme::ML_DSA_65}
}

/// A pinned, OS-vault-backed ML-DSA-65 identity. The trusted host must
/// provide explicit local consent. Opening never provisions or replaces
/// a missing key.
pub struct BlackChpokTlsIdentity{
    certified:Arc<CertifiedKey>,
    spki:Vec<u8>,
    pin:[u8;48],
    public:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}
impl fmt::Debug for BlackChpokTlsIdentity{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
        f.debug_struct("BlackChpokTlsIdentity").field("pin",&self.pin).finish_non_exhaustive()
    }
}
impl BlackChpokTlsIdentity{
    pub fn blackchpok_open(root:&Path,consent:bool)->std::io::Result<Self>{
        if !consent||!root.is_absolute(){return Err(std::io::ErrorKind::PermissionDenied.into());}
        let public:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]=blackchpok_recover_device_key(root,true)?;
        let spki=public_key_to_spki(&alg_id::ML_DSA_65,&public);
        let spki=spki.as_ref().to_vec();
        let signing:Arc<dyn SigningKey>=Arc::new(BlackChpokVaultSigningKey{
            root:root.to_path_buf(),public,spki:spki.clone(),
        });
        let certified=Arc::new(CertifiedKey::new(vec![CertificateDer::from(spki.clone())],signing));
        let pin=digest(&SHA384,&spki).as_ref().try_into().map_err(|_|std::io::ErrorKind::InvalidData)?;
        Ok(Self{certified,spki,pin,public})
    }
    pub fn blackchpok_certified_key(&self)->Arc<CertifiedKey>{self.certified.clone()}
    pub fn blackchpok_spki(&self)->&[u8]{&self.spki}
    pub fn blackchpok_pin(&self)->[u8;48]{self.pin}
    pub fn blackchpok_public_key(&self)->[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{self.public}
}

#[cfg(all(test,windows))]
mod blackchpok_tests{
    use super::*;
    use crate::blackchpok_storage_lease::blackchpok_device_key_vault::blackchpok_create_device_key;
    use crate::blackchpok_tls_channel::{blackchpok_client,blackchpok_server,BlackChpokHandshakeGate};
    use rustls::Connection;
    use std::{net::{Ipv4Addr,TcpListener,TcpStream},time::{Duration,Instant}};

    struct BlackChpokTempRoot(PathBuf);
    impl Drop for BlackChpokTempRoot{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
    fn blackchpok_root(label:&str)->BlackChpokTempRoot{
        let path=std::env::temp_dir().join(format!("blackchpok_tls_vault_{}_{}_{}",
            std::process::id(),label,std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&path).unwrap();BlackChpokTempRoot(path)
    }
    #[test]
    fn blackchpok_vault_backed_mldsa65_tls_handshake(){
        let a=blackchpok_root("a");let b=blackchpok_root("b");
        blackchpok_create_device_key(&a.0,true).unwrap();
        blackchpok_create_device_key(&b.0,true).unwrap();
        let client=BlackChpokTlsIdentity::blackchpok_open(&a.0,true).unwrap();
        let server=BlackChpokTlsIdentity::blackchpok_open(&b.0,true).unwrap();
        assert_ne!(client.blackchpok_pin(),server.blackchpok_pin());
        let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
        let client_io=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server_io,_)=listener.accept().unwrap();
        client_io.set_nonblocking(true).unwrap();server_io.set_nonblocking(true).unwrap();
        let mut client_gate=BlackChpokHandshakeGate::blackchpok_new(
            Connection::Client(blackchpok_client(Some(client.blackchpok_certified_key()),
                server.blackchpok_spki().to_vec(),false)),client_io,server.blackchpok_spki().to_vec()).unwrap();
        let mut server_gate=BlackChpokHandshakeGate::blackchpok_new(
            Connection::Server(blackchpok_server(server.blackchpok_certified_key(),
                client.blackchpok_spki().to_vec())),server_io,client.blackchpok_spki().to_vec()).unwrap();
        let deadline=Instant::now()+Duration::from_secs(10);
        loop{
            let client_ready=client_gate.blackchpok_step_ready(true,true).unwrap();
            let server_ready=server_gate.blackchpok_step_ready(true,true).unwrap();
            if client_ready&&server_ready{break;}
            assert!(Instant::now()<deadline,"vault-backed ML-DSA TLS handshake timeout");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (client_conn,_)=client_gate.blackchpok_take_authenticated().unwrap();
        let (server_conn,_)=server_gate.blackchpok_take_authenticated().unwrap();
        assert_eq!(client_conn.peer_certificates().unwrap()[0].as_ref(),server.blackchpok_spki());
        assert_eq!(server_conn.peer_certificates().unwrap()[0].as_ref(),client.blackchpok_spki());
    }
}
