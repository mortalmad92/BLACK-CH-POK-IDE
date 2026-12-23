//! Offline candidate projection of the exact legacy CHPOK block format.
//! Structural integrity and exact accounting are NOT signature/consensus audit.
//! No disk access, credentials, signing, network I/O or publication authority.
use crate::blackchpok_migration::{decode_json,Json};
use crate::blackchpok_verification_compiler::blackchpok_sha256;
use crate::blackchpok_local_model::blackchpok_quote as q;
use std::collections::{BTreeMap,BTreeSet,VecDeque};

const BLACKCHPOK_SAFE_INTEGER:u64=9_007_199_254_740_991;
const BLACKCHPOK_MAX_MICRO:u128=21_000_000_000_000;
const BLACKCHPOK_TREASURY:&str="chpok1owner044705e7ad01b86cbf6bd656e0e2379f";
const BLACKCHPOK_SIMULATION_ADDRESSES:[&str;6]=[
    "chpok160b4ab3f46174ec8cdef4c790620d8e9667359",
    "chpok1b788b659e643e1a6556cc76926ec24b0fea662",
    "chpok12e6bdbcc81bb81ddc98c0c65403b98c2288670",
    "chpok1b60d9730255721f7c15fb5efccc7a94d332cbc",
    "chpok1c046c19598708745f5e17d9b64f37c5ecba437",
    "chpok1f356f04a217a9c0dacdb08e0c60eccc7d55e33",
];
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokPublicFeedError{InvalidPin,InvalidArchive,UnsupportedAmount,InvalidClock,InvalidAccounting}
type BlackchpokResult<T>=Result<T,BlackchpokPublicFeedError>;

fn blackchpok_hex(s:&str,n:usize)->bool{
    s.len()==n&&s.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}
fn blackchpok_public_address(s:&str)->bool{
    (s==BLACKCHPOK_TREASURY||s.strip_prefix("chpok1").is_some_and(|x|blackchpok_hex(x,38)))
        &&!BLACKCHPOK_SIMULATION_ADDRESSES.contains(&s)
}
fn blackchpok_number<'a>(row:&'a Json,name:&str)->BlackchpokResult<&'a str>{
    match row.field(name){
        Some(Json::Number(s))=>Ok(s),
        _=>Err(BlackchpokPublicFeedError::InvalidArchive),
    }
}
fn blackchpok_text<'a>(row:&'a Json,name:&str)->BlackchpokResult<&'a str>{
    row.field(name).and_then(Json::text).ok_or(BlackchpokPublicFeedError::InvalidArchive)
}
fn blackchpok_uint(row:&Json,name:&str)->BlackchpokResult<u64>{
    blackchpok_number(row,name)?.parse().map_err(|_|BlackchpokPublicFeedError::InvalidArchive)
}
fn blackchpok_finite(s:&str)->BlackchpokResult<f64>{
    let value:f64=s.parse().map_err(|_|BlackchpokPublicFeedError::InvalidArchive)?;
    if !value.is_finite()||value<0.0{return Err(BlackchpokPublicFeedError::InvalidArchive);}
    Ok(value)
}

// Python ledger_migration._units: exact six decimal accounting, no rounding.
// Accept exponent notation (including canonical Python 1e-06), but bound
// intermediate digits and powers before arithmetic.
fn blackchpok_micro(raw:&str)->BlackchpokResult<u128>{
    use BlackchpokPublicFeedError::UnsupportedAmount as E;
    if raw.len()>64||raw.starts_with('-'){return Err(E);}
    let mut parts=raw.split(['e','E']);
    let mantissa=parts.next().ok_or(E)?;
    let exponent=match parts.next(){Some(x)=>x.parse::<i32>().map_err(|_|E)?,None=>0};
    if parts.next().is_some()||!(-32..=32).contains(&exponent){return Err(E);}
    let mut digits=0u128;let mut frac=0i32;let mut dot=false;let mut count=0;
    for b in mantissa.bytes(){
        if b==b'.'&&!dot{dot=true;continue;}
        if !b.is_ascii_digit(){return Err(E);}
        count+=1;
        digits=digits.checked_mul(10).and_then(|x|x.checked_add(u128::from(b-b'0'))).ok_or(E)?;
        if dot{frac+=1;}
    }
    if count==0{return Err(E);}
    if digits==0{return Ok(0);}
    let power=6+exponent-frac;
    let result=if power>=0{
        digits.checked_mul(10u128.checked_pow(power as u32).ok_or(E)?).ok_or(E)?
    }else{
        let divisor=10u128.checked_pow((-power) as u32).ok_or(E)?;
        if digits%divisor!=0{return Err(E);}
        digits/divisor
    };
    if result>BLACKCHPOK_MAX_MICRO{return Err(E);}
    Ok(result)
}

