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
pub enum BlackchpokPublicFeedError{InvalidPin,InvalidArchive,UnsupportedAmount,InvalidClock,InvalidAccounting,InvalidSignature,UnsupportedLegacyBinding,InvalidReward,AuditBudgetExceeded,InvalidReviewReceipt,UnsupportedReviewHistory,InvalidPublicationSignature,InvalidWireEnvelope,InvalidLedgerAnchor,InvalidPublicationJournal,PublicationUnresolved,PublicationStorageUnavailable}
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

// The Python validator formats monetary signature inputs as float strings,
// whereas its historical 2FA proof uses the original JSON numeric type.
// Exact micro amounts within the supply cap have unambiguous decimal strings.
fn blackchpok_legacy_float_micro(value:u128)->String{
    if value==0{return "0.0".into();}
    if value<100{
        let digits=value.to_string();
        let exponent=7-digits.len();
        let tail=digits[1..].trim_end_matches('0');
        let mantissa=if tail.is_empty(){digits[..1].to_owned()}else{format!("{}.{}",&digits[..1],tail)};
        return format!("{mantissa}e-{exponent:02}");
    }
    let whole=value/1_000_000;
    let fraction=value%1_000_000;
    if fraction==0{return format!("{whole}.0");}
    format!("{whole}.{fraction:06}").trim_end_matches('0').to_owned()
}
fn blackchpok_legacy_proof_amount(raw:&str,value:u128)->String{
    if raw.bytes().any(|b|matches!(b,b'.'|b'e'|b'E')){blackchpok_legacy_float_micro(value)}
    else{(value/1_000_000).to_string()}
}
fn blackchpok_signature_hex<const N:usize>(s:&str)->Option<[u8;N]>{
    if s.len()!=N*2||!s.bytes().all(|b|b.is_ascii_hexdigit()){return None;}
    let mut out=[0u8;N];
    for (i,byte) in out.iter_mut().enumerate(){*byte=u8::from_str_radix(&s[i*2..i*2+2],16).ok()?;}
    Some(out)
}

// Only the known legacy governance fields may enter the signature adapter.
// This verifies shape and basic ranges, not reward-rate application or consensus.
fn blackchpok_governance_rate(payload:&str)->Option<Option<f64>>{
    let Some(body)=payload.strip_prefix("GOV:") else{return None};
    if body.len()>256{return None;}
    let mut values=BTreeMap::new();
    for field in body.split(':'){
        let Some((key,raw))=field.split_once('=') else{return None};
        if !matches!(key,"w"|"t"|"b"|"r"|"v"|"cf")||
            !raw.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'.'|b'+'|b'-'|b'e'|b'E')){return None;}
        let Ok(value)=raw.parse::<f64>() else{return None};
        if !value.is_finite()||values.insert(key,value).is_some(){return None;}
    }
    let (Some(w),Some(t),Some(b))=(values.get("w"),values.get("t"),values.get("b")) else{return None};
    if !([*w,*t,*b].iter().all(|v|(0.0..=100.0).contains(v))&&(*w+*t+*b-100.0).abs()<=0.05
        &&values.get("r").is_none_or(|v|(0.0001..=5.0).contains(v))
        &&values.get("v").is_none_or(|v|*v>=6.0)
        &&values.get("cf").is_none_or(|v|*v>=0.0000001)){return None;}
    // Also check the Python governance contract after its fixed-decimal
    // rounding. The stricter pre-rounding check above remains in force.
    let rounded=|value:f64,precision:usize|format!("{value:.precision$}").parse::<f64>().ok();
    let (w,t,b)=(rounded(*w,2)?,rounded(*t,2)?,rounded(*b,2)?);
    if (w+t+b-100.0).abs()>0.05{return None;}
    if let Some(v)=values.get("v"){if rounded(*v,1)?<6.0{return None;}}
    if let Some(v)=values.get("cf"){if rounded(*v,8)?<0.0000001{return None;}}
    match values.get("r"){
        Some(v)=>Some(Some(rounded(*v,6)?)),
        None=>Some(None),
    }
}
fn blackchpok_governance_signature_shape(payload:&str)->bool{
    blackchpok_governance_rate(payload).is_some()
}

type BlackchpokLocalSignatureVerifier<'a>=dyn FnMut(&[u8;32],&[u8],&[u8;64])->bool+'a;
#[derive(Clone,Copy)]
struct BlackchpokLegacySignature<'a>{
    height:u64,parent:&'a str,sender:&'a str,recipient:&'a str,
    amount:u128,fee:u128,burn:u128,amount_raw:&'a str,tokens:u64,
    fingerprint:&'a str,signature:&'a str,
}
#[derive(Default)]
struct BlackchpokLegacySignatureState<'a>{
    bindings:BTreeMap<&'a str,&'a str>,
}
impl<'a> BlackchpokLegacySignatureState<'a>{
    fn blackchpok_check(&mut self,row:BlackchpokLegacySignature<'a>,
        verify:&mut BlackchpokLocalSignatureVerifier<'_>)->BlackchpokResult<()>{
        use crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC;
        use BlackchpokPublicFeedError::InvalidSignature as E;
        // Legacy genesis uses the independently pinned exact hash; it does
        // not have a normal transaction Ed25519 signature.
        if row.height==0{
            if row.signature.starts_with("ed25519:")||row.signature.starts_with("owner_ed25519:"){return Err(E);}
            return Ok(());
        }
        let (main,proof)=match row.signature.split_once("|2FA:"){
            Some((main,proof)) if blackchpok_hex(proof,64)=>(main,Some(proof)),
            Some(_)=>return Err(E),
            None=>(row.signature,None),
        };
        let mut parts=main.split(':');
        let scheme=parts.next().ok_or(E)?;
        let public=parts.next().ok_or(E)?;
        let signature=parts.next().ok_or(E)?;
        if parts.next().is_some(){return Err(E);}
        let public_bytes=blackchpok_signature_hex::<32>(public).ok_or(E)?;
        let signature_bytes=blackchpok_signature_hex::<64>(signature).ok_or(E)?;
        let poi=row.sender=="COINBASE_POI";
        let binding=row.recipient=="CHPOK_2FA_BIND";
        let governance=row.recipient=="CHPOK_GOVERNANCE";
        let chat=row.recipient=="CHPOK_GLOBAL_CHAT";
        match scheme{
            "owner_ed25519"=>{
                if public!=BLACKCHPOK_OWNER_SIGNING_PUBLIC||
                    !(poi&&row.recipient==BLACKCHPOK_TREASURY||
                        !poi&&matches!(row.sender,BLACKCHPOK_TREASURY|"OWNER_MINT")){return Err(E);}
            },
            "ed25519"=>{
                let address=format!("chpok1{}",&blackchpok_sha256(&public_bytes)[..38]);
                if !blackchpok_public_address(&address)||address!=if poi{row.recipient}else{row.sender}{return Err(E);}
            },
            _=>return Err(E),
        }
        if governance&&(scheme!="owner_ed25519"||row.sender!=BLACKCHPOK_TREASURY||
            !blackchpok_governance_signature_shape(row.fingerprint)){return Err(E);}
        if chat&&!row.fingerprint.starts_with("CHAT:"){return Err(E);}
        if binding||governance{
            if row.amount!=0||row.fee!=0||row.burn!=0||row.tokens!=0{return Err(E);}
        }
        let amount=blackchpok_legacy_float_micro(row.amount);
        let fee=blackchpok_legacy_float_micro(row.fee);
        let burn=blackchpok_legacy_float_micro(row.burn);
        let mut message=if poi{
            format!("POI:{}:{}:{}:{amount}:{fee}:{burn}:{}",row.height,row.parent,row.recipient,row.tokens)
        }else{
            format!("TX:{}:{}:{}:{}:{amount}:{fee}:{burn}",row.height,row.parent,row.sender,row.recipient)
        };
        let new_binding=if binding{
            // V1 authenticates the envelope but not the commitment. Do not
            // silently upgrade it to a publication-safe V2 binding.
            if row.fingerprint.starts_with("2FA_COMMIT:"){
                return Err(BlackchpokPublicFeedError::UnsupportedLegacyBinding);
            }
            let commitment=row.fingerprint.strip_prefix("2FA_COMMIT_V2:").filter(|s|blackchpok_hex(s,64)).ok_or(E)?;
            if self.bindings.get(row.sender).is_some_and(|old|*old!=commitment){return Err(E);}
            message.push(':');message.push_str(row.fingerprint);
            Some(commitment)
        }else{
            if governance{message.push(':');message.push_str(row.fingerprint);}
            None
        };
        // Match the existing v2 proof format on the exact previous block
        // and original numeric type. Never export commitments or proofs.
        let expected=if binding||chat{None}else{
            self.bindings.get(row.sender).map(|commitment|{
                let amount=blackchpok_legacy_proof_amount(row.amount_raw,row.amount);
                blackchpok_sha256(format!("{commitment}:{}:{}:{amount}",row.parent,row.recipient).as_bytes())
            })
        };
        if proof!=expected.as_deref(){return Err(E);}
        if !verify(&public_bytes,message.as_bytes(),&signature_bytes){return Err(E);}
        if let Some(commitment)=new_binding{self.bindings.insert(row.sender,commitment);}
        Ok(())
    }
}

// Legacy _RewardWindow uses the inclusive subtraction predicate even for
// out-of-order times. Keep exact micro totals and a logarithmic ordered
// window; bound the exceptional fallback to avoid quadratic audit work.
#[derive(Default)]
struct BlackchpokRewardWindow{
    rows:Vec<(f64,u128,u128)>,
    unordered:bool,
}
impl BlackchpokRewardWindow{
    fn blackchpok_previous(&self,now:f64,budget:&mut usize)->BlackchpokResult<u128>{
        if self.unordered||self.rows.last().is_some_and(|row|now<row.0){
            *budget=budget.checked_sub(self.rows.len()).ok_or(BlackchpokPublicFeedError::AuditBudgetExceeded)?;
            return Ok(self.rows.iter().filter(|row|(0.0..=86_400.0).contains(&(now-row.0)))
                .map(|row|row.1).sum());
        }
        let first=self.rows.partition_point(|row|now-row.0>86_400.0);
        let total=self.rows.last().map_or(0,|row|row.2);
        let before=if first==0{0}else{self.rows[first-1].2};
        Ok(total-before)
    }
    fn blackchpok_append(&mut self,stamp:f64,amount:u128){
        if self.rows.last().is_some_and(|row|stamp<row.0){self.unordered=true;}
        let prefix=self.rows.last().map_or(0,|row|row.2)+amount;
        self.rows.push((stamp,amount,prefix));
    }
}
struct BlackchpokRewardAudit<'a>{
    rate:f64,
    windows:BTreeMap<&'a str,BlackchpokRewardWindow>,
    fallback_budget:usize,
}
impl Default for BlackchpokRewardAudit<'_>{
    fn default()->Self{
        Self{rate:0.5,windows:BTreeMap::new(),fallback_budget:4_000_000}
    }
}
// Match the legacy ALLOC marker, rejecting multiple matches rather than
// letting ambiguous historical evidence silently choose a reward rate.
fn blackchpok_allocation_percent(fingerprint:&str)->Option<u64>{
    let mut result=None;
    for (_,tail) in fingerprint.match_indices("|ALLOC:").map(|(i,m)|(i,&fingerprint[i+m.len()..])){
        let digits=tail.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=3).contains(&digits)||tail.as_bytes().get(digits)!=Some(&b'%'){continue;}
        let value=tail[..digits].parse::<u64>().ok()?;
        if !(10..=100).contains(&value)||result.replace(value).is_some(){return None;}
    }
    result
}
impl<'a> BlackchpokRewardAudit<'a>{
    // Called only after the row signature and canonical signing identity
    // have passed. A governance block changes the rate of later blocks only.
    fn blackchpok_check(&mut self,row:&BlackchpokLegacySignature<'a>,
        timestamp:f64,minted_before:u128)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError::InvalidReward as E;
        if row.recipient=="CHPOK_GOVERNANCE"{
            if let Some(rate)=blackchpok_governance_rate(row.fingerprint).ok_or(E)?{self.rate=rate;}
        }
        if row.sender!="COINBASE_POI"{return Ok(());}
        if !(1..=60_000).contains(&row.tokens){return Err(E);}
        let allocation=blackchpok_allocation_percent(row.fingerprint).ok_or(E)?;
        let epoch=(minted_before.saturating_sub(1_000_000_000_000)/2_000_000_000_000).min(10);
        // Preserve the original expression ordering and tolerance.
        let max_gross=(row.tokens as f64/1000.0)*(self.rate*0.08)
            *0.5f64.powi(epoch as i32)*(allocation as f64/100.0);
        let gross=row.amount as f64/1_000_000.0+row.fee as f64/1_000_000.0+row.burn as f64/1_000_000.0;
        if gross>max_gross+0.0001{return Err(E);}
        let window=self.windows.entry(row.recipient).or_default();
        // The original 8.0001 CHPOK tolerance is 8,000,100 micro-CHPOK.
        // Exact arithmetic avoids allowing cumulative float rounding drift.
        if window.blackchpok_previous(timestamp,&mut self.fallback_budget)?+row.amount>8_000_100{return Err(E);}
        window.blackchpok_append(timestamp,row.amount);
        Ok(())
    }
}

// Python device_key_store._parse_review_receipt and ledger_transition._hash.
// Bind the canonical four-field receipt to a separately retained digest.
// The caller must obtain that digest from trusted local review metadata,
// not derive it from the untrusted imported receipt.
pub(crate) struct BlackchpokReviewReceipt{
    proposal_sha256:String,
    signature:[u8;64],
}
impl BlackchpokReviewReceipt{
    pub(crate) fn blackchpok_parse(raw:&[u8],expected_digest:&str)->BlackchpokResult<Self>{
        use BlackchpokPublicFeedError::InvalidReviewReceipt as E;
        if raw.is_empty()||raw.len()>8192||!blackchpok_hex(expected_digest,64){return Err(E);}
        let Json::Object(fields)=decode_json(raw).map_err(|_|E)? else{return Err(E)};
        if fields.len()!=4||!matches!(fields.get("activation_authorized"),Some(Json::Bool(false)))
            ||fields.get("format").and_then(Json::text)!=Some("blackchpok-signed-state-review-v1"){return Err(E);}
        let proposal=fields.get("proposal_sha256").and_then(Json::text).filter(|s|blackchpok_hex(s,64)).ok_or(E)?;
        let signature=fields.get("signature").and_then(Json::text).filter(|s|blackchpok_hex(s,128)).ok_or(E)?;
        let canonical=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":{},"signature":{}}}"#,q(proposal),q(signature));
        if blackchpok_sha256(canonical.as_bytes())!=expected_digest{return Err(E);}
        Ok(Self{proposal_sha256:proposal.into(),signature:blackchpok_signature_hex::<64>(signature).ok_or(E)?})
    }

