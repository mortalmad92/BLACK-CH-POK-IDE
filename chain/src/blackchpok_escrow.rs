//! First-party BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ESCROW; STATE=IMPLEMENTED_UNVERIFIED
//! Explicit synthetic v7 reserve/refund and separately pinned v8 attested settlement.
use super::*;
pub const BLACKCHPOK_ESCROW_DOMAIN:&[u8]=b"BLACKCHPOK:CHAIN:ESCROW:v1\0";
const BLACKCHPOK_ESCROW_MESSAGE_BYTES:usize=BLACKCHPOK_ESCROW_DOMAIN.len()+48+32+32+32+48+8*4+16+1;
pub const BLACKCHPOK_ESCROW_FRAME_BYTES:usize=BLACKCHPOK_ESCROW_MESSAGE_BYTES+2*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
const BLACKCHPOK_ESCROW_MAX:usize=256;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokEscrowIntent {
    pub scope:[u8;48], pub network:BlackChpokNetworkId, pub actor:BlackChpokAccountId,
    pub beneficiary:BlackChpokAccountId,pub job:[u8;48],pub epoch:u64,pub nonce:u64,
    pub reservation:u64,pub expires:u64,pub amount:u128,pub reserve:bool,
}
pub fn blackchpok_escrow_message(i:&BlackChpokEscrowIntent)->Result<Vec<u8>,BlackChpokAdmissionError>{
    use BlackChpokAdmissionError as E;
    if i.scope==[0;48]||i.network==[0;32]||i.actor==[0;32]||i.beneficiary==[0;32]
        ||i.actor==i.beneficiary||i.job==[0;48]||i.epoch==0||i.expires==0||i.amount==0
        ||(i.reserve&&i.reservation!=i.nonce){return Err(E::InvalidEnvelope);}
    let mut b=BLACKCHPOK_ESCROW_DOMAIN.to_vec();b.extend_from_slice(&i.scope);b.extend_from_slice(&i.network);
    b.extend_from_slice(&i.actor);b.extend_from_slice(&i.beneficiary);b.extend_from_slice(&i.job);
    for v in [i.epoch,i.nonce,i.reservation,i.expires]{b.extend_from_slice(&v.to_be_bytes());}
    b.extend_from_slice(&i.amount.to_be_bytes());b.push(u8::from(i.reserve));Ok(b)
}
pub fn blackchpok_escrow_envelope(i:&BlackChpokEscrowIntent,p:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
    a:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])->Result<Vec<u8>,BlackChpokAdmissionError>{
    let mut b=blackchpok_escrow_message(i)?;b.extend_from_slice(p);b.extend_from_slice(a);Ok(b)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokEscrowHold{pub beneficiary:BlackChpokAccountId,pub job:[u8;48],pub expires:u64,pub amount:u128,pub created_at:u64}
#[derive(Clone,Default)]
pub(super) struct BlackChpokEscrowBook {holds:BTreeMap<(BlackChpokAccountId,u64),BlackChpokEscrowHold>, pub(super) auditor:Option<BlackChpokAccountId>}
impl<V:BlackChpokReviewVerifier> BlackChpokReviewAdmission<V>{
    pub(super) fn blackchpok_apply_escrow(&mut self,bytes:&[u8])->Result<(),BlackChpokAdmissionError>{
        use BlackChpokAdmissionError as E;
        if bytes.len()!=BLACKCHPOK_ESCROW_FRAME_BYTES{return Err(E::InvalidEnvelope);}
        let mut rest=bytes.strip_prefix(BLACKCHPOK_ESCROW_DOMAIN).ok_or(E::InvalidEnvelope)?;
        let i=BlackChpokEscrowIntent{
            scope:blackchpok_recovery_take(&mut rest)?,network:blackchpok_recovery_take(&mut rest)?,
            actor:blackchpok_recovery_take(&mut rest)?,beneficiary:blackchpok_recovery_take(&mut rest)?,
            job:blackchpok_recovery_take(&mut rest)?,epoch:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            nonce:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),reservation:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            expires:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),amount:u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            reserve:match blackchpok_recovery_take::<1>(&mut rest)?[0]{0=>false,1=>true,_=>return Err(E::InvalidEnvelope)},
        };
        let message=blackchpok_escrow_message(&i)?;
        if i.scope!=self.protected_scope||i.network!=self.network||message.as_slice()!=&bytes[..BLACKCHPOK_ESCROW_MESSAGE_BYTES]
            ||!self.pins.contains_key(&i.beneficiary){return Err(E::InvalidEnvelope);}
        let recovery=self.recovery.as_ref().ok_or(E::InvalidPins)?;
        if recovery.pending.contains_key(&i.actor){return Err(E::RecoveryPending);}
        let primary=self.pins.get(&i.actor).ok_or(E::UnknownActor)?;
        let (epoch,approval)=self.approvals.as_ref().ok_or(E::InvalidPins)?.get(&i.actor).ok_or(E::UnknownActor)?;
        if i.epoch!=*epoch{return Err(E::InvalidPolicyEpoch);}
        let book=self.escrow.as_mut().ok_or(E::InvalidEnvelope)?;
        let key=(i.actor,i.reservation);
        let created_at=if i.reserve{recovery.height}else{book.holds.get(&key).ok_or(E::InvalidEnvelope)?.created_at};
        let hold=BlackChpokEscrowHold{beneficiary:i.beneficiary,job:i.job,expires:i.expires,amount:i.amount,created_at};
        if book.auditor.is_some_and(|auditor|auditor==i.actor||auditor==i.beneficiary){return Err(E::InvalidEnvelope);}
        if i.reserve{
            if recovery.height<2||i.expires<=recovery.height||i.expires-recovery.height>4096||book.holds.contains_key(&key)
                ||book.holds.len()>=BLACKCHPOK_ESCROW_MAX{return Err(E::InvalidEnvelope);}
            if book.holds.iter().any(|((actor,_),h)|*actor==i.actor&&h.job==i.job){return Err(E::InvalidEnvelope);}
        }else if recovery.height<i.expires||book.holds.get(&key)!=Some(&hold){return Err(E::InvalidEnvelope);}
        let (first,second)=rest.split_at(BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);
        self.verifier.blackchpok_verify(primary,&message,first.try_into().map_err(|_|E::InvalidEnvelope)?).map_err(E::Verification)?;
        self.verifier.blackchpok_verify(approval,&message,second.try_into().map_err(|_|E::InvalidEnvelope)?).map_err(E::Verification)?;
        self.ledger.blackchpok_escrow_move(i.actor,i.nonce,i.amount,i.reserve).map_err(E::Ledger)?;
        if i.reserve{book.holds.insert(key,hold);}else{book.holds.remove(&key);}
        Ok(())
    }
    pub fn blackchpok_escrow_hold(&self,actor:BlackChpokAccountId,reservation:u64)->Option<BlackChpokEscrowHold>{
        self.escrow.as_ref()?.holds.get(&(actor,reservation)).copied()
    }
}
pub const BLACKCHPOK_SETTLEMENT_DOMAIN:&[u8]=b"BLACKCHPOK:CHAIN:ESCROW-SETTLEMENT:v1\0";
const BLACKCHPOK_SETTLEMENT_MESSAGE_BYTES:usize=BLACKCHPOK_SETTLEMENT_DOMAIN.len()+48+32+32+32+32+48+48+8*6+16;
pub const BLACKCHPOK_SETTLEMENT_FRAME_BYTES:usize=BLACKCHPOK_SETTLEMENT_MESSAGE_BYTES+4*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
/// Fixed entire-hold payout. Receipt is an opaque randomized commitment,
/// never raw code or a plain digest of private material. Four signatures
/// attest exact terms; they cannot prove real computation or service quality.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokSettlement {
    pub scope:[u8;48],pub network:BlackChpokNetworkId,pub payer:BlackChpokAccountId,
    pub beneficiary:BlackChpokAccountId,pub auditor:BlackChpokAccountId,
    pub job:[u8;48],pub receipt:[u8;48],pub payer_epoch:u64,pub provider_epoch:u64,
    pub auditor_epoch:u64,pub nonce:u64,pub reservation:u64,pub expires:u64,pub amount:u128,
}
pub fn blackchpok_settlement_message(i:&BlackChpokSettlement)->Result<Vec<u8>,BlackChpokAdmissionError>{
    use BlackChpokAdmissionError as E;
    if i.scope==[0;48]||i.network==[0;32]||i.job==[0;48]||i.receipt==[0;48]
        ||[i.payer,i.beneficiary,i.auditor].contains(&[0;32])
        ||i.payer==i.beneficiary||i.payer==i.auditor||i.beneficiary==i.auditor
        ||i.payer_epoch==0||i.provider_epoch==0||i.auditor_epoch==0||i.expires==0||i.amount==0{
        return Err(E::InvalidEnvelope);
    }
    let mut b=BLACKCHPOK_SETTLEMENT_DOMAIN.to_vec();
    b.extend_from_slice(&i.scope);
    for field in [i.network,i.payer,i.beneficiary,i.auditor]{b.extend_from_slice(&field);}
    b.extend_from_slice(&i.job);b.extend_from_slice(&i.receipt);
    for v in [i.payer_epoch,i.provider_epoch,i.auditor_epoch,i.nonce,i.reservation,i.expires]{b.extend_from_slice(&v.to_be_bytes());}
    b.extend_from_slice(&i.amount.to_be_bytes());Ok(b)
}
pub fn blackchpok_settlement_envelope(i:&BlackChpokSettlement,
    signatures:&[[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];4])->Result<Vec<u8>,BlackChpokAdmissionError>{
    let mut b=blackchpok_settlement_message(i)?;
    for s in signatures{b.extend_from_slice(s);}Ok(b)
}
impl<V:BlackChpokReviewVerifier> BlackChpokReviewAdmission<V>{
    pub(super) fn blackchpok_apply_settlement(&mut self,bytes:&[u8])->Result<(),BlackChpokAdmissionError>{
        use BlackChpokAdmissionError as E;
        if bytes.len()!=BLACKCHPOK_SETTLEMENT_FRAME_BYTES{return Err(E::InvalidEnvelope);}
        let mut rest=bytes.strip_prefix(BLACKCHPOK_SETTLEMENT_DOMAIN).ok_or(E::InvalidEnvelope)?;
        let i=BlackChpokSettlement{
            scope:blackchpok_recovery_take(&mut rest)?,network:blackchpok_recovery_take(&mut rest)?,
            payer:blackchpok_recovery_take(&mut rest)?,beneficiary:blackchpok_recovery_take(&mut rest)?,
            auditor:blackchpok_recovery_take(&mut rest)?,job:blackchpok_recovery_take(&mut rest)?,receipt:blackchpok_recovery_take(&mut rest)?,
            payer_epoch:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            provider_epoch:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            auditor_epoch:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            nonce:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            reservation:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
            expires:u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),amount:u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        };
        let msg=blackchpok_settlement_message(&i)?;
        if i.scope!=self.protected_scope||i.network!=self.network||msg.as_slice()!=&bytes[..BLACKCHPOK_SETTLEMENT_MESSAGE_BYTES]{return Err(E::InvalidEnvelope);}
        let recovery=self.recovery.as_ref().ok_or(E::InvalidPins)?;
        if recovery.height>=i.expires{return Err(E::RecoveryHeight);}
        let book=self.escrow.as_mut().ok_or(E::InvalidEnvelope)?;
        let hold=book.holds.get(&(i.payer,i.reservation)).ok_or(E::InvalidEnvelope)?;
        if book.auditor!=Some(i.auditor)||hold.beneficiary!=i.beneficiary||hold.job!=i.job
            ||hold.expires!=i.expires||hold.amount!=i.amount||hold.created_at>=recovery.height {
            return Err(E::InvalidEnvelope);
        }
        let approvals=self.approvals.as_ref().ok_or(E::InvalidPins)?;
        for (actor,epoch) in [(i.payer,i.payer_epoch),(i.beneficiary,i.provider_epoch),(i.auditor,i.auditor_epoch)]{
            if recovery.pending.contains_key(&actor){return Err(E::RecoveryPending);}
            if approvals.get(&actor).ok_or(E::UnknownActor)?.0!=epoch{return Err(E::InvalidPolicyEpoch);}
        }
        let keys=[self.pins.get(&i.payer).ok_or(E::UnknownActor)?,&approvals.get(&i.payer).ok_or(E::UnknownActor)?.1,
            self.pins.get(&i.beneficiary).ok_or(E::UnknownActor)?,self.pins.get(&i.auditor).ok_or(E::UnknownActor)?];
        for key in keys{
            let sig=blackchpok_recovery_take::<BLACKCHPOK_ML_DSA_SIGNATURE_BYTES>(&mut rest)?;
            self.verifier.blackchpok_verify(key,&msg,&sig).map_err(E::Verification)?;
        }
        if !rest.is_empty(){return Err(E::InvalidEnvelope);}
        self.ledger.blackchpok_escrow_pay(i.payer,i.beneficiary,i.nonce,i.amount).map_err(E::Ledger)?;
        book.holds.remove(&(i.payer,i.reservation));Ok(())
    }
}
impl BlackChpokEscrowBook{
    pub(super) fn blackchpok_audit(&self,ledger:&BlackChpokLedger)->Result<(),BlackChpokLedgerError>{
        use BlackChpokLedgerError as E;let mut totals=BTreeMap::<BlackChpokAccountId,u128>::new();
        if self.holds.len()>BLACKCHPOK_ESCROW_MAX{return Err(E::Invariant);}
        for (&(actor,nonce),h) in &self.holds{
            if h.amount==0||h.job==[0;48]||h.created_at==0||h.expires<=h.created_at||actor==h.beneficiary||ledger.blackchpok_next_nonce(actor)<=nonce{return Err(E::Invariant);}
            let sum=totals.entry(actor).or_default();*sum=sum.checked_add(h.amount).ok_or(E::Overflow)?;
        }
        if totals!=ledger.native_locked{return Err(E::Invariant);} Ok(())
    }
    pub(super) fn blackchpok_visit(&self,visit:&mut impl FnMut(&[u8])){
        visit(&(self.holds.len() as u32).to_be_bytes());
        for (&(actor,nonce),h) in &self.holds{
            visit(&actor);visit(&nonce.to_be_bytes());visit(&h.beneficiary);visit(&h.job);visit(&h.expires.to_be_bytes());visit(&h.amount.to_be_bytes());
            if self.auditor.is_some(){visit(&h.created_at.to_be_bytes());}
        }
    }
}