// Exact historical accounting from ledger_migration._reconstruct_historical_state.
// These balances never leave the offline projection. Conservation establishes
// arithmetic consistency only, not signature validity or state authorization.
#[derive(Default)]
struct BlackchpokHistoricalAccounting<'a>{
    balances:BTreeMap<&'a str,u128>,
    minted:u128,
    burned:u128,
}
impl<'a> BlackchpokHistoricalAccounting<'a>{
    fn blackchpok_credit(&mut self,address:&'a str,amount:u128)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError::InvalidAccounting as E;
        if amount!=0{
            let balance=self.balances.entry(address).or_default();
            *balance=balance.checked_add(amount).ok_or(E)?;
        }
        Ok(())
    }
    fn blackchpok_apply(&mut self,sender:&'a str,recipient:&'a str,
        amount:u128,fee:u128,burn:u128)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError::InvalidAccounting as E;
        let gross=amount.checked_add(fee).and_then(|v|v.checked_add(burn)).ok_or(E)?;
        if matches!(sender,"GENESIS"|"OWNER_MINT"|"COINBASE_POI"){
            self.minted=self.minted.checked_add(gross).filter(|v|*v<=BLACKCHPOK_MAX_MICRO).ok_or(E)?;
        }else{
            if sender==recipient{return Err(E);}
            if gross!=0{
                let balance=self.balances.get_mut(sender).ok_or(E)?;
                *balance=balance.checked_sub(gross).ok_or(E)?;
            }
        }
        self.blackchpok_credit(recipient,amount)?;
        self.blackchpok_credit(BLACKCHPOK_TREASURY,fee)?;
        self.burned=self.burned.checked_add(burn).ok_or(E)?;
        Ok(())
    }
    fn blackchpok_conservation(&self)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError::InvalidAccounting as E;
        let circulating=self.minted.checked_sub(self.burned).ok_or(E)?;
        let balances=self.balances.values().try_fold(0u128,|sum,value|sum.checked_add(*value)).ok_or(E)?;
        if circulating!=balances{return Err(E);}
        Ok(())
    }
}

struct BlackchpokPublicBlock{
    height:u64,hash:String,parent:Option<String>,timestamp_ms:u64,transactions:Vec<String>,
}
impl BlackchpokPublicBlock{
    fn blackchpok_json(&self)->String{
        format!(r#"{{"height":{},"hash":{},"parent":{},"timestamp_ms":{},"money_count":{}}}"#,
            self.height,q(&self.hash),self.parent.as_deref().map(q).unwrap_or_else(||"null".into()),
            self.timestamp_ms,self.transactions.len())
    }
    fn blackchpok_add_money(&mut self,sender:Option<&str>,recipient:&str,amount:u128,kind:&str,leg:&str){
        if amount==0{return;}
        // Stable, distinct identifiers for separate public accounting legs.
        let id=blackchpok_sha256(format!("BLACKCHPOK:PUBLIC-MONEY:v1:{}:{leg}",self.hash).as_bytes());
        self.transactions.push(format!(r#"{{"id":{},"height":{},"block_hash":{},"sender":{},"recipient":{},"amount_micro":{},"kind":{},"timestamp_ms":{}}}"#,
            q(&id),self.height,q(&self.hash),sender.map(q).unwrap_or_else(||"null".into()),
            q(recipient),q(&amount.to_string()),q(kind),self.timestamp_ms));
    }
}