    // Reconstruct only the clean review proposal shape. The PASS field is
    // the exact Python OWNER-signed claim being checked, NOT a new claim
    // of full Rust consensus parity. Never export the account map.
    fn blackchpok_check(&self,accounting:&BlackchpokHistoricalAccounting<'_>,
        archive:&str,genesis:&str,tip:&str,count:usize,
        verify:&mut BlackchpokLocalSignatureVerifier<'_>)->BlackchpokResult<()>{
        use crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC;
        use BlackchpokPublicFeedError::InvalidReviewReceipt as E;
        let accounts=accounting.balances.iter().filter(|(_,value)|**value!=0)
            .map(|(address,value)|format!("{}:{value}",q(address))).collect::<Vec<_>>().join(",");
        // Match Python json.dumps(sort_keys=True, separators=(",", ":")).
        // Every variable string is already a validated ASCII hash/address.
        let message=format!(concat!(
            "BLACKCHPOK:LEGACY-STATE-PROPOSAL:v1:",
            r#"{{"accounts_micro_chpok":{{{accounts}}},"activation_authorized":false,"address_policy":"PRESERVE_NO_AUTOMATIC_REMAP","#,
            r#""archive":{{"archive_sha256":"{archive}","block_count":{count},"domain":"BLACKCHPOK:LEGACY-ARCHIVE-ATTESTATION:v1","genesis_hash":"{genesis}","owner_public_key":"{owner}","purpose":"ARCHIVE_ONLY_NO_STATE_AUTHORIZATION","tip_hash":"{tip}"}},"#,
            r#""authenticator_policy":"PRESERVE_ACCESS_REQUIRE_SEPARATE_PROOF","burned_micro_chpok":{burned},"domain":"BLACKCHPOK:LEGACY-STATE-PROPOSAL:v1","governance_policy":"REAUTHORIZE_SEPARATELY","historical_issues":[],"minted_micro_chpok":{minted},"purpose":"REVIEW_ONLY_NOT_CONSENSUS_ACTIVATION","strict_audit_code":"OK","strict_audit_passed":true}}"#
        ),accounts=accounts,archive=archive,count=count,genesis=genesis,owner=BLACKCHPOK_OWNER_SIGNING_PUBLIC,
          tip=tip,burned=accounting.burned,minted=accounting.minted);
        if blackchpok_sha256(message.as_bytes())!=self.proposal_sha256{return Err(E);}
        let public=blackchpok_signature_hex::<32>(BLACKCHPOK_OWNER_SIGNING_PUBLIC).ok_or(E)?;
        if !verify(&public,message.as_bytes(),&self.signature){return Err(E);}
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
pub struct BlackchpokUnsignedHistoricalCandidate(Vec<u8>,Option<(u64,String)>);
/// Redacted counts from an already constructed local historical candidate.
/// No addresses, hashes, amounts, signatures or authority.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackchpokHistoricalCounts{
    pub block_count:u64,
    pub public_window_blocks:usize,
    pub public_window_money_legs:usize,
}
impl BlackchpokUnsignedHistoricalCandidate{
    pub fn blackchpok_review_counts(&self)->BlackchpokResult<BlackchpokHistoricalCounts>{
        use BlackchpokPublicFeedError as E;
        let doc=decode_json(&self.0).map_err(|_|E::InvalidArchive)?;
        let tip=doc.field("tip").ok_or(E::InvalidArchive)?;
        let block_count=blackchpok_uint(tip,"height")?.checked_add(1).ok_or(E::InvalidArchive)?;
        let public_window_blocks=doc.field("blocks").and_then(Json::rows).ok_or(E::InvalidArchive)?.len();
        let public_window_money_legs=doc.field("transactions").and_then(Json::rows).ok_or(E::InvalidArchive)?.len();
        Ok(BlackchpokHistoricalCounts{block_count,public_window_blocks,public_window_money_legs})
    }
    pub fn blackchpok_bytes_for_review(&self)->&[u8]{&self.0}
}

/// Existing R6 Worker contract. No transport, token, private key, disk
/// persistence or production publication is performed by this module.
pub const BLACKCHPOK_PUBLIC_SNAPSHOT_URL:&str="https://blackchpok.pages.dev/api/snapshot.json";
pub(crate) const BLACKCHPOK_PUBLIC_WIRE_LIMIT:usize=512*1024;

/// A wire-format rehearsal only, including when a real cryptographic
/// signature verifies. No authority is implied by a caller-provided pin.
pub struct BlackchpokPublicWireRehearsal{
    body:Vec<u8>,
    sequence:u64,
    checkpoint:BlackchpokPublicationCheckpoint,
    blocks:Vec<(u64,String)>,
    // Local audit evidence only; never serialized into the public envelope.
    previous_publication:Option<(u64,String)>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokPublicReply{
    Accepted,Conflict,Unauthorized,Unavailable,Rejected,InvalidReply,
}
impl BlackchpokPublicWireRehearsal{
    pub fn blackchpok_body_for_rehearsal(&self)->&[u8]{&self.body}

    /// R6 PUT returns exactly {"accepted":true,"sequence":N}. Never
    /// consider a generic 2xx, wrong sequence, duplicate key or arbitrary
    /// response successful. No automatic retry, overwrite or sequence bump.
    pub fn blackchpok_classify_reply(&self,status:u16,raw:&[u8])->BlackchpokPublicReply{
        use BlackchpokPublicReply as R;
        match status{
            401|403=>R::Unauthorized,
            409=>R::Conflict,
            429|500..=599=>R::Unavailable,
            400..=499=>R::Rejected,
            200=>{
                if raw.len()>4096{return R::InvalidReply;}
                let Ok(Json::Object(fields))=decode_json(raw) else{return R::InvalidReply};
                if fields.len()==2&&matches!(fields.get("accepted"),Some(Json::Bool(true)))&&
                    matches!(fields.get("sequence"),Some(Json::Number(n)) if n.parse::<u64>().ok()==Some(self.sequence)){
                    R::Accepted
                }else{R::InvalidReply}
            },
            _=>R::InvalidReply,
        }
    }
}

// This journal is an offline state-machine/serialization candidate.
// Its bytes and digest must be stored together with an independent trusted
// monotonic local pin before any future transport. A missing or corrupt
// journal is not permission to reset the publisher to sequence zero.
#[derive(Clone,PartialEq,Eq)]
struct BlackchpokPublicationCheckpoint{
    network:String,
    sequence:u64,
    issued_ms:u64,
    expires_ms:u64,
    height:u64,
    tip:String,
    envelope_sha256:String,
}
impl BlackchpokPublicationCheckpoint{
    fn blackchpok_json(&self)->String{
        format!(r#"{{"network":{},"sequence":{},"issued_ms":{},"expires_ms":{},"height":{},"tip":{},"envelope_sha256":{}}}"#,
            q(&self.network),self.sequence,self.issued_ms,self.expires_ms,self.height,q(&self.tip),q(&self.envelope_sha256))
    }
    fn blackchpok_parse(value:&Json)->BlackchpokResult<Self>{
        use BlackchpokPublicFeedError::InvalidPublicationJournal as E;
        let Json::Object(fields)=value else{return Err(E)};
        if fields.len()!=7{return Err(E);}
        let hash=|key:&str|fields.get(key).and_then(Json::text).filter(|s|blackchpok_hex(s,64)).map(str::to_owned).ok_or(E);
        let number=|key:&str|blackchpok_uint(value,key).map_err(|_|E).and_then(|n|if n<=BLACKCHPOK_SAFE_INTEGER{Ok(n)}else{Err(E)});
        let result=Self{network:hash("network")?,sequence:number("sequence")?,issued_ms:number("issued_ms")?,
            expires_ms:number("expires_ms")?,height:number("height")?,tip:hash("tip")?,envelope_sha256:hash("envelope_sha256")?};
        if result.sequence==0||result.expires_ms<=result.issued_ms||result.expires_ms-result.issued_ms>90_000{return Err(E);}
        Ok(result)
    }
    fn blackchpok_follows(&self,old:&Self)->bool{
        old.sequence.checked_add(1)==Some(self.sequence)&&self.network==old.network&&
            self.issued_ms>=old.issued_ms&&self.height>=old.height&&
            (self.height!=old.height||self.tip==old.tip)
    }
}

/// No automatic initialization from missing storage. A caller must arrange
/// independent enrollment and a trusted durable pin before production use.
pub struct BlackchpokPublicationJournal{
    network:String,
    committed:Option<BlackchpokPublicationCheckpoint>,
    pending:Option<BlackchpokPublicationCheckpoint>,
}
// One immutable, digest-addressed bundle contains the canonical journal
// and exact pending wire bytes. No wallet data or secrets are accepted.
// The root must be an existing trusted, user-private local directory.
// Independent native pin / retention / exclusive publisher ownership are
// still external gates; this is not a production sender or pin writer.
const BLACKCHPOK_PUBLICATION_BUNDLE_MAGIC:&[u8]=b"BLACKCHPOK-PUBLICATION-BUNDLE-V1\n";
const BLACKCHPOK_PUBLICATION_BUNDLE_LIMIT:usize=BLACKCHPOK_PUBLIC_WIRE_LIMIT+8192;
static BLACKCHPOK_PUBLICATION_STAGE:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);

fn blackchpok_publication_bundle_path(digest:&str)->BlackchpokResult<std::path::PathBuf>{
    if !blackchpok_hex(digest,64){return Err(BlackchpokPublicFeedError::InvalidPublicationJournal);}
    Ok(format!("publication-{digest}.bundle").into())
}

fn blackchpok_write_publication_bundle(root:&std::path::Path,raw:&[u8])->BlackchpokResult<String>{
    use crate::blackchpok_durable::{blackchpok_read_verified_file,blackchpok_writer_options,
        blackchpok_publish_staged,blackchpok_sync_directory};
    use std::{fs,io::Write,sync::atomic::Ordering};
    use BlackchpokPublicFeedError::PublicationStorageUnavailable as E;
    if raw.is_empty()||raw.len()>BLACKCHPOK_PUBLICATION_BUNDLE_LIMIT{return Err(E);}
    let digest=blackchpok_sha256(raw);
    let relative=blackchpok_publication_bundle_path(&digest)?;
    let read=||blackchpok_read_verified_file(root,&relative,BLACKCHPOK_PUBLICATION_BUNDLE_LIMIT).map_err(|_|E);
    if let Some(existing)=read()?{
        if existing.bytes!=raw{return Err(E);}
        blackchpok_sync_directory(root).map_err(|_|E)?;
        return Ok(digest);
    }
    let id=BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed);
    let staged=root.join(format!(".publication-stage-{}-{id}",std::process::id()));
    let mut file=blackchpok_writer_options(true).open(&staged).map_err(|_|E)?;
    let written=file.write_all(raw).and_then(|_|file.sync_all());
    drop(file);
    let result=written.and_then(|_|blackchpok_publish_staged(&staged,&root.join(&relative),false));
    // On Unix the shared no-replace helper creates a hard link. Remove only
    // this exclusively created stage before verifying the single-link file.
    // Windows moves it, so a missing stage is normal. Interrupted hard-link
    // publication can leave an alias; the verified reader must refuse it.
    match fs::remove_file(&staged){
        Ok(())=>(),
        Err(err) if err.kind()==std::io::ErrorKind::NotFound=>(),
        Err(_)=>return Err(E),
    }
    match result{
        Ok(())=>(),
        Err(err) if err.kind()==std::io::ErrorKind::AlreadyExists=>(),
        Err(_)=>return Err(E),
    }
    blackchpok_sync_directory(root).map_err(|_|E)?;
    if read()?.is_none_or(|value|value.bytes!=raw){return Err(E);}
    Ok(digest)
}

/// Restored offline candidate. The independently retained digest must select
/// the entire exact bundle, not a digest obtained from the imported file.
pub struct BlackchpokStoredPublicationRehearsal{
    journal:BlackchpokPublicationJournal,
    pending_body:Option<Vec<u8>>,
}
impl BlackchpokStoredPublicationRehearsal{
    pub fn blackchpok_journal(&self)->&BlackchpokPublicationJournal{&self.journal}
    pub fn blackchpok_pending_body(&self)->Option<&[u8]>{self.pending_body.as_deref()}
    /// Reconcile the original immutable bytes, without regenerating a
    /// signature or timestamps. Expired or ambiguous requests stay pending.
    pub fn blackchpok_reconcile_saved_readback(&mut self,status:u16,raw:&[u8],now_ms:u64)->BlackchpokResult<()>{
        self.blackchpok_reconcile_saved_observation(status,raw,now_ms,false)
    }
    // Historical observation is private to the independently verified
    // native selection and explicit historical HTTPS readback path.
    fn blackchpok_reconcile_saved_observation(&mut self,status:u16,raw:&[u8],now_ms:u64,historical:bool)->BlackchpokResult<()>{
        let body=self.pending_body.as_deref().ok_or(BlackchpokPublicFeedError::InvalidPublicationJournal)?;
        if body!=raw{return Err(BlackchpokPublicFeedError::PublicationUnresolved);}
        self.journal.blackchpok_reconcile_exact_observation(status,raw,now_ms,historical)?;
        self.pending_body=None;
        Ok(())
    }
    /// A new immutable bundle; caller must advance the independent pin
    /// only after verified durable save. No deletion of prior evidence.
    pub fn blackchpok_save(&self,root:&std::path::Path)->BlackchpokResult<String>{
        self.journal.blackchpok_save_bundle(root,self.pending_body.as_deref())
    }
    pub fn blackchpok_into_journal(self)->BlackchpokPublicationJournal{self.journal}
}

// Independently enrolled, publisher-only native metadata. No wallet
// unlock, OWNER grant, publication enrollment or credential writes here.
#[cfg(any(windows,test))]
#[derive(PartialEq,Eq)]
struct BlackchpokPublicationPin{
    network:String,
    publication_public:[u8;32],
    bundle_sha256:String,
    committed_sequence:Option<u64>,
    pending_sequence:Option<u64>,
}

#[cfg(any(windows,test))]
impl BlackchpokPublicationPin{
    fn blackchpok_bytes(&self)->Vec<u8>{
        use std::fmt::Write;
        let mut key=String::with_capacity(64);
        for byte in self.publication_public{let _=write!(&mut key,"{byte:02x}");}
        let sequence=|n:Option<u64>|n.map(|v|v.to_string()).unwrap_or_else(||"null".into());
        format!(r#"{{"schema":"blackchpok-publication-pin-v1","network":{},"publication_public":{},"bundle_sha256":{},"committed_sequence":{},"pending_sequence":{}}}"#,
            q(&self.network),q(&key),q(&self.bundle_sha256),sequence(self.committed_sequence),sequence(self.pending_sequence)).into_bytes()
    }
    fn blackchpok_parse(raw:&[u8],network:&str)->BlackchpokResult<Self>{
        use crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC;
        use BlackchpokPublicFeedError::InvalidPublicationJournal as E;
        if raw.is_empty()||raw.len()>1024||!blackchpok_hex(network,64){return Err(E);}
        let Json::Object(fields)=decode_json(raw).map_err(|_|E)? else{return Err(E)};
        if fields.len()!=6||fields.get("schema").and_then(Json::text)!=Some("blackchpok-publication-pin-v1")||
            fields.get("network").and_then(Json::text)!=Some(network){return Err(E);}
        let hash=fields.get("bundle_sha256").and_then(Json::text).filter(|s|blackchpok_hex(s,64)).ok_or(E)?;
        let key=fields.get("publication_public").and_then(Json::text).filter(|s|blackchpok_hex(s,64)).ok_or(E)?;
        let publication_public=blackchpok_signature_hex::<32>(key).ok_or(E)?;
        if publication_public==[0;32]||key==BLACKCHPOK_OWNER_SIGNING_PUBLIC{return Err(E);}
        let sequence=|name:&str|->BlackchpokResult<Option<u64>>{
            match fields.get(name){
                Some(Json::Null)=>Ok(None),
                Some(Json::Number(s))=>{
                    let n=s.parse::<u64>().map_err(|_|E)?;
                    if n==0||n>BLACKCHPOK_SAFE_INTEGER||n.to_string()!=*s{return Err(E);}
                    Ok(Some(n))
                },
                _=>Err(E),
            }
        };
        let committed_sequence=sequence("committed_sequence")?;
        let pending_sequence=sequence("pending_sequence")?;
        if let Some(n)=pending_sequence{
            if committed_sequence.unwrap_or(0).checked_add(1)!=Some(n){return Err(E);}
        }
        Ok(Self{network:network.into(),publication_public,bundle_sha256:hash.into(),committed_sequence,pending_sequence})
    }
}

