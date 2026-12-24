//! Isolated native Publisher host candidate. Not a production IDE link.
#![forbid(unsafe_code)]

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackchpokAction<'a>{
    Setup{network:&'a str,genesis:&'a str},
    Sync{network:&'a str,genesis:&'a str},
}
fn blackchpok_public_hex(value:&str)->bool{
    value.len()==64&&value.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))
}
fn blackchpok_parse_args(args:&[String])->Option<BlackchpokAction<'_>>{
    let [mode,network,genesis,confirmation]=args else{return None};
    if !blackchpok_public_hex(network)||!blackchpok_public_hex(genesis){return None;}
    match (mode.as_str(),confirmation.as_str()){
        ("--setup","--confirm-enrollment")=>Some(BlackchpokAction::Setup{network,genesis}),
        ("--sync-once","--confirm-publication")=>Some(BlackchpokAction::Sync{network,genesis}),
        _=>None,
    }
}

#[cfg(windows)]
fn blackchpok_execute(action:BlackchpokAction<'_>)->u8{
    use blackchpok_ed25519_candidate::{
        blackchpok_setup_verified_native_publisher_candidate,
        blackchpok_run_local_verified_native_publisher_cycle_candidate,
    };
    use blackchpok_point_edit::blackchpok_chain_client::BlackchpokPublisherCycle as C;
    use blackchpok_point_edit::blackchpok_public_feed::BlackchpokPublicReply as R;
    match action{
        BlackchpokAction::Setup{network,genesis}=>{
            match blackchpok_setup_verified_native_publisher_candidate(network,genesis,true){
                Ok(public)=>{
                    println!(r#"{{"status":"PUBLISHER_CONFIG_READY","PUBLICATION_KEY":"{}","NETWORK_ID":"{}","activation_authorized":false}}"#,public,network);
                    0
                },
                Err(_)=>blackchpok_blocked(),
            }
        },
        BlackchpokAction::Sync{network,genesis}=>{
            // Do not accept secrets on the command line, print them,
            // persist them or forward them anywhere except the fixed
            // HTTPS PUT in the existing native adapter. A missing token
            // does not prevent safe pending GET reconciliation.
            let token=std::env::var("BLACKCHPOK_PUBLISH_TOKEN").ok();
            match blackchpok_run_local_verified_native_publisher_cycle_candidate(network,genesis,token.as_deref(),true){
                Ok(C::Reconciled(sequence))=>{
                    println!(r#"{{"status":"CACHE_READBACK_VERIFIED","sequence":{},"activation_authorized":false}}"#,sequence);
                    0
                },
                Ok(C::AwaitingReadback{sequence,reply})=>{
                    let code=match reply{
                        R::Accepted=>"ACKNOWLEDGED",R::Conflict=>"CONFLICT",
                        R::Unauthorized=>"UNAUTHORIZED",R::Unavailable=>"UNAVAILABLE",
                        R::Rejected=>"REJECTED",R::InvalidReply=>"INVALID_REPLY",
                    };
                    println!(r#"{{"status":"AWAITING_READBACK","sequence":{},"code":"{}","activation_authorized":false}}"#,sequence,code);
                    1
                },
                Ok(C::NeedsArchive)=>blackchpok_status("NEEDS_ARCHIVE"),
                Ok(C::NeedsToken)=>blackchpok_status("NEEDS_TOKEN"),
                Ok(C::ExpiredPending(_))=>blackchpok_status("EXPIRED_PENDING"),
                Ok(C::SequenceExhausted)=>blackchpok_status("SEQUENCE_EXHAUSTED"),
                Err(_)=>blackchpok_blocked(),
            }
        },
    }
}
#[cfg(windows)]
fn blackchpok_blocked()->u8{blackchpok_status("PUBLISHER_BLOCKED")}
fn blackchpok_status(code:&str)->u8{
    println!(r#"{{"status":"{}","activation_authorized":false}}"#,code);
    1
}
#[cfg(not(windows))]
fn blackchpok_execute(_:BlackchpokAction<'_>)->u8{blackchpok_status("NATIVE_STORE_UNSUPPORTED")}

fn blackchpok_run(args:&[String])->u8{
    let Some(action)=blackchpok_parse_args(args) else{
        eprintln!("Usage: blackchpok_publisher --setup NETWORK_ID GENESIS_HASH --confirm-enrollment | --sync-once NETWORK_ID GENESIS_HASH --confirm-publication");
        return 2;
    };
    blackchpok_execute(action)
}
fn main()->std::process::ExitCode{
    let args=std::env::args_os().skip(1).map(|s|s.into_string()).collect::<Result<Vec<_>,_>>();
    match args{
        Ok(args)=>std::process::ExitCode::from(blackchpok_run(&args)),
        Err(_)=>std::process::ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn blackchpok_explicit_setup_and_sync_only_accept_public_arguments(){
        let network="a".repeat(64);let genesis="b".repeat(64);
        let setup=vec!["--setup".into(),network.clone(),genesis.clone(),"--confirm-enrollment".into()];
        let sync=vec!["--sync-once".into(),network.clone(),genesis.clone(),"--confirm-publication".into()];
        assert_eq!(blackchpok_parse_args(&setup),Some(BlackchpokAction::Setup{network:&network,genesis:&genesis}));
        assert_eq!(blackchpok_parse_args(&sync),Some(BlackchpokAction::Sync{network:&network,genesis:&genesis}));
        for bad in [vec![],sync[..3].to_vec(),
            vec![setup[0].clone(),network.clone(),genesis.clone(),sync[3].clone()],
            vec![sync[0].clone(),network.clone(),genesis.clone(),setup[3].clone()],
            vec![sync[0].clone(),"A".repeat(64),genesis.clone(),sync[3].clone()],
            vec![sync[0].clone(),network.clone(),"x".repeat(64),sync[3].clone()],
            vec![sync[0].clone(),network.clone(),genesis.clone(),sync[3].clone(),"--token".into()],
            vec!["--loop".into(),network.clone(),genesis.clone(),sync[3].clone()]]{
            assert!(blackchpok_parse_args(&bad).is_none());assert_eq!(blackchpok_run(&bad),2);
        }
    }
    #[cfg(not(windows))]
    #[test]
    fn blackchpok_unsupported_os_refuses_both_operations(){
        let network="a".repeat(64);let genesis="b".repeat(64);
        assert_eq!(blackchpok_execute(BlackchpokAction::Setup{network:&network,genesis:&genesis}),1);
        assert_eq!(blackchpok_execute(BlackchpokAction::Sync{network:&network,genesis:&genesis}),1);
    }
}