/// Exact wire-format bytes for OFFLINE review only. Not signed, not an
/// independently audited feed, not acceptable for publication or payment.
/// The publication signer must independently establish strict audit,
/// trusted native receipt, public-field approval and current network pin.
pub struct BlackchpokUnsignedHistoricalCandidate(Vec<u8>);
impl BlackchpokUnsignedHistoricalCandidate{
    pub fn blackchpok_bytes_for_review(&self)->&[u8]{&self.0}
}

/// Project a digest-pinned historical archive into the existing website
/// schema. The supplied digest is a binding, NOT proof of trusted origin.
/// The existing shared JSON parser limits this candidate to 4 MiB/262144
/// nodes; larger archives fail closed until streaming audit parity exists.
/// Never call with an unapproved real archive. No signature or HTTP here.
pub fn blackchpok_prepare_historical_feed_candidate(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    use BlackchpokPublicFeedError as E;
    if ![expected_archive,expected_genesis,network].iter().all(|x|blackchpok_hex(x,64))
        ||raw.is_empty()||raw.len()>4*1024*1024||blackchpok_sha256(raw)!=expected_archive{
        return Err(E::InvalidPin);
    }
    if sequence==0||sequence>BLACKCHPOK_SAFE_INTEGER||expires_ms>BLACKCHPOK_SAFE_INTEGER
        ||expires_ms<=issued_ms||expires_ms-issued_ms>90_000{
        return Err(E::InvalidClock);
    }
    let doc=decode_json(raw).map_err(|_|E::InvalidArchive)?;
    let rows=doc.rows().filter(|v|!v.is_empty()).ok_or(E::InvalidArchive)?;
    let mut seen=BTreeSet::new();
    let mut seen_signatures=BTreeSet::new();
    let mut accounting=BlackchpokHistoricalAccounting::default();
    let mut last="0".repeat(64);
    let mut window=VecDeque::with_capacity(100);
    for (index,row) in rows.iter().enumerate(){
        let Json::Object(fields)=row else{return Err(E::InvalidArchive)};
        if fields.len()!=11{return Err(E::InvalidArchive);}
        let height=blackchpok_uint(row,"index")?;
        let tokens=blackchpok_uint(row,"tokens_computed")?;
        let timestamp=blackchpok_finite(blackchpok_number(row,"timestamp")?)?;
        let ms=timestamp*1000.0;
        if !ms.is_finite()||ms>BLACKCHPOK_SAFE_INTEGER as f64||ms>issued_ms.saturating_add(5000) as f64{
            return Err(E::InvalidClock);
        }
        let parent=blackchpok_text(row,"prev_hash")?;
        let hash=blackchpok_text(row,"block_hash")?;
        let sender=blackchpok_text(row,"sender")?;
        let recipient=blackchpok_text(row,"recipient")?;
        let fp=blackchpok_text(row,"gpu_fingerprint")?;
        let sig=blackchpok_text(row,"signature")?;
        let amount_raw=blackchpok_number(row,"amount_chpok")?;
        let fee_raw=blackchpok_number(row,"fee_treasury")?;
        let burn_raw=blackchpok_number(row,"burned_chpok")?;
        let amount=blackchpok_micro(amount_raw)?;
        let fee=blackchpok_micro(fee_raw)?;
        let burn=blackchpok_micro(burn_raw)?;
        let gross=amount+fee+burn;
        if height!=index as u64||parent!=last||!blackchpok_hex(hash,64)||!seen.insert(hash)
            ||(!sig.is_empty()&&!seen_signatures.insert(sig))
            ||gross>BLACKCHPOK_MAX_MICRO||(sender=="GENESIS")!=(index==0){
            return Err(E::InvalidArchive);
        }
        // Exact legacy _compute_hash contract. Never export this preimage:
        // fingerprint/signature can contain historical private information.
        let digest=blackchpok_sha256(format!("{height}|{timestamp:.6}|{parent}|{sender}|{recipient}|{:.6}|{:.6}|{:.6}|{fp}|{tokens}|{sig}",
            blackchpok_finite(amount_raw)?,blackchpok_finite(fee_raw)?,blackchpok_finite(burn_raw)?).as_bytes());
        if digest!=hash{return Err(E::InvalidArchive);}
        if index==0&&(hash!=expected_genesis||recipient!=BLACKCHPOK_TREASURY
            ||!matches!(amount,0|1_000_000_000_000)||fee!=0||burn!=0){
            return Err(E::InvalidArchive);
        }
        let mut block=BlackchpokPublicBlock{
            height,hash:hash.into(),parent:if index==0{None}else{Some(parent.into())},
            timestamp_ms:ms.floor() as u64,transactions:Vec::new(),
        };
        if matches!(recipient,"CHPOK_GOVERNANCE"|"CHPOK_2FA_BIND"|"CHPOK_GLOBAL_CHAT"){
            // Never identify a chat author or publish its fee as a linked
            // transaction. Control blocks retain only public block metadata.
            if !blackchpok_public_address(sender)||amount!=0
                ||(recipient!="CHPOK_GLOBAL_CHAT"&&(fee!=0||burn!=0||tokens!=0)){
                return Err(E::InvalidArchive);
            }
        }else{
            if !blackchpok_public_address(recipient){return Err(E::InvalidArchive);}
            match sender{
                "GENESIS"|"OWNER_MINT"|"COINBASE_POI"=>{
                    let kind=if sender=="COINBASE_POI"{"reward"}else{"issuance"};
                    block.blackchpok_add_money(None,recipient,amount,kind,"amount");
                    block.blackchpok_add_money(None,BLACKCHPOK_TREASURY,fee,kind,"treasury-fee");
                },
                _ if blackchpok_public_address(sender)&&sender!=recipient=>{
                    block.blackchpok_add_money(Some(sender),recipient,amount,"transfer","amount");
                    block.blackchpok_add_money(Some(sender),BLACKCHPOK_TREASURY,fee,"fee","treasury-fee");
                },
                _=>return Err(E::InvalidArchive),
            }
        }
        // Apply every block, even private control/chat fees and blocks outside
        // the public 100-block window. Never infer a balance from visible legs.
        accounting.blackchpok_apply(sender,recipient,amount,fee,burn)?;
        last=hash.into();
        if window.len()==100{window.pop_front();}
        window.push_back(block);
    }
    accounting.blackchpok_conservation()?;
    let tip=window.back().ok_or(E::InvalidArchive)?;
    let blocks=window.iter().map(BlackchpokPublicBlock::blackchpok_json).collect::<Vec<_>>().join(",");
    let transactions=window.iter().flat_map(|b|b.transactions.iter().map(String::as_str)).collect::<Vec<_>>().join(",");
    // All aggregates remain unknown. Structural and arithmetic consistency
    // cannot assert verified supply, confirmed counts, TPS or node presence.
    let output=format!(r#"{{"schema":"blackchpok-public-snapshot-v1","network":{},"sequence":{sequence},"issued_ms":{issued_ms},"expires_ms":{expires_ms},"scope":"historical-audit","tip":{{"height":{},"hash":{}}},"participants":null,"metrics":{{"confirmed_money_transactions":null,"supply_micro":null,"tps_milli":null,"pending_money_transactions":null}},"blocks":[{blocks}],"transactions":[{transactions}]}}"#,
        q(network),tip.height,q(&tip.hash));
    if output.len()>384*1024{return Err(E::InvalidArchive);}
    Ok(BlackchpokUnsignedHistoricalCandidate(output.into_bytes()))
}