// Verify an existing signed envelope's identity and original metadata.
// Expiry is intentionally NOT evaluated here: restoring historical bytes
// does not refresh them, authorize retry, or clear an unresolved request.
// The existing reconciliation methods still enforce freshness.
#[cfg(any(windows,test))]
fn blackchpok_verify_pinned_pending(
    stored:&BlackchpokStoredPublicationRehearsal,pin:&BlackchpokPublicationPin,
    verify:&mut BlackchpokLocalSignatureVerifier<'_>,
)->BlackchpokResult<()>{
    use crate::blackchpok_discovery::blackchpok_strict_base64;
    use BlackchpokPublicFeedError as E;
    if stored.journal.network!=pin.network||
        stored.journal.blackchpok_committed_sequence()!=pin.committed_sequence||
        stored.journal.blackchpok_pending_sequence()!=pin.pending_sequence{return Err(E::InvalidPublicationJournal);}
    let Some(checkpoint)=stored.journal.pending.as_ref() else{
        return if stored.pending_body.is_none(){Ok(())}else{Err(E::InvalidPublicationJournal)};
    };
    let body=stored.pending_body.as_deref().ok_or(E::InvalidPublicationJournal)?;
    let Json::Object(fields)=decode_json(body).map_err(|_|E::InvalidWireEnvelope)? else{return Err(E::InvalidWireEnvelope)};
    if fields.len()!=3||fields.get("schema").and_then(Json::text)!=Some("blackchpok-public-feed-v1"){return Err(E::InvalidWireEnvelope);}
    let payload=fields.get("payload").and_then(Json::text).and_then(blackchpok_strict_base64)
        .filter(|v|!v.is_empty()&&v.len()<=BLACKCHPOK_PUBLIC_WIRE_LIMIT*3/4).ok_or(E::InvalidWireEnvelope)?;
    let signature:[u8;64]=fields.get("signature").and_then(Json::text).and_then(blackchpok_strict_base64)
        .ok_or(E::InvalidWireEnvelope)?.try_into().map_err(|_|E::InvalidWireEnvelope)?;
    let data=decode_json(&payload).map_err(|_|E::InvalidWireEnvelope)?;
    let tip=data.field("tip").ok_or(E::InvalidWireEnvelope)?;
    if data.field("schema").and_then(Json::text)!=Some("blackchpok-public-snapshot-v1")||
        data.field("scope").and_then(Json::text)!=Some("historical-audit")||
        data.field("network").and_then(Json::text)!=Some(pin.network.as_str())||
        blackchpok_uint(&data,"sequence")?!=checkpoint.sequence||
        blackchpok_uint(&data,"issued_ms")?!=checkpoint.issued_ms||
        blackchpok_uint(&data,"expires_ms")?!=checkpoint.expires_ms||
        blackchpok_uint(tip,"height")?!=checkpoint.height||
        tip.field("hash").and_then(Json::text)!=Some(checkpoint.tip.as_str())||
        blackchpok_sha256(body)!=checkpoint.envelope_sha256{return Err(E::InvalidPublicationJournal);}
    if !verify(&pin.publication_public,&payload,&signature){return Err(E::InvalidPublicationSignature);}
    Ok(())
}

// Read/recheck independently selected metadata around disk and signature
// verification. No automatic enrollment from a missing or corrupt pin.
// Rechecks are not a lock or a defense against malicious same-user ABA.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_restore_native_pinned_publication(
    root:&std::path::Path,network:&str,
    load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<BlackchpokStoredPublicationRehearsal>{
    blackchpok_load_native_publication_selection(root,network,load,verify).map(|(_,stored)|stored)
}

#[cfg(any(windows,test))]
fn blackchpok_load_native_publication_selection(
    root:&std::path::Path,network:&str,
    mut load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<(BlackchpokPublicationPin,BlackchpokStoredPublicationRehearsal)>{
    let raw=load()?;
    let pin=BlackchpokPublicationPin::blackchpok_parse(&raw,network)?;
    let stored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(root,&pin.bundle_sha256,network)?;
    blackchpok_verify_pinned_pending(&stored,&pin,&mut verify)?;
    if load()?!=raw{return Err(BlackchpokPublicFeedError::PublicationUnresolved);}
    Ok((pin,stored))
}

/// Read the exact previously committed tip from the independently retained
/// Publisher selection. Caller holds the existing writer lease. A pending
/// request cannot be bypassed by a new archive, even with a valid prefix.
#[cfg(windows)]
pub(crate) fn blackchpok_previous_publication_anchor(
    root:&std::path::Path,network:&str,expected_bundle:&str,
    load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<Option<(u64,String)>>{
    use BlackchpokPublicFeedError as E;
    let (pin,stored)=blackchpok_load_native_publication_selection(root,network,load,verify)?;
    if pin.bundle_sha256!=expected_bundle||stored.journal.pending.is_some(){return Err(E::PublicationUnresolved);}
    Ok(stored.journal.committed.map(|old|(old.height,old.tip)))
}

/// A redacted local scheduling decision, never a grant to publish.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokPublicationNext{
    Publish(u64),Reconcile(u64),ExpiredPending(u64),SequenceExhausted,
}

/// Each decision is based on the native pin, not a guessed sequence
/// or a directory scan. The executing operation must still reacquire
/// the lease and compare this exact bundle before any side effects.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_plan_native_publication(
    root:&std::path::Path,network:&str,now_ms:u64,
    load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<(String,BlackchpokPublicationNext)>{
    let (pin,stored)=blackchpok_load_native_publication_selection(root,network,load,verify)?;
    Ok((pin.bundle_sha256,stored.journal.blackchpok_next_publication(now_ms)?))
}

/// Reserve only one new packet against an existing independently selected
/// pin. Caller MUST hold the native publisher writer lease for this entire
/// operation. Save immutable bytes first, then compare and advance the pin.
/// The operation never enrolls, rotates keys, clears pending or sends HTTP.
/// A failed write/readback is uncertain, not permission to retry or reset.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_reserve_native_pinned_publication(
    root:&std::path::Path,network:&str,expected_bundle:&str,
    wire:&BlackchpokPublicWireRehearsal,now_ms:u64,
    mut load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    mut advance:impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<String>{
    use BlackchpokPublicFeedError as E;
    let prior=load()?;
    let mut pin=BlackchpokPublicationPin::blackchpok_parse(&prior,network)?;
    if pin.bundle_sha256!=expected_bundle{return Err(E::PublicationUnresolved);}
    let mut stored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(root,&pin.bundle_sha256,network)?;
    blackchpok_verify_pinned_pending(&stored,&pin,&mut verify)?;
    stored.journal.blackchpok_reserve_rehearsal(wire,now_ms)?;
    stored.pending_body=Some(wire.body.clone());
    pin.pending_sequence=stored.journal.blackchpok_pending_sequence();
    // Verify against the independent native key before creating a bundle.
    // A caller-selected signature callback remains rehearsal-only.
    blackchpok_verify_pinned_pending(&stored,&pin,&mut verify)?;
    blackchpok_commit_publication_bundle(root,network,&prior,pin,&stored,&mut load,&mut advance,&mut verify)
}

// The two allowed callers prepare their state transitions before invoking
// this shared persistence path. Caller owns the cooperating native lease.
// Any uncertain native update fails closed; previous bundles are retained.
#[cfg(any(windows,test))]
fn blackchpok_commit_publication_bundle(
    root:&std::path::Path,network:&str,prior:&[u8],mut pin:BlackchpokPublicationPin,
    stored:&BlackchpokStoredPublicationRehearsal,
    load:&mut impl FnMut()->BlackchpokResult<Vec<u8>>,
    advance:&mut impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    verify:&mut BlackchpokLocalSignatureVerifier<'_>,
)->BlackchpokResult<String>{
    use BlackchpokPublicFeedError as E;
    if load()?.as_slice()!=prior{return Err(E::PublicationUnresolved);}
    let digest=stored.blackchpok_save(root)?;
    pin.bundle_sha256=digest.clone();
    let next=pin.blackchpok_bytes();
    if load()?.as_slice()!=prior{return Err(E::PublicationUnresolved);}
    advance(prior,&next)?;
    if load()?!=next{return Err(E::PublicationUnresolved);}
    let restored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(root,&digest,network)?;
    blackchpok_verify_pinned_pending(&restored,&pin,verify)?;
    if load()?!=next{return Err(E::PublicationUnresolved);}
    Ok(digest)
}

/// Reconcile one already reserved packet through exact fresh readback.
/// The read operation must be the trusted fixed-destination HTTPS adapter,
/// not an arbitrary response provided by a UI or remote plugin. No PUT,
/// sequence bump, automatic retry or expiry bypass. The returned digest
/// denotes the committed local public-cache observation, not chain finality.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_reconcile_native_pinned_publication(
    root:&std::path::Path,network:&str,expected_bundle:&str,
    clock:impl FnMut()->BlackchpokResult<u64>,
    readback:impl FnMut()->BlackchpokResult<(u16,Vec<u8>)>,
    load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    advance:impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<String>{
    blackchpok_reconcile_native_publication_observation(root,network,expected_bundle,false,clock,readback,load,advance,verify)
}

/// Only the explicit retained-history HTTPS route may supply readback.
/// An expired reservation is never sent again. Exact retained signed
/// bytes prove the public cache contains this packet, not live freshness,
/// current chain state or independent consensus. A missing/different row
/// remains unresolved and no sequence is released or reset.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_reconcile_expired_native_pinned_publication(
    root:&std::path::Path,network:&str,expected_bundle:&str,
    clock:impl FnMut()->BlackchpokResult<u64>,
    readback:impl FnMut()->BlackchpokResult<(u16,Vec<u8>)>,
    load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    advance:impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<String>{
    blackchpok_reconcile_native_publication_observation(root,network,expected_bundle,true,clock,readback,load,advance,verify)
}

#[cfg(any(windows,test))]
fn blackchpok_reconcile_native_publication_observation(
    root:&std::path::Path,network:&str,expected_bundle:&str,historical:bool,
    mut clock:impl FnMut()->BlackchpokResult<u64>,
    mut readback:impl FnMut()->BlackchpokResult<(u16,Vec<u8>)>,
    mut load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    mut advance:impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<String>{
    use BlackchpokPublicFeedError as E;
    let prior=load()?;
    let mut pin=BlackchpokPublicationPin::blackchpok_parse(&prior,network)?;
    if pin.bundle_sha256!=expected_bundle{return Err(E::PublicationUnresolved);}
    let mut stored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(root,&pin.bundle_sha256,network)?;
    blackchpok_verify_pinned_pending(&stored,&pin,&mut verify)?;
    let pending=stored.journal.pending.as_ref().ok_or(E::PublicationUnresolved)?;
    let now=clock()?;
    if now>BLACKCHPOK_SAFE_INTEGER||pending.issued_ms>now.saturating_add(5000)||
        historical!=(pending.expires_ms<=now){
        return Err(E::PublicationUnresolved);
    }
    if load()?!=prior{return Err(E::PublicationUnresolved);}
    let (status,body)=readback()?;
    let after=clock()?;
    if after<now{return Err(E::PublicationUnresolved);}
    stored.blackchpok_reconcile_saved_observation(status,&body,after,historical)?;
    pin.committed_sequence=stored.journal.blackchpok_committed_sequence();
    pin.pending_sequence=None;
    blackchpok_commit_publication_bundle(root,network,&prior,pin,&stored,&mut load,&mut advance,&mut verify)
}

/// One application-level PUT attempt for a NEW reservation only.
/// The caller holds the existing native writer lease and independently
/// verifies provenance/consent. Restored pending packets never enter PUT.
/// Even a matching acknowledgment leaves the packet pending until exact GET.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_send_new_pinned_publication(
    root:&std::path::Path,network:&str,expected_bundle:&str,
    wire:&BlackchpokPublicWireRehearsal,
    mut clock:impl FnMut()->BlackchpokResult<u64>,
    mut send:impl FnMut(&[u8])->BlackchpokResult<(u16,Vec<u8>)>,
    mut load:impl FnMut()->BlackchpokResult<Vec<u8>>,
    mut advance:impl FnMut(&[u8],&[u8])->BlackchpokResult<()>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<(String,BlackchpokPublicReply)>{
    use BlackchpokPublicFeedError as E;
    let before=clock()?;
    let digest=blackchpok_reserve_native_pinned_publication(root,network,expected_bundle,wire,before,
        &mut load,&mut advance,&mut verify)?;
    let raw=load()?;
    let pin=BlackchpokPublicationPin::blackchpok_parse(&raw,network)?;
    if pin.bundle_sha256!=digest{return Err(E::PublicationUnresolved);}
    let stored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(root,&digest,network)?;
    blackchpok_verify_pinned_pending(&stored,&pin,&mut verify)?;
    let body=stored.blackchpok_pending_body().ok_or(E::PublicationUnresolved)?;
    if body!=wire.body.as_slice(){return Err(E::PublicationUnresolved);}
    let now=clock()?;
    if now<before||now>BLACKCHPOK_SAFE_INTEGER||wire.checkpoint.expires_ms<=now||
        wire.checkpoint.issued_ms>now.saturating_add(5000)||load()?!=raw{return Err(E::PublicationUnresolved);}
    // Exactly one call at this layer. The server's monotonic sequence
    // check is still required for any lower-level transport retry.
    let (status,response)=send(body)?;
    let after=clock()?;
    if after<now||after>=wire.checkpoint.expires_ms||load()?!=raw{return Err(E::PublicationUnresolved);}
    Ok((digest,wire.blackchpok_classify_reply(status,&response)))
}

// Enrollment candidate is deliberately separate from reservation. Only
// a newly generated, independently scoped key may initialize an empty
// journal. An existing pin/seed must never be replaced by this operation.
#[cfg(windows)]
pub(crate) fn blackchpok_initial_publication_pin(
    root:&std::path::Path,network:&str,public:&[u8;32],
)->BlackchpokResult<Vec<u8>>{
    let journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(network)?;
    let pin=BlackchpokPublicationPin{network:network.into(),publication_public:*public,
        bundle_sha256:"0".repeat(64),committed_sequence:None,pending_sequence:None};
    BlackchpokPublicationPin::blackchpok_parse(&pin.blackchpok_bytes(),network)?;
    let pin=BlackchpokPublicationPin{bundle_sha256:journal.blackchpok_save_rehearsal(root,None)?,..pin};
    Ok(pin.blackchpok_bytes())
}
#[cfg(windows)]
pub(crate) fn blackchpok_pinned_publication_key(raw:&[u8],network:&str)->BlackchpokResult<[u8;32]>{
    Ok(BlackchpokPublicationPin::blackchpok_parse(raw,network)?.publication_public)
}

impl BlackchpokPublicationJournal{
    /// Explicit synthetic initialization only, not production enrollment.
    pub fn blackchpok_new_rehearsal(network:&str)->BlackchpokResult<Self>{
        if !blackchpok_hex(network,64){return Err(BlackchpokPublicFeedError::InvalidPublicationJournal);}
        Ok(Self{network:network.into(),committed:None,pending:None})
    }
    /// Bounded canonical metadata; never includes ledger bytes, signatures,
    /// credentials, endpoints, accounts or tokens. Caller owns persistence.
    pub fn blackchpok_checkpoint_bytes(&self)->Vec<u8>{
        let value=|p:&Option<BlackchpokPublicationCheckpoint>|p.as_ref().map(BlackchpokPublicationCheckpoint::blackchpok_json).unwrap_or_else(||"null".into());
        format!(r#"{{"schema":"blackchpok-publication-journal-v1","network":{},"committed":{},"pending":{}}}"#,
            q(&self.network),value(&self.committed),value(&self.pending)).into_bytes()
    }
    /// Restore only against the independently retained exact checkpoint
    /// digest and network. This detects corruption, not rollback of both
    /// file and pin. No actual durable store or authorization is implemented.
    pub fn blackchpok_restore_rehearsal(raw:&[u8],expected_digest:&str,network:&str)->BlackchpokResult<Self>{
        use BlackchpokPublicFeedError::InvalidPublicationJournal as E;
        if raw.is_empty()||raw.len()>4096||!blackchpok_hex(expected_digest,64)||
            blackchpok_sha256(raw)!=expected_digest{return Err(E);}
        let Json::Object(fields)=decode_json(raw).map_err(|_|E)? else{return Err(E)};
        if fields.len()!=4||fields.get("schema").and_then(Json::text)!=Some("blackchpok-publication-journal-v1")||
            fields.get("network").and_then(Json::text)!=Some(network)||!blackchpok_hex(network,64){return Err(E);}
        let parse=|name:&str|match fields.get(name){
            Some(Json::Null)=>Ok(None),
            Some(value)=>BlackchpokPublicationCheckpoint::blackchpok_parse(value).map(Some),
            _=>Err(E),
        };
        let committed=parse("committed")?;
        let pending=parse("pending")?;
        if committed.iter().chain(pending.iter()).any(|p|p.network!=network){return Err(E);}
        if let Some(next)=pending.as_ref(){
            if committed.as_ref().map_or(next.sequence!=1,|old|!next.blackchpok_follows(old)){return Err(E);}
        }
        let journal=Self{network:network.into(),committed,pending};
        if journal.blackchpok_checkpoint_bytes()!=raw{return Err(E);}
        Ok(journal)
    }
    /// Reserve exactly one immutable request. Persist the resulting journal
    /// before sending anything. This API performs no I/O.
    pub fn blackchpok_reserve_rehearsal(&mut self,wire:&BlackchpokPublicWireRehearsal,now_ms:u64)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError as E;
        if self.pending.is_some(){return Err(E::PublicationUnresolved);}
        let next=&wire.checkpoint;
        if next.network!=self.network||now_ms>BLACKCHPOK_SAFE_INTEGER||
            next.issued_ms>now_ms.saturating_add(5000)||next.expires_ms<=now_ms{return Err(E::InvalidPublicationJournal);}
        match self.committed.as_ref(){
            None if next.sequence!=1=>return Err(E::InvalidPublicationJournal),
            Some(old)=>{
                if !next.blackchpok_follows(old){return Err(E::InvalidPublicationJournal);}
                // A previous tip outside the public window is accepted only
                // when the same complete local audit checked that exact prefix.
                let overlap=wire.blocks.iter().any(|(h,hash)|*h==old.height&&hash==&old.tip);
                let audited=wire.previous_publication.as_ref().is_some_and(|(h,hash)|*h==old.height&&hash==&old.tip);
                if !overlap&&!audited{return Err(E::InvalidLedgerAnchor);}
            },
            _=>(),
        }
        self.pending=Some(next.clone());
        Ok(())
    }
    /// A 200 PUT acknowledgment, timeout or 409 alone is not sufficient to
    /// clear a pending request. Only exact GET readback of the previously
    /// signature-checked immutable body can advance this rehearsal journal.
    /// An expired request remains unresolved; no auto-bump, reset or retry.
    pub fn blackchpok_reconcile_rehearsal(&mut self,wire:&BlackchpokPublicWireRehearsal,
        status:u16,readback:&[u8],now_ms:u64)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError as E;
        let pending=self.pending.as_ref().ok_or(E::InvalidPublicationJournal)?;
        if pending!=&wire.checkpoint||readback!=wire.body.as_slice(){return Err(E::PublicationUnresolved);}
        self.blackchpok_reconcile_exact_readback(status,readback,now_ms)
    }
    fn blackchpok_reconcile_exact_readback(&mut self,status:u16,readback:&[u8],now_ms:u64)->BlackchpokResult<()>{
        self.blackchpok_reconcile_exact_observation(status,readback,now_ms,false)
    }
    fn blackchpok_reconcile_exact_observation(&mut self,status:u16,readback:&[u8],now_ms:u64,historical:bool)->BlackchpokResult<()>{
        use BlackchpokPublicFeedError as E;
        let pending=self.pending.as_ref().ok_or(E::InvalidPublicationJournal)?;
        if status!=200||readback.is_empty()||readback.len()>BLACKCHPOK_PUBLIC_WIRE_LIMIT||
            now_ms>BLACKCHPOK_SAFE_INTEGER||pending.issued_ms>now_ms.saturating_add(5000)||
            historical!=(pending.expires_ms<=now_ms)||blackchpok_sha256(readback)!=pending.envelope_sha256{
            return Err(E::PublicationUnresolved);
        }
        self.committed=self.pending.take();
        Ok(())
    }
    fn blackchpok_save_bundle(&self,root:&std::path::Path,body:Option<&[u8]>)->BlackchpokResult<String>{
        use BlackchpokPublicFeedError::InvalidPublicationJournal as E;
        match (&self.pending,body){
            (None,None)=>(),
            (Some(p),Some(bytes)) if !bytes.is_empty()&&bytes.len()<=BLACKCHPOK_PUBLIC_WIRE_LIMIT&&
                blackchpok_sha256(bytes)==p.envelope_sha256=>(),
            _=>return Err(E),
        }
        let journal=self.blackchpok_checkpoint_bytes();
        if journal.len()>4096{return Err(E);}
        let mut raw=Vec::with_capacity(BLACKCHPOK_PUBLICATION_BUNDLE_MAGIC.len()+4+journal.len()+body.map_or(0,|b|b.len()));
        raw.extend_from_slice(BLACKCHPOK_PUBLICATION_BUNDLE_MAGIC);
        raw.extend_from_slice(&(journal.len() as u32).to_be_bytes());
        raw.extend_from_slice(&journal);
        if let Some(bytes)=body{raw.extend_from_slice(bytes);}
        blackchpok_write_publication_bundle(root,&raw)
    }
    /// Save exact typed wire and checkpoint together, prior to any
    /// future send. The returned digest is not itself a trusted pin.
    pub fn blackchpok_save_rehearsal(&self,root:&std::path::Path,wire:Option<&BlackchpokPublicWireRehearsal>)->BlackchpokResult<String>{
        if let Some(value)=wire{
            if self.pending.as_ref()!=Some(&value.checkpoint){return Err(BlackchpokPublicFeedError::InvalidPublicationJournal);}
        }
        self.blackchpok_save_bundle(root,wire.map(|w|w.body.as_slice()))
    }
    /// No directory scan, fallback, auto-enrollment or stale-pin recovery.
    /// Restore only the independently selected exact immutable bundle.
    pub fn blackchpok_restore_saved_rehearsal(root:&std::path::Path,expected_digest:&str,network:&str)->BlackchpokResult<BlackchpokStoredPublicationRehearsal>{
        use crate::blackchpok_durable::blackchpok_read_verified_file;
        use BlackchpokPublicFeedError as E;
        let relative=blackchpok_publication_bundle_path(expected_digest)?;
        let raw=blackchpok_read_verified_file(root,&relative,BLACKCHPOK_PUBLICATION_BUNDLE_LIMIT)
            .map_err(|_|E::PublicationStorageUnavailable)?.ok_or(E::PublicationStorageUnavailable)?.bytes;
        if blackchpok_sha256(&raw)!=expected_digest{return Err(E::InvalidPublicationJournal);}
        let rest=raw.strip_prefix(BLACKCHPOK_PUBLICATION_BUNDLE_MAGIC).ok_or(E::InvalidPublicationJournal)?;
        let length=u32::from_be_bytes(rest.get(..4).ok_or(E::InvalidPublicationJournal)?.try_into().map_err(|_|E::InvalidPublicationJournal)?) as usize;
        if !(1..=4096).contains(&length){return Err(E::InvalidPublicationJournal);}
        let journal=rest.get(4..4+length).ok_or(E::InvalidPublicationJournal)?;
        let state=Self::blackchpok_restore_rehearsal(journal,&blackchpok_sha256(journal),network)?;
        let body=&rest[4+length..];
        let pending_body=match &state.pending{
            None if body.is_empty()=>None,
            Some(p) if !body.is_empty()&&body.len()<=BLACKCHPOK_PUBLIC_WIRE_LIMIT&&
                blackchpok_sha256(body)==p.envelope_sha256=>Some(body.to_vec()),
            _=>return Err(E::InvalidPublicationJournal),
        };
        Ok(BlackchpokStoredPublicationRehearsal{journal:state,pending_body})
    }
    /// Derive the next operation without allocating a sequence or modifying
    /// storage. Pending requests are GET-only; expired ones require explicit
    /// retained-history readback and cannot allocate a new sequence.
    /// Refuse clocks before the last issued timestamp. Durable time high-water
    /// tracking against rollback after a previously observed expiry is separate.
    pub fn blackchpok_next_publication(&self,now_ms:u64)->BlackchpokResult<BlackchpokPublicationNext>{
        use BlackchpokPublicationNext as N;
        use BlackchpokPublicFeedError as E;
        if now_ms>BLACKCHPOK_SAFE_INTEGER{return Err(E::InvalidClock);}
        if let Some(pending)=self.pending.as_ref(){
            if now_ms<pending.issued_ms{return Err(E::InvalidClock);}
            return Ok(if now_ms>=pending.expires_ms{
                N::ExpiredPending(pending.sequence)
            }else{N::Reconcile(pending.sequence)});
        }
        if let Some(old)=self.committed.as_ref(){
            if now_ms<old.issued_ms{return Err(E::InvalidClock);}
        }
        let last=self.committed.as_ref().map_or(0,|p|p.sequence);
        if last>=BLACKCHPOK_SAFE_INTEGER{return Ok(N::SequenceExhausted);}
        if now_ms>BLACKCHPOK_SAFE_INTEGER-90_000{return Err(E::InvalidClock);}
        Ok(N::Publish(last+1))
    }
    pub fn blackchpok_pending_sequence(&self)->Option<u64>{self.pending.as_ref().map(|p|p.sequence)}
    pub fn blackchpok_committed_sequence(&self)->Option<u64>{self.committed.as_ref().map(|p|p.sequence)}
}

