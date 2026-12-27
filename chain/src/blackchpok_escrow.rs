//! First-party BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ESCROW; STATE=IMPLEMENTED_UNVERIFIED
//! Explicit v7 synthetic reserve/refund only. No service payout authority.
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
pub struct BlackChpokEscrowHold{pub beneficiary:BlackChpokAccountId,pub job:[u8;48],pub expires:u64,pub amount:u128}
#[derive(Clone,Default)]
pub(super) struct BlackChpokEscrowBook {holds:BTreeMap<(BlackChpokAccountId,u64),BlackChpokEscrowHold>}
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
        let hold=BlackChpokEscrowHold{beneficiary:i.beneficiary,job:i.job,expires:i.expires,amount:i.amount};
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
impl BlackChpokEscrowBook{
    pub(super) fn blackchpok_audit(&self,ledger:&BlackChpokLedger)->Result<(),BlackChpokLedgerError>{
        use BlackChpokLedgerError as E;let mut totals=BTreeMap::<BlackChpokAccountId,u128>::new();
        if self.holds.len()>BLACKCHPOK_ESCROW_MAX{return Err(E::Invariant);}
        for (&(actor,nonce),h) in &self.holds{
            if h.amount==0||h.job==[0;48]||h.expires==0||actor==h.beneficiary||ledger.blackchpok_next_nonce(actor)<=nonce{return Err(E::Invariant);}
            let sum=totals.entry(actor).or_default();*sum=sum.checked_add(h.amount).ok_or(E::Overflow)?;
        }
        if totals!=ledger.native_locked{return Err(E::Invariant);} Ok(())
    }
    pub(super) fn blackchpok_visit(&self,visit:&mut impl FnMut(&[u8])){
        visit(&(self.holds.len() as u32).to_be_bytes());
        for (&(actor,nonce),h) in &self.holds{
            visit(&actor);visit(&nonce.to_be_bytes());visit(&h.beneficiary);visit(&h.job);visit(&h.expires.to_be_bytes());visit(&h.amount.to_be_bytes());
        }
    }
}