#[cfg(test)]
mod tests{
    use super::*;
    // Independent synthetic Python _compute_hash vectors. No valid
    // production signatures or real addresses/credentials in this fixture.
    const ARCHIVE:&[u8]=br#"[{"index":0,"timestamp":1700000000.125,"prev_hash":"0000000000000000000000000000000000000000000000000000000000000000","sender":"GENESIS","recipient":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","amount_chpok":1000000.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"GENESIS","tokens_computed":0,"signature":"synthetic-genesis","block_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3"},{"index":1,"timestamp":1700000001.125,"prev_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3","sender":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","recipient":"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","amount_chpok":1.25,"fee_treasury":0.1,"burned_chpok":0.0,"gpu_fingerprint":"private-canary-hardware","tokens_computed":0,"signature":"synthetic-transfer","block_hash":"0a4fc08dd8ee1093fea91c2609856057d575a54ca3bd9e301e88c2e79acd20ce"},{"index":2,"timestamp":1700000002.125,"prev_hash":"0a4fc08dd8ee1093fea91c2609856057d575a54ca3bd9e301e88c2e79acd20ce","sender":"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","recipient":"CHPOK_GLOBAL_CHAT","amount_chpok":0.0,"fee_treasury":1e-06,"burned_chpok":0.0,"gpu_fingerprint":"CHAT:private-canary-message","tokens_computed":0,"signature":"synthetic-chat","block_hash":"433c3d9a64b12549de0bdd0ee7ec35a3b1e522d582b8032a6feb8cde2734fe84"}]"#;
    const GENESIS:&str="4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3";
    const DIGEST:&str="7255bf33ab700b2541f59b1fc07e3db57fc5231ac923e7186bcf5fea9a50f856";
    fn blackchpok_project(raw:&[u8],pin:&str)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
        blackchpok_prepare_historical_feed_candidate(raw,pin,GENESIS,&"b".repeat(64),1,1_700_000_010_000,1_700_000_070_000)
    }
    #[test]
    fn blackchpok_public_projection_matches_python_and_excludes_private_fields(){
        let result=blackchpok_project(ARCHIVE,DIGEST).unwrap();
        let data=decode_json(result.blackchpok_bytes_for_review()).unwrap();
        let tx=data.field("transactions").unwrap().rows().unwrap();
        assert_eq!(tx.len(),3);
        assert_eq!(tx[1].field("amount_micro").and_then(Json::text),Some("1250000"));
        assert_eq!(tx[2].field("amount_micro").and_then(Json::text),Some("100000"));
        assert_eq!(data.field("blocks").unwrap().rows().unwrap().len(),3);
        let out=std::str::from_utf8(result.blackchpok_bytes_for_review()).unwrap();
        for forbidden in ["private-canary","synthetic-chat","gpu_fingerprint","signature","tokens_computed","CHPOK_GLOBAL_CHAT"]{
            assert!(!out.contains(forbidden));
        }
        assert!(matches!(data.field("participants"),Some(Json::Null)));
        assert!(matches!(data.field("metrics").unwrap().field("supply_micro"),Some(Json::Null)));
    }
    #[test]
    fn blackchpok_public_projection_refuses_changed_hash_and_pin(){
        let raw=std::str::from_utf8(ARCHIVE).unwrap().replace("1.25","1.26");
        assert!(matches!(blackchpok_project(raw.as_bytes(),DIGEST),Err(BlackchpokPublicFeedError::InvalidPin)));
        assert!(matches!(blackchpok_project(raw.as_bytes(),&blackchpok_sha256(raw.as_bytes())),Err(BlackchpokPublicFeedError::InvalidArchive)));
        assert!(blackchpok_prepare_historical_feed_candidate(ARCHIVE,DIGEST,GENESIS,&"b".repeat(64),1,1_700_000_010_000,1_700_000_110_000).is_err());
        for address in BLACKCHPOK_SIMULATION_ADDRESSES{assert!(!blackchpok_public_address(address));}
    }
    // Construct a changed but hash-consistent synthetic tail. The independent
    // Python fixture above remains the parity oracle for legacy hash formatting.
    fn blackchpok_append_fixture(prefix:&str,height:u64,parent:&str,sender:&str,
        recipient:&str,amount:&str,fee:&str,burn:&str,signature:&str)->String{
        let timestamp=1_700_000_000.125+height as f64;
        let hash=blackchpok_sha256(format!(
            "{height}|{timestamp:.6}|{parent}|{sender}|{recipient}|{:.6}|{:.6}|{:.6}|fixture|0|{signature}",
            amount.parse::<f64>().unwrap(),fee.parse::<f64>().unwrap(),burn.parse::<f64>().unwrap()).as_bytes());
        format!(r#"{prefix},{{"index":{height},"timestamp":{timestamp},"prev_hash":"{parent}","sender":"{sender}","recipient":"{recipient}","amount_chpok":{amount},"fee_treasury":{fee},"burned_chpok":{burn},"gpu_fingerprint":"fixture","tokens_computed":0,"signature":"{signature}","block_hash":"{hash}"}}]"#)
    }
    #[test]
    fn blackchpok_public_accounting_rejects_hash_valid_overspend_and_supply_overflow(){
        let source=std::str::from_utf8(ARCHIVE).unwrap();
        let (genesis,_) = source.split_once(r#",{"index":1,"#).unwrap();
        let member="chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        for (sender,recipient,amount,fee,burn) in [
            (member,BLACKCHPOK_TREASURY,"1","0","0"),
            ("OWNER_MINT",member,"20000001","0","0"),
            (BLACKCHPOK_TREASURY,member,"1000000","0.000001","0"),
            (BLACKCHPOK_TREASURY,member,"1000000","0","0.000001"),
        ]{
            let raw=blackchpok_append_fixture(genesis,1,GENESIS,sender,recipient,amount,fee,burn,"synthetic-new");
            assert!(matches!(blackchpok_project(raw.as_bytes(),&blackchpok_sha256(raw.as_bytes())),
                Err(BlackchpokPublicFeedError::InvalidAccounting)));
        }
        let raw=blackchpok_append_fixture(genesis,1,GENESIS,BLACKCHPOK_TREASURY,member,"1","0","0","synthetic-genesis");
        assert!(matches!(blackchpok_project(raw.as_bytes(),&blackchpok_sha256(raw.as_bytes())),
            Err(BlackchpokPublicFeedError::InvalidArchive)));
    }
    #[test]
    fn blackchpok_private_fees_and_burns_preserve_accounting_without_public_disclosure(){
        let member="chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut state=BlackchpokHistoricalAccounting::default();
        state.blackchpok_apply("GENESIS",BLACKCHPOK_TREASURY,1_000_000_000_000,0,0).unwrap();
        state.blackchpok_apply(BLACKCHPOK_TREASURY,member,1_250_000,100_000,0).unwrap();
        state.blackchpok_apply(member,"CHPOK_GLOBAL_CHAT",0,1,2).unwrap();
        assert_eq!(state.minted,1_000_000_000_000);
        assert_eq!(state.burned,2);
        assert_eq!(state.balances.get(member),Some(&1_249_997));
        assert_eq!(state.balances.get(BLACKCHPOK_TREASURY),Some(&999_998_750_001));
        assert!(!state.balances.contains_key("CHPOK_GLOBAL_CHAT"));
        assert_eq!(state.blackchpok_conservation(),Ok(()));
        // The public projector must also debit the original synthetic chat fee.
        let prefix=std::str::from_utf8(ARCHIVE).unwrap().strip_suffix(']').unwrap();
        let raw=blackchpok_append_fixture(prefix,3,
            "433c3d9a64b12549de0bdd0ee7ec35a3b1e522d582b8032a6feb8cde2734fe84",
            member,BLACKCHPOK_TREASURY,"1.25","0","0","synthetic-new");
        assert!(matches!(blackchpok_project(raw.as_bytes(),&blackchpok_sha256(raw.as_bytes())),
            Err(BlackchpokPublicFeedError::InvalidAccounting)));
    }
    #[test]
    fn blackchpok_public_money_is_exact_and_bounded(){
        for (raw,expected) in [("1.25",1_250_000),("1e-06",1),("0.000001",1),("21000000",BLACKCHPOK_MAX_MICRO)]{
            assert_eq!(blackchpok_micro(raw),Ok(expected));
        }
        for raw in ["-1","0.0000001","1e-7","21000001","1e999","NaN"]{
            assert!(blackchpok_micro(raw).is_err());
        }
    }
}