/// Build the exact R6 wire envelope from an existing typed historical
/// candidate, not arbitrary user JSON. A detached signature is verified
/// against the exact immutable payload bytes; no JSON reserialization.
/// Independent real publication-key pin, native audit/receipt provenance,
/// consent, durable sequence and authorization remain mandatory external gates.
/// This function is for offline integration testing, never a production sender.
pub fn blackchpok_prepare_public_wire_rehearsal(
    candidate:&BlackchpokUnsignedHistoricalCandidate,network:&str,now_ms:u64,
    publication_public:&[u8;32],signature:&[u8;64],
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<BlackchpokPublicWireRehearsal>{
    use crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC;
    use crate::blackchpok_discovery::blackchpok_encode_base64;
    use BlackchpokPublicFeedError as E;
    if *publication_public==[0;32]||
        blackchpok_signature_hex::<32>(BLACKCHPOK_OWNER_SIGNING_PUBLIC).as_ref()==Some(publication_public){
        return Err(E::InvalidPublicationSignature);
    }
    let raw=candidate.blackchpok_bytes_for_review();
    if raw.is_empty()||raw.len()>BLACKCHPOK_PUBLIC_WIRE_LIMIT*3/4||!blackchpok_hex(network,64){
        return Err(E::InvalidWireEnvelope);
    }
    let payload=decode_json(raw).map_err(|_|E::InvalidWireEnvelope)?;
    if payload.field("schema").and_then(Json::text)!=Some("blackchpok-public-snapshot-v1")||
        payload.field("scope").and_then(Json::text)!=Some("historical-audit")||
        payload.field("network").and_then(Json::text)!=Some(network){
        return Err(E::InvalidWireEnvelope);
    }
    let sequence=blackchpok_uint(&payload,"sequence")?;
    let issued=blackchpok_uint(&payload,"issued_ms")?;
    let expires=blackchpok_uint(&payload,"expires_ms")?;
    if now_ms>BLACKCHPOK_SAFE_INTEGER||sequence==0||sequence>BLACKCHPOK_SAFE_INTEGER||
        expires>BLACKCHPOK_SAFE_INTEGER||issued>now_ms.saturating_add(5000)||
        expires<=now_ms||expires<=issued||expires-issued>90_000{
        return Err(E::InvalidClock);
    }
    if !verify(publication_public,raw,signature){return Err(E::InvalidPublicationSignature);}
    let body=format!(r#"{{"schema":"blackchpok-public-feed-v1","payload":"{}","signature":"{}"}}"#,
        blackchpok_encode_base64(raw),blackchpok_encode_base64(signature)).into_bytes();
    // Worker checks the complete request body as well as decoded data.
    if body.len()>BLACKCHPOK_PUBLIC_WIRE_LIMIT{return Err(E::InvalidWireEnvelope);}
    let tip=payload.field("tip").ok_or(E::InvalidWireEnvelope)?;
    let height=blackchpok_uint(tip,"height")?;
    let hash=blackchpok_text(tip,"hash")?;
    let blocks=payload.field("blocks").and_then(Json::rows).ok_or(E::InvalidWireEnvelope)?
        .iter().map(|row|Ok((blackchpok_uint(row,"height")?,blackchpok_text(row,"hash")?.to_owned())))
        .collect::<BlackchpokResult<Vec<_>>>()?;
    let checkpoint=BlackchpokPublicationCheckpoint{network:network.into(),sequence,issued_ms:issued,expires_ms:expires,
        height,tip:hash.into(),envelope_sha256:blackchpok_sha256(&body)};
    Ok(BlackchpokPublicWireRehearsal{body,sequence,checkpoint,blocks,previous_publication:candidate.1.clone()})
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
    blackchpok_prepare_historical_inner(raw,expected_archive,expected_genesis,network,sequence,issued_ms,expires_ms,None,None,None)
}

/// Offline signature-checking composition. The provider must be a trusted,
/// independently audited, local in-process Ed25519 verifier, never a remote
/// service: exact signed binding messages can contain private commitments.
/// Output remains unsigned/untrusted for publication. Includes candidate PoI
/// reward and governance-rate checks; no trusted receipt, publication
/// authorization or network finality.
pub fn blackchpok_prepare_historical_signature_candidate(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    blackchpok_prepare_historical_inner(raw,expected_archive,expected_genesis,network,sequence,issued_ms,expires_ms,Some(&mut verify),None,None)
}

/// Offline receipt-bound candidate for clean, ordinary monetary archives.
/// Requires a separately retained canonical receipt digest, exact archive
/// and genesis pins, and a trusted local signature provider. The clean
/// subset includes authenticated governance, member V2 bindings and chat
/// with exact private accounting. Nonempty historical issues remain blocked.
/// Never grants publication, wallet access, recovery or activation.
pub fn blackchpok_prepare_historical_review_candidate(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
    receipt:&[u8],expected_receipt_digest:&str,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    let receipt=BlackchpokReviewReceipt::blackchpok_parse(receipt,expected_receipt_digest)?;
    blackchpok_prepare_historical_inner(raw,expected_archive,expected_genesis,network,sequence,issued_ms,expires_ms,Some(&mut verify),Some(receipt),None)
}

/// Internal native composition: require the independently retained ledger
/// prefix as well as the review pin. An anchor is a local trust decision,
/// not network finality or publication authority. Never expose the anchor
/// as an additional public field.
#[cfg(any(windows,test))]
pub(crate) fn blackchpok_prepare_anchored_history_candidate(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
    receipt:&[u8],expected_receipt_digest:&str,anchor:(u64,&str),
    previous_publication:Option<(u64,&str)>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    let receipt=BlackchpokReviewReceipt::blackchpok_parse(receipt,expected_receipt_digest)?;
    blackchpok_prepare_historical_with_prefix(raw,expected_archive,expected_genesis,network,sequence,issued_ms,expires_ms,Some(&mut verify),Some(receipt),Some(anchor),previous_publication)
}

fn blackchpok_prepare_historical_inner(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
    verify:Option<&mut BlackchpokLocalSignatureVerifier<'_>>,
    receipt:Option<BlackchpokReviewReceipt>,
    anchor:Option<(u64,&str)>,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    blackchpok_prepare_historical_with_prefix(raw,expected_archive,expected_genesis,network,sequence,issued_ms,expires_ms,verify,receipt,anchor,None)
}

fn blackchpok_prepare_historical_with_prefix(
    raw:&[u8],expected_archive:&str,expected_genesis:&str,network:&str,
    sequence:u64,issued_ms:u64,expires_ms:u64,
    mut verify:Option<&mut BlackchpokLocalSignatureVerifier<'_>>,
    receipt:Option<BlackchpokReviewReceipt>,
    anchor:Option<(u64,&str)>,
    previous_publication:Option<(u64,&str)>,
)->BlackchpokResult<BlackchpokUnsignedHistoricalCandidate>{
    use BlackchpokPublicFeedError as E;
    if ![expected_archive,expected_genesis,network].iter().all(|x|blackchpok_hex(x,64))
        ||raw.is_empty()||raw.len()>crate::blackchpok_durable::BLACKCHPOK_HISTORY_ARCHIVE_LIMIT||blackchpok_sha256(raw)!=expected_archive{
        return Err(E::InvalidPin);
    }
    if sequence==0||sequence>BLACKCHPOK_SAFE_INTEGER||expires_ms>BLACKCHPOK_SAFE_INTEGER
        ||expires_ms<=issued_ms||expires_ms-issued_ms>90_000{
        return Err(E::InvalidClock);
    }
    let doc=decode_json(raw).map_err(|_|E::InvalidArchive)?;
    let rows=doc.rows().filter(|v|!v.is_empty()).ok_or(E::InvalidArchive)?;
    // Check the pinned prefix against the complete archive, not the public
    // 100-block window. A higher tip alone never proves ancestry. Every
    // row and hash link is still checked by the existing audit below.
    for (height,hash) in anchor.into_iter().chain(previous_publication){
        let index=usize::try_from(height).map_err(|_|E::InvalidLedgerAnchor)?;
        if !blackchpok_hex(hash,64)||rows.get(index).and_then(|row|row.field("block_hash")).and_then(Json::text)!=Some(hash){
            return Err(E::InvalidLedgerAnchor);
        }
    }
    let mut seen=BTreeSet::new();
    let mut seen_signatures=BTreeSet::new();
    let mut accounting=BlackchpokHistoricalAccounting::default();
    let mut signatures=BlackchpokLegacySignatureState::default();
    let mut rewards=BlackchpokRewardAudit::default();
    let mut last="0".repeat(64);
    let mut window=VecDeque::with_capacity(100);
    for (index,row) in rows.iter().enumerate(){
        let Json::Object(fields)=row else{return Err(E::InvalidArchive)};
        // Match ChpokBlock and ledger_audit._valid_shape: twelve required
        // fields, including the block hash. Each is read and type-checked
        // below; the exact count also excludes unknown fields.
        if fields.len()!=12{return Err(E::InvalidArchive);}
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
            // Match Python's issue-free reconstruction: authenticated
            // governance and chat can be reviewed alongside member V2
            // bindings. Owner-scheme bindings still fail the reconstruction's
            // member_address MATCH requirement. The shared audit below
            // verifies governance authorization, binding continuity, chat
            // signature, historical reward rate and the exact review receipt.
            if receipt.is_some()&&recipient=="CHPOK_2FA_BIND"&&!sig.starts_with("ed25519:"){
                return Err(E::UnsupportedReviewHistory);
            }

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
        let minted_before=accounting.minted;
        accounting.blackchpok_apply(sender,recipient,amount,fee,burn)?;
        if let Some(verifier)=verify.as_deref_mut(){
            let signed=BlackchpokLegacySignature{
                height,parent,sender,recipient,amount,fee,burn,amount_raw,tokens,
                fingerprint:fp,signature:sig,
            };
            signatures.blackchpok_check(signed,verifier)?;
            rewards.blackchpok_check(&signed,timestamp,minted_before)?;
        }
        last=hash.into();
        if window.len()==100{window.pop_front();}
        window.push_back(block);
    }
    accounting.blackchpok_conservation()?;
    let tip=window.back().ok_or(E::InvalidArchive)?;
    if let Some(receipt)=receipt{
        receipt.blackchpok_check(&accounting,expected_archive,expected_genesis,&tip.hash,rows.len(),
            verify.as_deref_mut().ok_or(E::InvalidReviewReceipt)?)?;
    }
    let blocks=window.iter().map(BlackchpokPublicBlock::blackchpok_json).collect::<Vec<_>>().join(",");
    let transactions=window.iter().flat_map(|b|b.transactions.iter().map(String::as_str)).collect::<Vec<_>>().join(",");
    // All aggregates remain unknown. Structural and arithmetic consistency
    // cannot assert verified supply, confirmed counts, TPS or node presence.
    let output=format!(r#"{{"schema":"blackchpok-public-snapshot-v1","network":{},"sequence":{sequence},"issued_ms":{issued_ms},"expires_ms":{expires_ms},"scope":"historical-audit","tip":{{"height":{},"hash":{}}},"participants":null,"metrics":{{"confirmed_money_transactions":null,"supply_micro":null,"tps_milli":null,"pending_money_transactions":null}},"blocks":[{blocks}],"transactions":[{transactions}]}}"#,
        q(network),tip.height,q(&tip.hash));
    if output.len()>384*1024{return Err(E::InvalidArchive);}
    Ok(BlackchpokUnsignedHistoricalCandidate(output.into_bytes(),previous_publication.map(|(height,hash)|(height,hash.to_owned()))))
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
    fn blackchpok_historical_counts_are_redacted_and_window_scoped(){
        let counts=blackchpok_project(ARCHIVE,DIGEST).unwrap().blackchpok_review_counts().unwrap();
        assert_eq!(counts,BlackchpokHistoricalCounts{
            block_count:3,public_window_blocks:3,public_window_money_legs:3,
        });
        let report=format!("{counts:?}");
        for forbidden in ["private-canary","chpok1",GENESIS,"signature"]{
            assert!(!report.contains(forbidden));
        }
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
    fn blackchpok_historical_row_requires_all_twelve_canonical_fields(){
        assert!(blackchpok_project(ARCHIVE,DIGEST).is_ok());
        let source=std::str::from_utf8(ARCHIVE).unwrap();
        let missing=source.replacen(r#","tokens_computed":0"#,"",1);
        let extra=source.replacen(r#""tokens_computed":0"#,r#""tokens_computed":0,"unknown":0"#,1);
        let renamed=source.replacen(r#""tokens_computed":0"#,r#""unknown":0"#,1);
        for bad in [missing,extra,renamed]{
            assert!(blackchpok_project(bad.as_bytes(),&blackchpok_sha256(bad.as_bytes())).is_err());
        }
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
    fn blackchpok_legacy_signature_decimal_vectors_preserve_python_numeric_types(){
        for (micro,expected) in [(0,"0.0"),(1,"1e-06"),(10,"1e-05"),(12,"1.2e-05"),(99,"9.9e-05"),
            (100,"0.0001"),(1_000_000,"1.0"),(1_250_000,"1.25"),(21_000_000_000_000,"21000000.0")]{
            assert_eq!(blackchpok_legacy_float_micro(micro),expected);
        }
        assert_eq!(blackchpok_legacy_proof_amount("1",1_000_000),"1");
        assert_eq!(blackchpok_legacy_proof_amount("1e0",1_000_000),"1.0");
    }

    #[test]
    fn blackchpok_signature_adapter_matches_independent_python_ed25519_vectors(){
        // Three test-only signatures actually created and verified with
        // Python cryptography. This callback checks exact vector inputs,
        // not Ed25519 itself; the production provider is still absent.
        const PUBLIC:&str="962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213";
        const MEMBER:&str="chpok1f185325ffbff8d4f3b245d8e9556a949212d61";
        const RECIPIENT:&str="chpok1cccccccccccccccccccccccccccccccccccccc";
        const P1:&str="3e7fdcc48f1263fd9b0fcd1ce6d05aea9214d7047418fc7d56b4ae13653a5d84";
        const P2:&str="8f3d2f81d60f4c2a441c28239d4cb5e3c45f6b686403bd7264b166e4048cce88";
        const S1:&str="43a90643415b4ea1810b7e18df0530d8c3bdb482112708506a4dcb77aff46ee88f9b99d6f01cc0b5c5a044a2afbb377c6fd267b60df079c2af1b2f0188b7d309";
        const S2:&str="b8244c9a7118e18cb415c7eba9d0e7a67892f04139d8df99bfef7202e756a4dd857b5ca928ef422c9d2f74fb068651c71aeacf33adf86c06871844afd6678e0c";
        const S3:&str="837aab6b8459a73afa05a26720e156251a22e51b4957e5441ad835fae8c5be8300e8aff8fc0926022dc079e9afc568549eed4e6930eaad7cb237673f4fb38701";
        const PROOF:&str="2f3b98abd37aebd044a6c2e9b52056b8034f9460d7d3116384cf92832aedd7b8";
        let fingerprint=format!("2FA_COMMIT_V2:{}","d".repeat(64));
        let s1=format!("ed25519:{PUBLIC}:{S1}");
        let s2=format!("ed25519:{PUBLIC}:{S2}");
        let s3=format!("ed25519:{PUBLIC}:{S3}|2FA:{PROOF}");
        let missing_proof=format!("ed25519:{PUBLIC}:{S3}");
        let expected=[
            (format!("POI:1:{GENESIS}:{MEMBER}:0.01:0.001:0.0005:1000"),S1),
            (format!("TX:2:{P1}:{MEMBER}:CHPOK_2FA_BIND:0.0:0.0:0.0:{fingerprint}"),S2),
            (format!("TX:3:{P2}:{MEMBER}:{RECIPIENT}:1e-06:0.0001:0.0"),S3),
        ];
        let mut calls=0;
        let mut verifier=|pk:&[u8;32],message:&[u8],sig:&[u8;64]|{
            let matched=expected.get(calls).is_some_and(|(text,signature)|
                pk==&blackchpok_signature_hex::<32>(PUBLIC).unwrap()&&message==text.as_bytes()
                &&sig==&blackchpok_signature_hex::<64>(signature).unwrap());
            calls+=1;matched
        };
        let mut state=BlackchpokLegacySignatureState::default();
        state.blackchpok_check(BlackchpokLegacySignature{
            height:1,parent:GENESIS,sender:"COINBASE_POI",recipient:MEMBER,amount:10_000,fee:1_000,burn:500,
            amount_raw:"0.01",tokens:1000,fingerprint:"fixture|ALLOC:100%",signature:&s1,
        },&mut verifier).unwrap();
        state.blackchpok_check(BlackchpokLegacySignature{
            height:2,parent:P1,sender:MEMBER,recipient:"CHPOK_2FA_BIND",amount:0,fee:0,burn:0,
            amount_raw:"0.0",tokens:0,fingerprint:&fingerprint,signature:&s2,
        },&mut verifier).unwrap();
        state.blackchpok_check(BlackchpokLegacySignature{
            height:3,parent:P2,sender:MEMBER,recipient:RECIPIENT,amount:1,fee:100,burn:0,
            amount_raw:"1e-06",tokens:0,fingerprint:"fixture",signature:&s3,
        },&mut verifier).unwrap();
        assert_eq!(calls,3);
        let mut never=|_:&[u8;32],_:&[u8],_:&[u8;64]|panic!("invalid row reached verifier");
        for (sender,signature) in [(MEMBER,missing_proof.as_str()),(RECIPIENT,s3.as_str())]{
            assert_eq!(state.blackchpok_check(BlackchpokLegacySignature{
                height:3,parent:P2,sender,recipient:RECIPIENT,amount:1,fee:100,burn:0,
                amount_raw:"1e-06",tokens:0,fingerprint:"fixture",signature,
            },&mut never),Err(BlackchpokPublicFeedError::InvalidSignature));
        }
        let legacy=fingerprint.replace("2FA_COMMIT_V2:","2FA_COMMIT:");
        assert_eq!(state.blackchpok_check(BlackchpokLegacySignature{
            height:2,parent:P1,sender:MEMBER,recipient:"CHPOK_2FA_BIND",amount:0,fee:0,burn:0,
            amount_raw:"0.0",tokens:0,fingerprint:&legacy,signature:&s2,
        },&mut never),Err(BlackchpokPublicFeedError::UnsupportedLegacyBinding));
    }

    #[test]
    fn blackchpok_signature_candidate_refuses_unsigned_archive_and_noncanonical_owner(){
        let mut calls=0;
        let result=blackchpok_prepare_historical_signature_candidate(ARCHIVE,DIGEST,GENESIS,&"b".repeat(64),
            1,1_700_000_010_000,1_700_000_070_000,|_,_,_|{calls+=1;true});
        assert!(matches!(result,Err(BlackchpokPublicFeedError::InvalidSignature)));
        assert_eq!(calls,0);
        let signature=format!("owner_ed25519:{}:{}","a".repeat(64),"b".repeat(128));
        assert_eq!(BlackchpokLegacySignatureState::default().blackchpok_check(BlackchpokLegacySignature{
            height:1,parent:GENESIS,sender:BLACKCHPOK_TREASURY,recipient:"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            amount:1,fee:0,burn:0,amount_raw:"1e-06",tokens:0,fingerprint:"fixture",signature:&signature,
        },&mut |_,_,_|panic!("noncanonical owner reached verifier")),Err(BlackchpokPublicFeedError::InvalidSignature));
        assert!(blackchpok_governance_signature_shape("GOV:w=90:t=7:b=3:r=0.5"));
        for invalid in ["GOV:w=90:t=7:b=3:r=NaN","GOV:w=90:t=7:b=3:w=90","GOV:w=90:t=7:b=3:secret=1"]{
            assert!(!blackchpok_governance_signature_shape(invalid));
        }
    }
    #[test]
    fn blackchpok_reward_window_inclusive_boundary_and_unordered_parity(){
        let mut window=BlackchpokRewardWindow::default();
        let mut budget=100;
        window.blackchpok_append(0.0,10);
        window.blackchpok_append(86_400.0,20);
        assert_eq!(window.blackchpok_previous(86_400.0,&mut budget),Ok(30));
        assert_eq!(window.blackchpok_previous(f64::from_bits(86_400.0f64.to_bits()+1),&mut budget),Ok(20));
        assert_eq!(window.blackchpok_previous(1.0,&mut budget),Ok(10));
        window.blackchpok_append(1.0,30);
        assert_eq!(window.blackchpok_previous(86_401.0,&mut budget),Ok(50));
        assert_eq!(window.blackchpok_previous(86_401.0,&mut 2),Err(BlackchpokPublicFeedError::AuditBudgetExceeded));
        let mut long=BlackchpokRewardWindow::default();
        for index in 0..20_000{long.blackchpok_append(index as f64*86_401.0,1);}
        assert_eq!(long.blackchpok_previous(20_000.0*86_401.0,&mut 0),Ok(0));
    }
    #[test]
    fn blackchpok_reward_audit_caps_allocation_inflation_halving_and_daily_total(){
        let mut audit=BlackchpokRewardAudit::default();
        let mut reward=BlackchpokLegacySignature{
            height:1,parent:GENESIS,sender:"COINBASE_POI",recipient:"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            amount:30_000,fee:5_000,burn:5_000,amount_raw:"0.03",tokens:1000,
            fingerprint:"synthetic-private|ALLOC:100%",signature:"test-only",
        };
        assert_eq!(audit.blackchpok_check(&reward,100.0,1_000_000_000_000),Ok(()));
        reward.burn=5_101;
        assert_eq!(audit.blackchpok_check(&reward,101.0,1_000_000_000_000),Err(BlackchpokPublicFeedError::InvalidReward));
        reward.burn=5_000;
        assert_eq!(audit.blackchpok_check(&reward,101.0,3_000_000_000_000),Err(BlackchpokPublicFeedError::InvalidReward));
        for invalid in ["fixture","|ALLOC:9%","|ALLOC:101%","|ALLOC:100%|ALLOC:50%"]{
            reward.fingerprint=invalid;
            assert_eq!(audit.blackchpok_check(&reward,101.0,1_000_000_000_000),Err(BlackchpokPublicFeedError::InvalidReward));
        }
        reward.fingerprint="|ALLOC:100%";
        reward.tokens=60_001;
        assert_eq!(audit.blackchpok_check(&reward,101.0,1_000_000_000_000),Err(BlackchpokPublicFeedError::InvalidReward));
        reward.tokens=60_000;reward.amount=2_000_000;reward.fee=0;reward.burn=0;
        let mut daily=BlackchpokRewardAudit::default();
        for stamp in [0.0,1.0,2.0,3.0]{daily.blackchpok_check(&reward,stamp,1_000_000_000_000).unwrap();}
        reward.amount=101;
        assert_eq!(daily.blackchpok_check(&reward,86_400.0,1_000_000_000_000),Err(BlackchpokPublicFeedError::InvalidReward));
        assert_eq!(daily.blackchpok_check(&reward,86_401.0,1_000_000_000_000),Ok(()));
    }
    #[test]
    fn blackchpok_governance_updates_only_later_reward_rate(){
        let mut audit=BlackchpokRewardAudit::default();
        let governance=BlackchpokLegacySignature{
            height:1,parent:GENESIS,sender:BLACKCHPOK_TREASURY,recipient:"CHPOK_GOVERNANCE",
            amount:0,fee:0,burn:0,amount_raw:"0.0",tokens:0,fingerprint:"GOV:w=90:t=7:b=3:r=1.0000014",signature:"test-only",
        };
        assert_eq!(audit.blackchpok_check(&governance,0.0,0),Ok(()));
        assert_eq!(audit.rate,1.000001);
        let preserve=BlackchpokLegacySignature{fingerprint:"GOV:w=90:t=7:b=3",..governance};
        audit.blackchpok_check(&preserve,1.0,0).unwrap();
        assert_eq!(audit.rate,1.000001);
        let invalid=BlackchpokLegacySignature{fingerprint:"GOV:w=90:t=7:b=3:r=6",..governance};
        assert_eq!(audit.blackchpok_check(&invalid,1.0,0),Err(BlackchpokPublicFeedError::InvalidReward));
        assert_eq!(audit.rate,1.000001);
    }
    // Independently computed Python canonical proposal/receipt digest.
    // The fake all-aa signature is ONLY a callback input oracle.
    const CLEAN_ARCHIVE_DIGEST:&str="ed19085d0dc085a02104e346741e94d7e4d1192234968079b762d1a0c1ecfe79";
    const CLEAN_PROPOSAL_DIGEST:&str="341e018437d84c2e0f2e08bf3b2e9db69a27e31da0b306309879928082c2487c";
    const CLEAN_RECEIPT_DIGEST:&str="39f7a391605bbef6f9ba8abe36ef6124f79903ce684ca45cc5a18825689ee48b";
    fn blackchpok_clean_review_fixture()->(String,String){
        let (genesis,_)=std::str::from_utf8(ARCHIVE).unwrap().split_once(r#",{"index":1,"#).unwrap();
        let raw=format!("{genesis}]");
        let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{CLEAN_PROPOSAL_DIGEST}","signature":"{}"}}"#,"a".repeat(128));
        (raw,receipt)
    }
    #[test]
    fn blackchpok_review_receipt_binds_exact_python_proposal_and_canonical_owner(){
        let (raw,receipt)=blackchpok_clean_review_fixture();
        assert_eq!(blackchpok_sha256(raw.as_bytes()),CLEAN_ARCHIVE_DIGEST);
        assert_eq!(blackchpok_sha256(receipt.as_bytes()),CLEAN_RECEIPT_DIGEST);
        let mut calls=0;
        let result=blackchpok_prepare_historical_review_candidate(raw.as_bytes(),CLEAN_ARCHIVE_DIGEST,GENESIS,
            &"b".repeat(64),1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),CLEAN_RECEIPT_DIGEST,
            |key,message,signature|{
                calls+=1;
                assert_eq!(key,&blackchpok_signature_hex::<32>(crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC).unwrap());
                assert_eq!(signature,&[0xaa;64]);
                assert_eq!(blackchpok_sha256(message),CLEAN_PROPOSAL_DIGEST);
                true // Fixture comparison, not cryptographic verification.
            }).unwrap();
        assert_eq!(calls,1);
        let out=std::str::from_utf8(result.blackchpok_bytes_for_review()).unwrap();
        for forbidden in ["accounts_micro_chpok","proposal_sha256","activation_authorized","historical_issues","signature"]{
            assert!(!out.contains(forbidden));
        }
        let reject=blackchpok_prepare_historical_review_candidate(raw.as_bytes(),CLEAN_ARCHIVE_DIGEST,GENESIS,
            &"b".repeat(64),1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),CLEAN_RECEIPT_DIGEST,|_,_,_|false);
        assert!(matches!(reject,Err(BlackchpokPublicFeedError::InvalidReviewReceipt)));
    }
    #[test]
    fn blackchpok_review_receipt_accepts_clean_member_v2_without_public_binding_data(){
        use BlackchpokPublicFeedError as E;
        // Independently generated Python Ed25519 member signature and
        // canonical proposal hashes. The OWNER receipt is a synthetic
        // placeholder verified only by the exact-message test callback.
        const RAW:&[u8]=br#"[{"index":0,"timestamp":1700000000.125,"prev_hash":"0000000000000000000000000000000000000000000000000000000000000000","sender":"GENESIS","recipient":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","amount_chpok":1000000.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"GENESIS","tokens_computed":0,"signature":"synthetic-genesis","block_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3"},{"index":1,"timestamp":1700000001.125,"prev_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3","sender":"chpok1f185325ffbff8d4f3b245d8e9556a949212d61","recipient":"CHPOK_2FA_BIND","amount_chpok":0.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"2FA_COMMIT_V2:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd","tokens_computed":0,"signature":"ed25519:962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213:8d4cbefa4d92a5a721c27850411fe2c042ccf18228be211d6cf25344a9032282799602745431fe130e5fd013a7789608e5a816df91b464d47c93e8443e849209","block_hash":"7762b9e6ddf8db296bbb7a0e17a9aa8c6d7158192ccbda85f5cb3aad47c6cbc9"}]"#;
        const ARCHIVE_PIN:&str="159003d00adfc05902b4c4f6c80aecc0f34be07acc309d8719e47a9bed2b5705";
        const PROPOSAL_PIN:&str="dd8033abab496daa5836658a9a84eb1ffce0718c71b4b095cc0bda9fb1c4dd33";
        const RECEIPT_PIN:&str="2ea15334651b5f770c523f8a9c3e1b7fcd213fe9c6d16140bdc64c8bee859d77";
        const PUBLIC:&str="962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213";
        const MEMBER:&str="chpok1f185325ffbff8d4f3b245d8e9556a949212d61";
        const SIGNATURE:&str="8d4cbefa4d92a5a721c27850411fe2c042ccf18228be211d6cf25344a9032282799602745431fe130e5fd013a7789608e5a816df91b464d47c93e8443e849209";
        let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{PROPOSAL_PIN}","signature":"{}"}}"#,"aa".repeat(64));
        assert_eq!(blackchpok_sha256(RAW),ARCHIVE_PIN);
        assert_eq!(blackchpok_sha256(receipt.as_bytes()),RECEIPT_PIN);
        let commitment="d".repeat(64);
        let message=format!("TX:1:{GENESIS}:{MEMBER}:CHPOK_2FA_BIND:0.0:0.0:0.0:2FA_COMMIT_V2:{commitment}");
        let network="b".repeat(64);
        let mut calls=0;
        let out=blackchpok_prepare_historical_review_candidate(RAW,ARCHIVE_PIN,GENESIS,&network,
            1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),RECEIPT_PIN,
            |pk,bytes,sig|{
                calls+=1;
                match calls{
                    1=>pk==&blackchpok_signature_hex::<32>(PUBLIC).unwrap()&&
                        bytes==message.as_bytes()&&sig==&blackchpok_signature_hex::<64>(SIGNATURE).unwrap(),
                    2=>pk==&blackchpok_signature_hex::<32>(crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC).unwrap()
                        &&blackchpok_sha256(bytes)==PROPOSAL_PIN&&sig==&[0xaa;64],
                    _=>false,
                }
            }).unwrap();
        assert_eq!(calls,2);
        let data=decode_json(out.blackchpok_bytes_for_review()).unwrap();
        let blocks=data.field("blocks").unwrap().rows().unwrap();
        assert_eq!(blocks.len(),2);
        assert_eq!(blackchpok_uint(&blocks[1],"money_count").unwrap(),0);
        assert_eq!(data.field("transactions").unwrap().rows().unwrap().len(),1);
        let public=std::str::from_utf8(out.blackchpok_bytes_for_review()).unwrap();
        for forbidden in [MEMBER,PUBLIC,SIGNATURE,commitment.as_str(),"CHPOK_2FA_BIND","2FA_COMMIT","proposal_sha256"]{
            assert!(!public.contains(forbidden));
        }
        let rejected=blackchpok_prepare_historical_review_candidate(RAW,ARCHIVE_PIN,GENESIS,&network,
            1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),RECEIPT_PIN,|_,_,_|false);
        assert!(matches!(rejected,Err(E::InvalidSignature)));
        let mut calls=0;
        let rejected=blackchpok_prepare_historical_review_candidate(RAW,ARCHIVE_PIN,GENESIS,&network,
            1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),RECEIPT_PIN,|_,_,_|{calls+=1;calls==1});
        assert!(matches!(rejected,Err(E::InvalidReviewReceipt)));
        assert_eq!(calls,2);
    }

    #[test]
    fn blackchpok_review_receipt_audits_governance_rewards_and_private_chat_together(){
        use BlackchpokPublicFeedError as E;
        // Python-generated member signatures and canonical receipt digests.
        // OWNER governance and receipt signatures below are placeholders:
        // this callback checks exact preimages, not OWNER cryptography.
        const RAW:&[u8]=br#"[{"index":0,"timestamp":1700000000.125,"prev_hash":"0000000000000000000000000000000000000000000000000000000000000000","sender":"GENESIS","recipient":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","amount_chpok":1000000.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"GENESIS","tokens_computed":0,"signature":"synthetic-genesis","block_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3"},{"index":1,"timestamp":1700000001.125,"prev_hash":"4683d02a7f44e0ab104d2c02fe9a68e9cf690a9c25f438f5631a4aa3a7a635c3","sender":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","recipient":"CHPOK_GOVERNANCE","amount_chpok":0.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"GOV:w=90:t=7:b=3:r=0.25","tokens_computed":0,"signature":"owner_ed25519:7eb67c2b757f40cf1a918a135a776b8e8a166868607d06ab803154c30a788146:11111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111","block_hash":"3260927fa07f1dd74467dad9834411bca2742ca95460a548c31ae99a53790e98"},{"index":2,"timestamp":1700000002.125,"prev_hash":"3260927fa07f1dd74467dad9834411bca2742ca95460a548c31ae99a53790e98","sender":"COINBASE_POI","recipient":"chpok1f185325ffbff8d4f3b245d8e9556a949212d61","amount_chpok":0.018,"fee_treasury":0.001,"burned_chpok":0.001,"gpu_fingerprint":"fixture|ALLOC:100%","tokens_computed":1000,"signature":"ed25519:962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213:cf5c1ef8c461c1e467ab322ee49da7ed1bc1d8870cef7b809d4dc6d0de407c6f057a80a1089dea704ee23961c8a6ca09f4a267e6db848619623e41400d357a02","block_hash":"b6bbc216b21683b9395066db780e223c68b4d97efe94e18bf02fd8b06573a6d9"},{"index":3,"timestamp":1700000003.125,"prev_hash":"b6bbc216b21683b9395066db780e223c68b4d97efe94e18bf02fd8b06573a6d9","sender":"chpok1f185325ffbff8d4f3b245d8e9556a949212d61","recipient":"CHPOK_GLOBAL_CHAT","amount_chpok":0.0,"fee_treasury":4e-06,"burned_chpok":1e-06,"gpu_fingerprint":"CHAT:private-canary-message","tokens_computed":42,"signature":"ed25519:962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213:245f6ae7323126ce0634f1c9f36da8922857bce58712216538b5e45f12dbb9bd443a3e956872414f4e9f1812030123256b83b89ca62028809dd6e3d87954300f","block_hash":"2e5242348fc41d5b73fd14129735368f191da224128d01f42fe3dc987cf0258a"}]"#;
        const ARCHIVE_PIN:&str="442b5cdd386f1cb82a2238b0f42356828ec78d9e0dad609d2ba84c3e37e72df4";
        const PROPOSAL_PIN:&str="a911ae7390efd1a8c9cf8c0153e8c9d6a387cec923c8fddc20d3c641b404a1ea";
        const RECEIPT_PIN:&str="a2513bfebee1a575aa5b9fda372fdb6a243cc9badcba878e2f56f9335dcfb573";
        const PUBLIC:&str="962436d278d71d44391bd6c8cc1d48d88237cd825b7f6ecb612bd540912c9213";
        const MEMBER:&str="chpok1f185325ffbff8d4f3b245d8e9556a949212d61";
        const P1:&str="3260927fa07f1dd74467dad9834411bca2742ca95460a548c31ae99a53790e98";
        const P2:&str="b6bbc216b21683b9395066db780e223c68b4d97efe94e18bf02fd8b06573a6d9";
        const S2:&str="cf5c1ef8c461c1e467ab322ee49da7ed1bc1d8870cef7b809d4dc6d0de407c6f057a80a1089dea704ee23961c8a6ca09f4a267e6db848619623e41400d357a02";
        const S3:&str="245f6ae7323126ce0634f1c9f36da8922857bce58712216538b5e45f12dbb9bd443a3e956872414f4e9f1812030123256b83b89ca62028809dd6e3d87954300f";
        let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{PROPOSAL_PIN}","signature":"{}"}}"#,"aa".repeat(64));
        assert_eq!(blackchpok_sha256(RAW),ARCHIVE_PIN);
        assert_eq!(blackchpok_sha256(receipt.as_bytes()),RECEIPT_PIN);
        let owner=blackchpok_signature_hex::<32>(crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC).unwrap();
        let member=blackchpok_signature_hex::<32>(PUBLIC).unwrap();
        let expected=[
            (owner,format!("TX:1:{GENESIS}:{BLACKCHPOK_TREASURY}:CHPOK_GOVERNANCE:0.0:0.0:0.0:GOV:w=90:t=7:b=3:r=0.25"),[0x11;64]),
            (member,format!("POI:2:{P1}:{MEMBER}:0.018:0.001:0.001:1000"),blackchpok_signature_hex::<64>(S2).unwrap()),
            (member,format!("TX:3:{P2}:{MEMBER}:CHPOK_GLOBAL_CHAT:0.0:4e-06:1e-06"),blackchpok_signature_hex::<64>(S3).unwrap()),
        ];
        let network="b".repeat(64);
        for reject_at in 0..=4{
            let mut calls=0;
            let result=blackchpok_prepare_historical_review_candidate(RAW,ARCHIVE_PIN,GENESIS,&network,
                1,1_700_000_010_000,1_700_000_070_000,receipt.as_bytes(),RECEIPT_PIN,
                |pk,bytes,sig|{
                    calls+=1;
                    let matches=if let Some((key,message,signature))=expected.get(calls-1){
                        pk==key&&bytes==message.as_bytes()&&sig==signature
                    }else{
                        calls==4&&pk==&owner&&sig==&[0xaa;64]&&blackchpok_sha256(bytes)==PROPOSAL_PIN
                    };
                    matches&&calls!=reject_at
                });
            if reject_at!=0{
                assert!(matches!(result,Err(error) if error==if reject_at==4{E::InvalidReviewReceipt}else{E::InvalidSignature}));
                assert_eq!(calls,reject_at);
                continue;
            }
            let out=result.unwrap();
            assert_eq!(calls,4);
            let data=decode_json(out.blackchpok_bytes_for_review()).unwrap();
            let blocks=data.field("blocks").unwrap().rows().unwrap();
            assert_eq!(blocks.len(),4);
            for index in [1,3]{
                assert_eq!(blackchpok_uint(&blocks[index],"money_count").unwrap(),0);
            }
            let tx=data.field("transactions").unwrap().rows().unwrap();
            assert_eq!(tx.len(),3);
            assert!(tx.iter().all(|row|matches!(blackchpok_uint(row,"height"),Ok(0|2))));
            assert_eq!(tx[1].field("amount_micro").and_then(Json::text),Some("18000"));
            assert_eq!(tx[2].field("amount_micro").and_then(Json::text),Some("1000"));
            let public=std::str::from_utf8(out.blackchpok_bytes_for_review()).unwrap();
            for forbidden in ["GOV:","CHPOK_GOVERNANCE","CHPOK_GLOBAL_CHAT","private-canary-message","ALLOC:","gpu_fingerprint",
                "tokens_computed","accounts_micro_chpok","proposal_sha256","signature",PUBLIC,S2,S3]{
                assert!(!public.contains(forbidden));
            }
        }
    }

    #[test]
    fn blackchpok_review_receipt_refuses_changed_pin_archive_and_authorization(){
        let (raw,receipt)=blackchpok_clean_review_fixture();
        let check=|archive:&str,digest:&str,document:&str,pin:&str|{
            blackchpok_prepare_historical_review_candidate(archive.as_bytes(),digest,GENESIS,&"b".repeat(64),
                1,1_700_000_010_000,1_700_000_070_000,document.as_bytes(),pin,
                |_,_,_|panic!("invalid receipt or proposal reached signature verifier"))
        };
        for altered in [receipt.replace("false","true"),receipt.replace("signed-state-review-v1","signed-state-review-v2"),
            receipt.replace(r#""activation_authorized":false"#,r#""activation_authorized":false,"activation_authorized":false"#),
            receipt.replace(CLEAN_PROPOSAL_DIGEST,&"0".repeat(64))]{
            assert!(matches!(check(&raw,CLEAN_ARCHIVE_DIGEST,&altered,CLEAN_RECEIPT_DIGEST),Err(BlackchpokPublicFeedError::InvalidReviewReceipt)));
        }
        let changed=format!("{raw} ");
        assert!(matches!(check(&changed,CLEAN_ARCHIVE_DIGEST,&receipt,CLEAN_RECEIPT_DIGEST),Err(BlackchpokPublicFeedError::InvalidPin)));
        assert!(matches!(check(&changed,&blackchpok_sha256(changed.as_bytes()),&receipt,CLEAN_RECEIPT_DIGEST),Err(BlackchpokPublicFeedError::InvalidReviewReceipt)));
        // The receipt digest cannot be replaced by a fresh hash of a
        // changed review document to establish the original pin.
        assert!(BlackchpokReviewReceipt::blackchpok_parse(receipt.as_bytes(),&"0".repeat(64)).is_err());
    }
    #[test]
    fn blackchpok_public_wire_preserves_bytes_and_checks_acknowledgment(){
        use crate::blackchpok_discovery::blackchpok_strict_base64;
        use BlackchpokPublicReply as R;
        let candidate=blackchpok_project(ARCHIVE,DIGEST).unwrap();
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let public=[7;32];let signature=[9;64];
        let mut calls=0;
        let wire=blackchpok_prepare_public_wire_rehearsal(&candidate,&network,now,&public,&signature,
            |pk,message,sig|{
                calls+=1;
                pk==&public&&message==candidate.blackchpok_bytes_for_review()&&sig==&signature
            }).unwrap();
        assert_eq!(calls,1);
        let doc=decode_json(wire.blackchpok_body_for_rehearsal()).unwrap();
        let Json::Object(fields)=doc else{panic!("invalid wire envelope")};
        assert_eq!(fields.len(),3);
        assert_eq!(fields.get("schema").and_then(Json::text),Some("blackchpok-public-feed-v1"));
        assert_eq!(blackchpok_strict_base64(fields.get("payload").unwrap().text().unwrap()).unwrap(),
            candidate.blackchpok_bytes_for_review());
        assert_eq!(blackchpok_strict_base64(fields.get("signature").unwrap().text().unwrap()).unwrap(),signature);
        assert_eq!(wire.blackchpok_classify_reply(200,br#"{"accepted":true,"sequence":1}"#),R::Accepted);
        for invalid in [
            br#"{"accepted":true,"sequence":2}"#.as_slice(),
            br#"{"accepted":true,"sequence":1,"sequence":1}"#,
            br#"{"accepted":true,"sequence":"1"}"#,
            br#"{"accepted":true,"sequence":1,"extra":null}"#,
            br#"{"accepted":false,"sequence":1}"#,
        ]{assert_eq!(wire.blackchpok_classify_reply(200,invalid),R::InvalidReply);}
        for (status,expected) in [(409,R::Conflict),(401,R::Unauthorized),(403,R::Unauthorized),
            (503,R::Unavailable),(429,R::Unavailable),(422,R::Rejected),(302,R::InvalidReply),(204,R::InvalidReply)]{
            assert_eq!(wire.blackchpok_classify_reply(status,b""),expected);
        }
    }
    #[test]
    fn blackchpok_public_wire_refuses_expired_network_mismatch_and_owner_key(){
        let candidate=blackchpok_project(ARCHIVE,DIGEST).unwrap();
        let network="b".repeat(64);
        let owner=blackchpok_signature_hex::<32>(crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC).unwrap();
        let never=|_:&[u8;32],_:&[u8],_:&[u8;64]|panic!("invalid envelope reached verifier");
        for key in [[0;32],owner]{
            assert!(matches!(blackchpok_prepare_public_wire_rehearsal(&candidate,&network,1_700_000_010_000,&key,&[9;64],never),
                Err(BlackchpokPublicFeedError::InvalidPublicationSignature)));
        }
        assert!(matches!(blackchpok_prepare_public_wire_rehearsal(&candidate,&"c".repeat(64),1_700_000_010_000,&[7;32],&[9;64],never),
            Err(BlackchpokPublicFeedError::InvalidWireEnvelope)));
        for now in [1_700_000_004_999,1_700_000_070_000]{
            assert!(matches!(blackchpok_prepare_public_wire_rehearsal(&candidate,&network,now,&[7;32],&[9;64],never),
                Err(BlackchpokPublicFeedError::InvalidClock)));
        }
        assert!(matches!(blackchpok_prepare_public_wire_rehearsal(&candidate,&network,1_700_000_010_000,&[7;32],&[9;64],|_,_,_|false),
            Err(BlackchpokPublicFeedError::InvalidPublicationSignature)));
    }
    #[test]
    fn blackchpok_public_anchor_checks_complete_archive_before_signature_callbacks(){
        use BlackchpokPublicFeedError as E;
        let network="b".repeat(64);
        let check=|raw:&[u8],height:u64,hash:&str|{
            blackchpok_prepare_historical_inner(raw,&blackchpok_sha256(raw),GENESIS,&network,
                1,1_700_001_000_000,1_700_001_060_000,None,None,Some((height,hash)))
        };
        assert!(check(ARCHIVE,0,GENESIS).is_ok());
        assert!(check(ARCHIVE,1,"0a4fc08dd8ee1093fea91c2609856057d575a54ca3bd9e301e88c2e79acd20ce").is_ok());
        for (height,hash) in [(1,GENESIS),(3,GENESIS),(u64::MAX,GENESIS),(0,"invalid")]{
            assert!(matches!(check(ARCHIVE,height,hash),Err(E::InvalidLedgerAnchor)));
        }
        // Construct a longer, internally hash-consistent history. The old
        // trusted block no longer appears in the public 100-block window.
        let mut raw=std::str::from_utf8(ARCHIVE).unwrap().to_owned();
        for height in 3..=103{
            let doc=decode_json(raw.as_bytes()).unwrap();
            let parent=doc.rows().unwrap().last().unwrap().field("block_hash").unwrap().text().unwrap();
            raw=blackchpok_append_fixture(raw.strip_suffix(']').unwrap(),height,parent,
                BLACKCHPOK_TREASURY,"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","0.000001","0","0",
                &format!("synthetic-anchor-{height}"));
        }
        let result=check(raw.as_bytes(),0,GENESIS).unwrap();
        let public=decode_json(result.blackchpok_bytes_for_review()).unwrap();
        assert_eq!(public.field("blocks").unwrap().rows().unwrap().len(),100);
        assert_eq!(blackchpok_uint(&public.field("blocks").unwrap().rows().unwrap()[0],"height").unwrap(),4);
        // A structurally valid fork can be longer and still be refused.
        let (genesis,_)=std::str::from_utf8(ARCHIVE).unwrap().split_once(r#",{"index":1,"#).unwrap();
        let fork=blackchpok_append_fixture(genesis,1,GENESIS,BLACKCHPOK_TREASURY,
            "chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","1","0","0","different-transfer");
        assert!(check(fork.as_bytes(),0,GENESIS).is_ok());
        assert!(matches!(check(fork.as_bytes(),1,"0a4fc08dd8ee1093fea91c2609856057d575a54ca3bd9e301e88c2e79acd20ce"),Err(E::InvalidLedgerAnchor)));
        let mut never=|_:&[u8;32],_:&[u8],_:&[u8;64]|panic!("wrong anchor reached verifier");
        assert!(matches!(blackchpok_prepare_historical_inner(ARCHIVE,DIGEST,GENESIS,&network,
            1,1_700_001_000_000,1_700_001_060_000,Some(&mut never),None,Some((1,GENESIS))),Err(E::InvalidLedgerAnchor)));
    }
    fn blackchpok_journal_fixture(sequence:u64)->BlackchpokPublicWireRehearsal{
        let network="b".repeat(64);
        let candidate=blackchpok_prepare_historical_feed_candidate(ARCHIVE,DIGEST,GENESIS,&network,
            sequence,1_700_000_010_000,1_700_000_070_000).unwrap();
        blackchpok_prepare_public_wire_rehearsal(&candidate,&network,1_700_000_010_000,&[7;32],&[9;64],|_,_,_|true).unwrap()
    }
    #[test]
    fn blackchpok_public_journal_recovers_pending_without_reusing_sequence(){
        use BlackchpokPublicFeedError as E;
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let first=blackchpok_journal_fixture(1);
        let next=blackchpok_journal_fixture(2);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        assert_eq!(journal.blackchpok_reserve_rehearsal(&next,now),Err(E::InvalidPublicationJournal));
        journal.blackchpok_reserve_rehearsal(&first,now).unwrap();
        let saved=journal.blackchpok_checkpoint_bytes();
        let digest=blackchpok_sha256(&saved);
        let mut resumed=BlackchpokPublicationJournal::blackchpok_restore_rehearsal(&saved,&digest,&network).unwrap();
        assert_eq!(resumed.blackchpok_pending_sequence(),Some(1));
        assert_eq!(resumed.blackchpok_committed_sequence(),None);
        assert_eq!(resumed.blackchpok_reserve_rehearsal(&next,now),Err(E::PublicationUnresolved));
        for status in [409,503,204]{
            assert_eq!(resumed.blackchpok_reconcile_rehearsal(&first,status,&first.body,now),Err(E::PublicationUnresolved));
        }
        assert_eq!(resumed.blackchpok_reconcile_rehearsal(&first,200,b"{\"accepted\":true,\"sequence\":1}",now),Err(E::PublicationUnresolved));
        assert_eq!(resumed.blackchpok_reconcile_rehearsal(&first,200,&first.body,1_700_000_070_000),Err(E::PublicationUnresolved));
        assert_eq!(resumed.blackchpok_reconcile_rehearsal(&next,200,&next.body,now),Err(E::PublicationUnresolved));
        resumed.blackchpok_reconcile_rehearsal(&first,200,&first.body,now).unwrap();
        assert_eq!(resumed.blackchpok_committed_sequence(),Some(1));
        assert_eq!(resumed.blackchpok_reserve_rehearsal(&first,now),Err(E::InvalidPublicationJournal));
        resumed.blackchpok_reserve_rehearsal(&next,now).unwrap();
        assert_eq!(resumed.blackchpok_pending_sequence(),Some(2));
    }
    #[test]
    fn blackchpok_public_journal_rejects_corruption_cross_network_and_fork(){
        use BlackchpokPublicFeedError as E;
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let first=blackchpok_journal_fixture(1);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        journal.blackchpok_reserve_rehearsal(&first,now).unwrap();
        journal.blackchpok_reconcile_rehearsal(&first,200,&first.body,now).unwrap();
        let raw=journal.blackchpok_checkpoint_bytes();
        assert!(BlackchpokPublicationJournal::blackchpok_restore_rehearsal(&raw,&"0".repeat(64),&network).is_err());
        assert!(BlackchpokPublicationJournal::blackchpok_restore_rehearsal(&raw,&blackchpok_sha256(&raw),&"c".repeat(64)).is_err());
        let changed=String::from_utf8(raw).unwrap().replace("\"pending\":null","\"pending\":null,\"pending\":null");
        assert!(BlackchpokPublicationJournal::blackchpok_restore_rehearsal(changed.as_bytes(),&blackchpok_sha256(changed.as_bytes()),&network).is_err());
        let mut next=blackchpok_journal_fixture(2);
        // Internal fixture mutation exercises the state-machine rejection;
        // a real caller cannot construct or mutate the private wire fields.
        next.checkpoint.height+=1;
        next.blocks.clear();
        assert_eq!(journal.blackchpok_reserve_rehearsal(&next,now),Err(E::InvalidLedgerAnchor));
        assert_eq!(journal.blackchpok_pending_sequence(),None);
    }
    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_publication_bundle_restores_original_wire_and_preserves_prior_revision(){
        use std::{fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokFixture(std::path::PathBuf);
        impl Drop for BlackchpokFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-publication-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokFixture(path);
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let first=blackchpok_journal_fixture(1);
        let second=blackchpok_journal_fixture(2);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        assert!(matches!(BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&"0".repeat(64),&network),Err(E::PublicationStorageUnavailable)));
        journal.blackchpok_reserve_rehearsal(&first,now).unwrap();
        assert_eq!(journal.blackchpok_save_rehearsal(&root.0,None),Err(E::InvalidPublicationJournal));
        assert_eq!(journal.blackchpok_save_rehearsal(&root.0,Some(&second)),Err(E::InvalidPublicationJournal));
        let digest=journal.blackchpok_save_rehearsal(&root.0,Some(&first)).unwrap();
        assert_eq!(journal.blackchpok_save_rehearsal(&root.0,Some(&first)).unwrap(),digest);
        let file=root.0.join(blackchpok_publication_bundle_path(&digest).unwrap());
        let original=fs::read(&file).unwrap();
        let mut restored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&digest,&network).unwrap();
        assert_eq!(restored.blackchpok_pending_body(),Some(first.body.as_slice()));
        assert_eq!(restored.blackchpok_reconcile_saved_readback(200,&first.body,1_700_000_070_000),Err(E::PublicationUnresolved));
        assert_eq!(restored.blackchpok_reconcile_saved_readback(200,&second.body,now),Err(E::PublicationUnresolved));
        restored.blackchpok_reconcile_saved_readback(200,&first.body,now).unwrap();
        let next=restored.blackchpok_save(&root.0).unwrap();
        assert_ne!(next,digest);
        assert_eq!(fs::read(&file).unwrap(),original);
        let confirmed=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&next,&network).unwrap();
        assert_eq!(confirmed.blackchpok_journal().blackchpok_committed_sequence(),Some(1));
        assert!(confirmed.blackchpok_pending_body().is_none());
        assert!(BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&digest,&"c".repeat(64)).is_err());
        fs::write(&file,b"corrupted fixture").unwrap();
        assert!(BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&digest,&network).is_err());
        assert!(journal.blackchpok_save_rehearsal(&root.0,Some(&first)).is_err());
        assert_eq!(fs::read(&file).unwrap(),b"corrupted fixture");
    }
    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_native_publication_pin_binds_saved_wire_and_refuses_changed_selection(){
        use std::{fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokPinFixture(std::path::PathBuf);
        impl Drop for BlackchpokPinFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-publication-pin-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokPinFixture(path);
        let network="b".repeat(64);
        let wire=blackchpok_journal_fixture(1);
        let now=1_700_000_010_000;
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        journal.blackchpok_reserve_rehearsal(&wire,now).unwrap();
        let digest=journal.blackchpok_save_rehearsal(&root.0,Some(&wire)).unwrap();
        let key="07".repeat(32);
        let pin=format!(r#"{{"schema":"blackchpok-publication-pin-v1","network":"{network}","publication_public":"{key}","bundle_sha256":"{digest}","committed_sequence":null,"pending_sequence":1}}"#);
        let mut calls=0;
        let mut stored=blackchpok_restore_native_pinned_publication(&root.0,&network,||Ok(pin.as_bytes().to_vec()),|pk,message,sig|{
            calls+=1;
            pk==&[7;32]&&sig==&[9;64]&&decode_json(message).is_ok()
        }).unwrap();
        assert_eq!(calls,1);
        assert_eq!(stored.blackchpok_pending_body(),Some(wire.body.as_slice()));
        assert_eq!(stored.blackchpok_reconcile_saved_readback(200,&wire.body,1_700_000_070_000),Err(E::PublicationUnresolved));
        for changed in [
            pin.replace(&key,&"00".repeat(32)),
            pin.replace(&key,crate::blackchpok_chain_client::BLACKCHPOK_OWNER_SIGNING_PUBLIC),
            pin.replace("\"pending_sequence\":1","\"pending_sequence\":2"),
            pin.replace("\"pending_sequence\":1","\"pending_sequence\":null"),
            pin.replace("\"pending_sequence\":1","\"pending_sequence\":1,\"pending_sequence\":1"),
        ]{
            assert!(blackchpok_restore_native_pinned_publication(&root.0,&network,||Ok(changed.as_bytes().to_vec()),
                |_,_,_|panic!("invalid pin reached verifier")).is_err());
        }
        assert!(matches!(blackchpok_restore_native_pinned_publication(&root.0,&network,
            ||Ok(pin.as_bytes().to_vec()),|_,_,_|false),Err(E::InvalidPublicationSignature)));
        let mut reads=0;
        assert!(matches!(blackchpok_restore_native_pinned_publication(&root.0,&network,||{
            reads+=1;
            Ok(if reads==1{pin.as_bytes().to_vec()}else{b"changed".to_vec()})
        },|_,_,_|true),Err(E::PublicationUnresolved)));
        assert_eq!(reads,2);
    }
    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_native_publisher_reservation_persists_before_pin_and_blocks_replay(){
        use std::{cell::{Cell,RefCell},fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokReserveFixture(std::path::PathBuf);
        impl Drop for BlackchpokReserveFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-publication-reserve-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokReserveFixture(path);
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let wire=blackchpok_journal_fixture(1);
        let journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        let digest=journal.blackchpok_save_rehearsal(&root.0,None).unwrap();
        let original=BlackchpokPublicationPin{network:network.clone(),publication_public:[7;32],
            bundle_sha256:digest.clone(),committed_sequence:None,pending_sequence:None}.blackchpok_bytes();
        let state=RefCell::new(original.clone());
        let writes=Cell::new(0);
        let load=||Ok(state.borrow().clone());
        let advance=|prior:&[u8],next:&[u8]|{
            assert_eq!(state.borrow().as_slice(),prior);
            let pin=BlackchpokPublicationPin::blackchpok_parse(next,&network).unwrap();
            let restored=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&pin.bundle_sha256,&network).unwrap();
            assert_eq!(restored.blackchpok_pending_body(),Some(wire.body.as_slice()));
            assert_eq!(pin.committed_sequence,None);
            assert_eq!(pin.pending_sequence,Some(1));
            writes.set(writes.get()+1);
            *state.borrow_mut()=next.to_vec();
            Ok(())
        };
        let verify=|key:&[u8;32],_:&[u8],signature:&[u8;64]|key==&[7;32]&&signature==&[9;64];
        assert_eq!(blackchpok_reserve_native_pinned_publication(&root.0,&network,&"0".repeat(64),&wire,now,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(blackchpok_reserve_native_pinned_publication(&root.0,&network,&digest,&wire,now,load,advance,|_,_,_|false),Err(E::InvalidPublicationSignature));
        assert_eq!(writes.get(),0);
        assert_eq!(*state.borrow(),original);
        let reads=Cell::new(0);
        let racing_load=||{
            reads.set(reads.get()+1);
            Ok(if reads.get()==1{original.clone()}else{b"changed".to_vec()})
        };
        assert_eq!(blackchpok_reserve_native_pinned_publication(&root.0,&network,&digest,&wire,now,racing_load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(writes.get(),0);
        let next=blackchpok_reserve_native_pinned_publication(&root.0,&network,&digest,&wire,now,load,advance,verify).unwrap();
        assert_ne!(next,digest);
        assert_eq!(writes.get(),1);
        let pinned=blackchpok_restore_native_pinned_publication(&root.0,&network,load,verify).unwrap();
        assert_eq!(pinned.blackchpok_pending_body(),Some(wire.body.as_slice()));
        assert_eq!(blackchpok_reserve_native_pinned_publication(&root.0,&network,&next,&wire,now,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(writes.get(),1);
        assert!(root.0.join(blackchpok_publication_bundle_path(&digest).unwrap()).is_file());
    }

    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_native_publisher_readback_commits_only_exact_fresh_observation(){
        use std::{cell::{Cell,RefCell},fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokReadbackFixture(std::path::PathBuf);
        impl Drop for BlackchpokReadbackFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-publication-readback-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokReadbackFixture(path);
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let wire=blackchpok_journal_fixture(1);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        journal.blackchpok_reserve_rehearsal(&wire,now).unwrap();
        let digest=journal.blackchpok_save_rehearsal(&root.0,Some(&wire)).unwrap();
        let prior=BlackchpokPublicationPin{network:network.clone(),publication_public:[7;32],
            bundle_sha256:digest.clone(),committed_sequence:None,pending_sequence:Some(1)}.blackchpok_bytes();
        let state=RefCell::new(prior.clone());
        let writes=Cell::new(0);
        let load=||Ok(state.borrow().clone());
        let advance=|previous:&[u8],next:&[u8]|{
            assert_eq!(state.borrow().as_slice(),previous);
            let pin=BlackchpokPublicationPin::blackchpok_parse(next,&network).unwrap();
            let saved=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&pin.bundle_sha256,&network).unwrap();
            assert!(saved.blackchpok_pending_body().is_none());
            assert_eq!(pin.committed_sequence,Some(1));
            assert_eq!(pin.pending_sequence,None);
            writes.set(writes.get()+1);
            *state.borrow_mut()=next.to_vec();
            Ok(())
        };
        let verify=|key:&[u8;32],_:&[u8],sig:&[u8;64]|key==&[7;32]&&sig==&[9;64];
        let exact=||Ok((200,wire.body.clone()));
        for status in [302,401,409,503]{
            assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,||Ok(now),
                ||Ok((status,wire.body.clone())),load,advance,verify),Err(E::PublicationUnresolved));
        }
        assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,||Ok(now),
            ||Ok((200,b"{}".to_vec())),load,advance,verify),Err(E::PublicationUnresolved));
        let samples=Cell::new(0);
        assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,||{
            samples.set(samples.get()+1);Ok(if samples.get()==1{now}else{1_700_000_070_000})
        },exact,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,||Ok(1_700_000_070_000),
            ||panic!("expired packet reached network"),load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(writes.get(),0);
        assert_eq!(*state.borrow(),prior);
        let next=blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,||Ok(now),exact,load,advance,verify).unwrap();
        assert_ne!(next,digest);
        assert_eq!(writes.get(),1);
        assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&next,||Ok(now),
            ||panic!("no pending packet"),load,advance,verify),Err(E::PublicationUnresolved));
        assert!(root.0.join(blackchpok_publication_bundle_path(&digest).unwrap()).is_file());
    }

    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_publication_put_is_reserved_once_and_ack_is_not_final(){
        use std::{cell::{Cell,RefCell},fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokPutFixture(std::path::PathBuf);
        impl Drop for BlackchpokPutFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-publication-put-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokPutFixture(path);
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let wire=blackchpok_journal_fixture(1);
        let journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        let digest=journal.blackchpok_save_rehearsal(&root.0,None).unwrap();
        let prior=BlackchpokPublicationPin{network:network.clone(),publication_public:[7;32],
            bundle_sha256:digest.clone(),committed_sequence:None,pending_sequence:None}.blackchpok_bytes();
        let state=RefCell::new(prior);
        let attempts=Cell::new(0);
        let load=||Ok(state.borrow().clone());
        let advance=|old:&[u8],new:&[u8]|{
            assert_eq!(state.borrow().as_slice(),old);
            *state.borrow_mut()=new.to_vec();Ok(())
        };
        let verify=|key:&[u8;32],_:&[u8],sig:&[u8;64]|key==&[7;32]&&sig==&[9;64];
        let send=|body:&[u8]|{
            attempts.set(attempts.get()+1);
            let pin=BlackchpokPublicationPin::blackchpok_parse(&state.borrow(),&network).unwrap();
            assert_eq!(pin.pending_sequence,Some(1));
            let saved=BlackchpokPublicationJournal::blackchpok_restore_saved_rehearsal(&root.0,&pin.bundle_sha256,&network).unwrap();
            assert_eq!(saved.blackchpok_pending_body(),Some(body));
            assert_eq!(body,wire.body.as_slice());
            Ok((200,br#"{"accepted":true,"sequence":1}"#.to_vec()))
        };
        let (next,reply)=blackchpok_send_new_pinned_publication(&root.0,&network,&digest,&wire,
            ||Ok(now),send,load,advance,verify).unwrap();
        assert_eq!(reply,BlackchpokPublicReply::Accepted);
        assert_eq!(attempts.get(),1);
        let restored=blackchpok_restore_native_pinned_publication(&root.0,&network,load,verify).unwrap();
        assert_eq!(restored.blackchpok_journal().blackchpok_pending_sequence(),Some(1));
        assert_eq!(restored.blackchpok_journal().blackchpok_committed_sequence(),None);
        for pin in [&digest,&next]{
            assert!(matches!(blackchpok_send_new_pinned_publication(&root.0,&network,pin,&wire,
                ||Ok(now),send,load,advance,verify),Err(E::PublicationUnresolved)));
        }
        assert_eq!(attempts.get(),1);
        // Separate fresh exact GET is the only operation that commits.
        let committed=blackchpok_reconcile_native_pinned_publication(&root.0,&network,&next,||Ok(now),
            ||Ok((200,wire.body.clone())),load,advance,verify).unwrap();
        assert_eq!(attempts.get(),1);
        let second=blackchpok_journal_fixture(2);
        let lost=|_:&[u8]|{
            attempts.set(attempts.get()+1);
            Err(E::PublicationUnresolved)
        };
        assert!(matches!(blackchpok_send_new_pinned_publication(&root.0,&network,&committed,&second,
            ||Ok(now),lost,load,advance,verify),Err(E::PublicationUnresolved)));
        let uncertain=blackchpok_restore_native_pinned_publication(&root.0,&network,load,verify).unwrap();
        assert_eq!(uncertain.blackchpok_journal().blackchpok_committed_sequence(),Some(1));
        assert_eq!(uncertain.blackchpok_journal().blackchpok_pending_sequence(),Some(2));
        let pending=BlackchpokPublicationPin::blackchpok_parse(&state.borrow(),&network).unwrap();
        assert!(matches!(blackchpok_send_new_pinned_publication(&root.0,&network,&pending.bundle_sha256,&second,
            ||Ok(now),lost,load,advance,verify),Err(E::PublicationUnresolved)));
        assert_eq!(attempts.get(),2);
    }

    #[test]
    fn blackchpok_publication_next_never_resends_pending_or_reopens_sequence(){
        use BlackchpokPublicationNext as N;
        use BlackchpokPublicFeedError as E;
        let now=1_700_000_010_000;
        let network="b".repeat(64);
        let wire=blackchpok_journal_fixture(1);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        assert_eq!(journal.blackchpok_next_publication(now),Ok(N::Publish(1)));
        journal.blackchpok_reserve_rehearsal(&wire,now).unwrap();
        assert_eq!(journal.blackchpok_next_publication(now),Ok(N::Reconcile(1)));
        assert_eq!(journal.blackchpok_next_publication(now-1),Err(E::InvalidClock));
        assert_eq!(journal.blackchpok_next_publication(1_700_000_070_000),Ok(N::ExpiredPending(1)));
        let saved=journal.blackchpok_checkpoint_bytes();
        let mut restored=BlackchpokPublicationJournal::blackchpok_restore_rehearsal(&saved,&blackchpok_sha256(&saved),&network).unwrap();
        assert_eq!(restored.blackchpok_next_publication(now),Ok(N::Reconcile(1)));
        restored.blackchpok_reconcile_rehearsal(&wire,200,&wire.body,now).unwrap();
        assert_eq!(restored.blackchpok_next_publication(now),Ok(N::Publish(2)));
        assert_eq!(restored.blackchpok_next_publication(now-1),Err(E::InvalidClock));
        assert_eq!(restored.blackchpok_next_publication(BLACKCHPOK_SAFE_INTEGER),Err(E::InvalidClock));
        restored.committed.as_mut().unwrap().sequence=BLACKCHPOK_SAFE_INTEGER;
        assert_eq!(restored.blackchpok_next_publication(now),Ok(N::SequenceExhausted));
        assert_eq!(restored.blackchpok_committed_sequence(),Some(BLACKCHPOK_SAFE_INTEGER));
    }

    #[test]
    fn blackchpok_publication_continuity_survives_more_than_one_public_window(){
        use BlackchpokPublicFeedError as E;
        let network="b".repeat(64);
        let first=blackchpok_journal_fixture(1);
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        journal.blackchpok_reserve_rehearsal(&first,1_700_000_010_000).unwrap();
        journal.blackchpok_reconcile_rehearsal(&first,200,&first.body,1_700_000_010_000).unwrap();
        let old=(first.checkpoint.height,first.checkpoint.tip.as_str());
        let mut raw=std::str::from_utf8(ARCHIVE).unwrap().to_owned();
        for height in 3..=103{
            let doc=decode_json(raw.as_bytes()).unwrap();
            let parent=doc.rows().unwrap().last().unwrap().field("block_hash").unwrap().text().unwrap();
            raw=blackchpok_append_fixture(raw.strip_suffix(']').unwrap(),height,parent,
                BLACKCHPOK_TREASURY,"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","0.000001","0","0",
                &format!("synthetic-continuity-{height}"));
        }
        let now=1_700_001_000_000;
        let digest=blackchpok_sha256(raw.as_bytes());
        // Synthetic private test of the shared complete-archive check.
        // The real native caller additionally requires the signed receipt.
        let prepare=|prefix|{
            blackchpok_prepare_historical_with_prefix(raw.as_bytes(),&digest,GENESIS,&network,
                2,now,now+60_000,None,None,Some((0,GENESIS)),prefix)
        };
        let wire=|candidate:&BlackchpokUnsignedHistoricalCandidate|
            blackchpok_prepare_public_wire_rehearsal(candidate,&network,now,&[7;32],&[9;64],|_,_,_|true).unwrap();
        let without=wire(&prepare(None).unwrap());
        assert_eq!(without.blocks.len(),100);
        assert!(!without.blocks.iter().any(|(h,_)|*h==old.0));
        assert_eq!(journal.blackchpok_reserve_rehearsal(&without,now),Err(E::InvalidLedgerAnchor));
        assert!(matches!(prepare(Some((old.0,GENESIS))),Err(E::InvalidLedgerAnchor)));
        assert!(matches!(prepare(Some((104,old.1))),Err(E::InvalidLedgerAnchor)));
        let verified=wire(&prepare(Some(old)).unwrap());
        assert_eq!(verified.body,without.body); // no extra publication fields
        assert_eq!(journal.blackchpok_reserve_rehearsal(&verified,now),Ok(()));
        assert_eq!(journal.blackchpok_pending_sequence(),Some(2));
    }

    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_expired_publication_only_exact_retained_bytes_release_pending(){
        use std::{cell::{Cell,RefCell},fs,sync::atomic::Ordering};
        use BlackchpokPublicFeedError as E;
        struct BlackchpokExpiredFixture(std::path::PathBuf);
        impl Drop for BlackchpokExpiredFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let path=std::env::temp_dir().join(format!("blackchpok-expired-publication-test-{}-{}",std::process::id(),
            BLACKCHPOK_PUBLICATION_STAGE.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let root=BlackchpokExpiredFixture(path);
        let network="b".repeat(64);
        let now=1_700_000_010_000;
        let wire=blackchpok_journal_fixture(1);
        let expired=wire.checkpoint.expires_ms+86_400_000;
        let mut journal=BlackchpokPublicationJournal::blackchpok_new_rehearsal(&network).unwrap();
        journal.blackchpok_reserve_rehearsal(&wire,now).unwrap();
        let digest=journal.blackchpok_save_rehearsal(&root.0,Some(&wire)).unwrap();
        let prior=BlackchpokPublicationPin{network:network.clone(),publication_public:[7;32],
            bundle_sha256:digest.clone(),committed_sequence:None,pending_sequence:Some(1)}.blackchpok_bytes();
        let state=RefCell::new(prior.clone());
        let reads=Cell::new(0);
        let writes=Cell::new(0);
        let load=||Ok(state.borrow().clone());
        let advance=|previous:&[u8],next:&[u8]|{
            assert_eq!(state.borrow().as_slice(),previous);
            writes.set(writes.get()+1);
            *state.borrow_mut()=next.to_vec();
            Ok(())
        };
        let verify=|key:&[u8;32],_:&[u8],sig:&[u8;64]|key==&[7;32]&&sig==&[9;64];
        let exact=||{reads.set(reads.get()+1);Ok((200,wire.body.clone()))};
        assert_eq!(blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
            ||Ok(now),exact,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(reads.get(),0);
        assert_eq!(blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
            ||Ok(expired),exact,load,advance,|_,_,_|false),Err(E::InvalidPublicationSignature));
        assert_eq!(reads.get(),0);
        for status in [404,409,503]{
            assert_eq!(blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
                ||Ok(expired),||Ok((status,wire.body.clone())),load,advance,verify),Err(E::PublicationUnresolved));
        }
        assert_eq!(blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
            ||Ok(expired),||Ok((200,blackchpok_journal_fixture(2).body)),load,advance,verify),Err(E::PublicationUnresolved));
        let samples=Cell::new(0);
        assert_eq!(blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
            ||{samples.set(samples.get()+1);Ok(if samples.get()==1{expired}else{expired-1})},
            exact,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(writes.get(),0);
        assert_eq!(*state.borrow(),prior);
        assert_eq!(blackchpok_reconcile_native_pinned_publication(&root.0,&network,&digest,
            ||Ok(expired),exact,load,advance,verify),Err(E::PublicationUnresolved));
        assert_eq!(reads.get(),1);
        let next=blackchpok_reconcile_expired_native_pinned_publication(&root.0,&network,&digest,
            ||Ok(expired),exact,load,advance,verify).unwrap();
        assert_eq!(reads.get(),2);
        assert_eq!(writes.get(),1);
        assert_ne!(next,digest);
        let restored=blackchpok_restore_native_pinned_publication(&root.0,&network,load,verify).unwrap();
        assert_eq!(restored.journal.blackchpok_committed_sequence(),Some(1));
        assert_eq!(restored.journal.blackchpok_pending_sequence(),None);
        assert_eq!(restored.journal.blackchpok_next_publication(expired),Ok(BlackchpokPublicationNext::Publish(2)));
        assert!(root.0.join(blackchpok_publication_bundle_path(&digest).unwrap()).is_file());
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
