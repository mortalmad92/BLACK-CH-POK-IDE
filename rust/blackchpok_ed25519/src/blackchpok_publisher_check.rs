//! Offline acceptance candidate only. No publication command.
#![forbid(unsafe_code)]

fn blackchpok_public_hex(value:&str)->bool{
    value.len()==64&&value.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))
}
fn blackchpok_parse_args(args:&[String])->Option<(&str,&str)>{
    match args{
        [mode,network,genesis] if mode=="--check-local"&&blackchpok_public_hex(network)&&blackchpok_public_hex(genesis)=>
            Some((network,genesis)),
        _=>None,
    }
}
fn blackchpok_run(args:&[String])->u8{
    let Some((network,genesis))=blackchpok_parse_args(args) else{
        eprintln!("Usage: blackchpok_publisher_check --check-local NETWORK_ID GENESIS_HASH");
        return 2;
    };
    #[cfg(windows)]{
        use blackchpok_ed25519_candidate::blackchpok_check_local_verified_publisher_history_candidate;
        match blackchpok_check_local_verified_publisher_history_candidate(network,genesis){
            Ok(counts)=>{
                println!(r#"{{"status":"HISTORICAL_REVIEW_VERIFIED","block_count":{},"public_window_blocks":{},"public_window_money_legs":{},"publication_authorized":false,"activation_authorized":false}}"#,
                    counts.block_count,counts.public_window_blocks,counts.public_window_money_legs);
                0
            }
            Err(_)=>{
                println!(r#"{{"status":"HISTORICAL_REVIEW_UNAVAILABLE","publication_authorized":false,"activation_authorized":false}}"#);
                1
            }
        }
    }
    #[cfg(not(windows))]{
        let _=(network,genesis);
        println!(r#"{{"status":"NATIVE_STORE_UNSUPPORTED","publication_authorized":false,"activation_authorized":false}}"#);
        1
    }
}
fn main()->std::process::ExitCode{
    // Refuse non-Unicode arguments without echoing attacker-supplied content.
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
    fn blackchpok_accepts_only_exact_public_check_arguments(){
        let valid=vec!["--check-local".into(),"a".repeat(64),"b".repeat(64)];
        assert_eq!(blackchpok_parse_args(&valid),Some((valid[1].as_str(),valid[2].as_str())));
        for bad in [
            vec![],
            vec!["--publish".into(),valid[1].clone(),valid[2].clone()],
            vec![valid[0].clone(),"A".repeat(64),valid[2].clone()],
            vec![valid[0].clone(),valid[1].clone(),"x".repeat(64)],
            vec![valid[0].clone(),valid[1].clone(),valid[2].clone(),"--token".into()],
        ]{
            assert!(blackchpok_parse_args(&bad).is_none());
            assert_eq!(blackchpok_run(&bad),2);
        }
    }
    #[cfg(not(windows))]
    #[test]
    fn blackchpok_unsupported_store_never_reports_success(){
        assert_eq!(blackchpok_run(&["--check-local".into(),"a".repeat(64),"b".repeat(64)]),1);
    }
}
