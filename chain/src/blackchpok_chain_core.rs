//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHAIN-CORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: deterministic, bounded, in-memory multi-asset accounting.
//! INVARIANT: rejected operations leave state unchanged; native issuance is locked except within explicitly provisioned synthetic block review.
//! BOUNDARY: trusted execution input only, not signature verification or consensus.
//! HANDOFF: docs/blackchpok_handoff.md

#![forbid(unsafe_code)]
use std::collections::BTreeMap;

pub mod blackchpok_chain_codec;
pub mod blackchpok_chain_admission;
pub mod blackchpok_adaptive_shield;
pub mod blackchpok_chain_replay;
pub mod blackchpok_checkpoint_store;
pub mod blackchpok_gpu_fabric;

pub const BLACKCHPOK_NATIVE_MAX_WHOLE: u128 = 777_000_000;
pub type BlackChpokAccountId = [u8; 32];
pub type BlackChpokNetworkId = [u8; 32];

/// Internal ledger-scoped identity, NOT a final address or wire encoding.
/// A future authenticated protocol must bind network and canonical creation
/// identity to a vetted cryptographic digest before exposing public asset IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlackChpokAssetId {
    Native,
    Issued { creator: BlackChpokAccountId, nonce: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokLedgerError {
    InvalidNetwork,
    InvalidAccount,
    InvalidPrecision,
    InvalidLimits,
    InvalidSymbol,
    InvalidSupply,
    InvalidAmount,
    UnknownAsset,
    DuplicateAsset,
    InvalidNonce,
    Overflow,
    InsufficientBalance,
    SupplyCap,
    NativeSupplyLocked,
    MintForbidden,
    SameAccount,
    Capacity,
    Invariant,
}

/// Explicit local evaluation limits, not approved consensus constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokLedgerLimits {
    pub assets: u32,
    pub balances: u32,
    pub actors: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokAsset {
    pub symbol: String,
    pub decimals: u8,
    pub issuer: Option<BlackChpokAccountId>,
    pub maximum_issuance: u128,
    pub lifetime_issued: u128,
    pub burned: u128,
    pub mintable: bool,
}
impl BlackChpokAsset {
    pub fn blackchpok_circulating(&self) -> Result<u128, BlackChpokLedgerError> {
        self.lifetime_issued.checked_sub(self.burned).ok_or(BlackChpokLedgerError::Invariant)
    }
    fn blackchpok_issue(&mut self, amount: u128) -> Result<(), BlackChpokLedgerError> {
        if amount == 0 { return Err(BlackChpokLedgerError::InvalidAmount); }
        let total = self.lifetime_issued.checked_add(amount).ok_or(BlackChpokLedgerError::Overflow)?;
        if total > self.maximum_issuance { return Err(BlackChpokLedgerError::SupplyCap); }
        self.lifetime_issued = total;
        Ok(())
    }
    fn blackchpok_record_burn(&mut self, amount: u128) -> Result<(), BlackChpokLedgerError> {
        let burned = self.burned.checked_add(amount).ok_or(BlackChpokLedgerError::Overflow)?;
        if burned > self.lifetime_issued { return Err(BlackChpokLedgerError::Invariant); }
        self.burned = burned;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokSupplyPolicy {
    Fixed,
    Capped { maximum: u128 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlackChpokOperation {
    CreateAsset { symbol: String, decimals: u8, initial: u128, policy: BlackChpokSupplyPolicy },
    Transfer { asset: BlackChpokAssetId, recipient: BlackChpokAccountId, amount: u128 },
    Mint { asset: BlackChpokAssetId, recipient: BlackChpokAccountId, amount: u128 },
    Burn { asset: BlackChpokAssetId, amount: u128 },
}

/// An unsigned accounting request. The caller MUST establish signer authority
/// and bind every field to the authenticated transaction before invoking the
/// ledger in a future chain. This module must not be connected to untrusted
/// input or used to authorize payment. No production service consumes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokExecutionRequest {
    pub network: BlackChpokNetworkId,
    pub actor: BlackChpokAccountId,
    pub nonce: u64,
    pub operation: BlackChpokOperation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokExecutionReceipt {
    pub asset: BlackChpokAssetId,
    pub next_nonce: u64,
}

type BlackChpokBalanceKey = (BlackChpokAssetId, BlackChpokAccountId);
#[derive(Clone, Copy)]
struct BlackChpokBalanceChange {
    key: BlackChpokBalanceKey,
    value: u128,
}
struct BlackChpokChanges {
    asset: BlackChpokAssetId,
    record: Option<BlackChpokAsset>,
    balances: [Option<BlackChpokBalanceChange>; 2],
}

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Clone))]
pub struct BlackChpokLedger {
    network: BlackChpokNetworkId,
    limits: BlackChpokLedgerLimits,
    assets: BTreeMap<BlackChpokAssetId, BlackChpokAsset>,
    balances: BTreeMap<BlackChpokBalanceKey, u128>,
    nonces: BTreeMap<BlackChpokAccountId, u64>,
    native_review: bool,
    native_locked: BTreeMap<BlackChpokAccountId,u128>,
}

pub fn blackchpok_native_cap(decimals: u8) -> Result<u128, BlackChpokLedgerError> {
    let scale = 10u128.checked_pow(u32::from(decimals)).ok_or(BlackChpokLedgerError::InvalidPrecision)?;
    BLACKCHPOK_NATIVE_MAX_WHOLE.checked_mul(scale).ok_or(BlackChpokLedgerError::InvalidPrecision)
}

fn blackchpok_valid_account(account: &BlackChpokAccountId) -> bool { *account != [0; 32] }
fn blackchpok_valid_symbol(symbol: &str) -> bool {
    let bytes = symbol.as_bytes();
    (2..=12).contains(&bytes.len()) && bytes[0].is_ascii_uppercase()
        && bytes.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && symbol != "CHPOK"
}

impl BlackChpokLedger {
    /// No genesis allocation, native issuer, default precision or real keys.
    pub fn blackchpok_new(network: BlackChpokNetworkId, native_decimals: u8, limits: BlackChpokLedgerLimits)
        -> Result<Self, BlackChpokLedgerError>
    {
        use BlackChpokLedgerError as E;
        if network == [0; 32] { return Err(E::InvalidNetwork); }
        if limits.assets == 0 || limits.balances == 0 || limits.actors == 0 { return Err(E::InvalidLimits); }
        let native = BlackChpokAsset {
            symbol: String::from("CHPOK"), decimals: native_decimals, issuer: None,
            maximum_issuance: blackchpok_native_cap(native_decimals)?,
            lifetime_issued: 0, burned: 0, mintable: false,
        };
        let mut assets = BTreeMap::new();
        assets.insert(BlackChpokAssetId::Native, native);
        Ok(Self { network, limits, assets, balances: BTreeMap::new(), nonces: BTreeMap::new(), native_review: false, native_locked: BTreeMap::new() })
    }

    pub fn blackchpok_asset(&self, asset: BlackChpokAssetId) -> Option<&BlackChpokAsset> {
        self.assets.get(&asset)
    }
    pub fn blackchpok_balance(&self, asset: BlackChpokAssetId, account: BlackChpokAccountId) -> u128 {
        self.balances.get(&(asset, account)).copied().unwrap_or(0)
    }
    pub fn blackchpok_locked(&self, account: BlackChpokAccountId) -> u128 { self.native_locked.get(&account).copied().unwrap_or(0) }
    fn blackchpok_keep_slot(&self,key: BlackChpokBalanceKey) -> bool { key.0==BlackChpokAssetId::Native && self.native_locked.contains_key(&key.1) }
    pub fn blackchpok_next_nonce(&self, account: BlackChpokAccountId) -> u64 {
        self.nonces.get(&account).copied().unwrap_or(0)
    }

    fn blackchpok_record(&self, asset: BlackChpokAssetId) -> Result<&BlackChpokAsset, BlackChpokLedgerError> {
        self.assets.get(&asset).ok_or(BlackChpokLedgerError::UnknownAsset)
    }
    fn blackchpok_credit(&self, asset: BlackChpokAssetId, account: BlackChpokAccountId, amount: u128)
        -> Result<BlackChpokBalanceChange, BlackChpokLedgerError>
    {
        use BlackChpokLedgerError as E;
        if !blackchpok_valid_account(&account) { return Err(E::InvalidAccount); }
        let value = self.blackchpok_balance(asset, account).checked_add(amount).ok_or(E::Overflow)?;
        Ok(BlackChpokBalanceChange { key: (asset, account), value })
    }
    fn blackchpok_debit(&self, asset: BlackChpokAssetId, account: BlackChpokAccountId, amount: u128)
        -> Result<BlackChpokBalanceChange, BlackChpokLedgerError>
    {
        use BlackChpokLedgerError as E;
        if amount == 0 { return Err(E::InvalidAmount); }
        let value = self.blackchpok_balance(asset, account).checked_sub(amount).ok_or(E::InsufficientBalance)?;
        Ok(BlackChpokBalanceChange { key: (asset, account), value })
    }
    fn blackchpok_prepare(&self, request: &BlackChpokExecutionRequest, native_authorized: bool) -> Result<BlackChpokChanges, BlackChpokLedgerError> {
        use BlackChpokLedgerError as E;
        use BlackChpokOperation as O;
        let actor = request.actor;
        match &request.operation {
            O::CreateAsset { symbol, decimals, initial, policy } => {
                if !blackchpok_valid_symbol(symbol) { return Err(E::InvalidSymbol); }
                if 10u128.checked_pow(u32::from(*decimals)).is_none() { return Err(E::InvalidPrecision); }
                let asset = BlackChpokAssetId::Issued { creator: actor, nonce: request.nonce };
                if self.assets.contains_key(&asset) { return Err(E::DuplicateAsset); }
                if self.assets.len() >= self.limits.assets as usize { return Err(E::Capacity); }
                let (maximum, mintable) = match policy {
                    BlackChpokSupplyPolicy::Fixed => (*initial, false),
                    BlackChpokSupplyPolicy::Capped { maximum } => (*maximum, true),
                };
                if maximum == 0 || *initial > maximum { return Err(E::InvalidSupply); }
                let mut record = BlackChpokAsset { symbol: symbol.clone(), decimals: *decimals,
                    issuer: Some(actor), maximum_issuance: maximum, lifetime_issued: 0, burned: 0, mintable };
                let credit = if *initial == 0 { None } else {
                    record.blackchpok_issue(*initial)?;
                    Some(self.blackchpok_credit(asset, actor, *initial)?)
                };
                Ok(BlackChpokChanges { asset, record: Some(record), balances: [credit, None] })
            }
            O::Transfer { asset, recipient, amount } => {
                if *asset == BlackChpokAssetId::Native && self.native_review && !native_authorized {
                    return Err(E::NativeSupplyLocked);
                }
                self.blackchpok_record(*asset)?;
                if actor == *recipient { return Err(E::SameAccount); }
                let debit = self.blackchpok_debit(*asset, actor, *amount)?;
                let credit = self.blackchpok_credit(*asset, *recipient, *amount)?;
                Ok(BlackChpokChanges { asset: *asset, record: None, balances: [Some(debit), Some(credit)] })
            }
            O::Mint { asset, recipient, amount } => {
                let native = *asset == BlackChpokAssetId::Native;
                if native && !(self.native_review && native_authorized) { return Err(E::NativeSupplyLocked); }
                let mut record = self.blackchpok_record(*asset)?.clone();
                if !native && (!record.mintable || record.issuer != Some(actor)) { return Err(E::MintForbidden); }
                record.blackchpok_issue(*amount)?;
                let credit = self.blackchpok_credit(*asset, *recipient, *amount)?;
                Ok(BlackChpokChanges { asset: *asset, record: Some(record), balances: [Some(credit), None] })
            }
            O::Burn { asset, amount } => {
                if *asset == BlackChpokAssetId::Native && !(self.native_review && native_authorized) {
                    return Err(E::NativeSupplyLocked);
                }
                let mut record = self.blackchpok_record(*asset)?.clone();
                let debit = self.blackchpok_debit(*asset, actor, *amount)?;
                record.blackchpok_record_burn(*amount)?;
                Ok(BlackChpokChanges { asset: *asset, record: Some(record), balances: [Some(debit), None] })
            }
        }
    }

    /// Prepare every logical change before a trusted persistence hook.
    fn blackchpok_plan(&self, request: &BlackChpokExecutionRequest, native_authorized: bool)
        -> Result<(BlackChpokChanges, u64), BlackChpokLedgerError>
    {
        use BlackChpokLedgerError as E;
        if request.network != self.network { return Err(E::InvalidNetwork); }
        if !blackchpok_valid_account(&request.actor) { return Err(E::InvalidAccount); }
        if request.nonce != self.blackchpok_next_nonce(request.actor) { return Err(E::InvalidNonce); }
        let next_nonce = request.nonce.checked_add(1).ok_or(E::Overflow)?;
        if !self.nonces.contains_key(&request.actor) && self.nonces.len() >= self.limits.actors as usize {
            return Err(E::Capacity);
        }
        let changes = self.blackchpok_prepare(request, native_authorized)?;
        let mut projected = self.balances.len();
        // Count deletions before additions so a full-balance transfer can
        // replace one existing entry without exceeding the configured limit.
        for change in changes.balances.iter().flatten() {
            if change.value == 0 && !self.blackchpok_keep_slot(change.key) && self.balances.contains_key(&change.key) {
                projected = projected.checked_sub(1).ok_or(E::Invariant)?;
            }
        }
        for change in changes.balances.iter().flatten() {
            if change.value != 0 && !self.balances.contains_key(&change.key) {
                projected = projected.checked_add(1).ok_or(E::Overflow)?;
            }
        }
        if projected > self.limits.balances as usize { return Err(E::Capacity); }
        Ok((changes, next_nonce))
    }

    /// All logical failure paths occur before mutation. Only two balance
    /// entries can change per operation; no whole-ledger copy or full scan.
    /// OOM/process termination and durability are outside this in-memory API.
    pub fn blackchpok_apply(&mut self, request: &BlackChpokExecutionRequest)
        -> Result<BlackChpokExecutionReceipt, BlackChpokLedgerError>
    {
        let (changes, next_nonce) = self.blackchpok_plan(request, false)?;
        Ok(self.blackchpok_commit(request.actor, changes, next_nonce))
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TREASURY-TOKENOMICS; only the
    // protected block admission descendant may provision or authorize this
    // synthetic ledger. Public unsigned apply and WAL remain locked.
    fn blackchpok_initialize_native_review(&mut self, allocations: &[(BlackChpokAccountId, u128)],
        expected: u128) -> Result<(), BlackChpokLedgerError> {
        use BlackChpokLedgerError as E;
        if self.native_review || !self.balances.is_empty() || !self.nonces.is_empty()
            || self.assets.len() != 1 { return Err(E::Invariant); }
        if allocations.len() > self.limits.balances as usize || allocations.len() > self.limits.actors as usize {
            return Err(E::Capacity);
        }
        let mut native = self.blackchpok_record(BlackChpokAssetId::Native)?.clone();
        let mut previous = None;
        for &(actor, units) in allocations {
            if !blackchpok_valid_account(&actor) || previous.is_some_and(|old| old >= actor) {
                return Err(E::InvalidAccount);
            }
            native.blackchpok_issue(units)?;
            previous = Some(actor);
        }
        if native.lifetime_issued != expected { return Err(E::InvalidSupply); }
        // All entries validated before any mutation.
        for &(actor, units) in allocations {
            self.balances.insert((BlackChpokAssetId::Native, actor), units);
        }
        self.assets.insert(BlackChpokAssetId::Native, native);
        self.native_review = true;
        Ok(())
    }

    fn blackchpok_apply_native_review(&mut self, request: &BlackChpokExecutionRequest)
        -> Result<BlackChpokExecutionReceipt, BlackChpokLedgerError> {
        use BlackChpokOperation as O;
        if !self.native_review || !matches!(&request.operation,
            O::Transfer { asset: BlackChpokAssetId::Native, .. }
            | O::Mint { asset: BlackChpokAssetId::Native, .. }
            | O::Burn { asset: BlackChpokAssetId::Native, .. }) {
            return Err(BlackChpokLedgerError::NativeSupplyLocked);
        }
        let (changes, next_nonce) = self.blackchpok_plan(request, true)?;
        Ok(self.blackchpok_commit(request.actor, changes, next_nonce))
    }

    // BLACKCHPOK_AI: BOUNDARY=FEE-CONSERVATION. Bounded atomic native
    // debit and at most six distinct credit accounts; no mint, burn or
    // nonce consumption for the reward recipients.
    fn blackchpok_apply_fee_review(&mut self, request: &BlackChpokExecutionRequest,
        fee: u128, treasury: BlackChpokAccountId, reward_each: u128,
        rewards: &[BlackChpokAccountId;4]) -> Result<(), BlackChpokLedgerError> {
        use BlackChpokLedgerError as E;
        use BlackChpokOperation as O;
        let asset = BlackChpokAssetId::Native;
        if !self.native_review { return Err(E::NativeSupplyLocked); }
        let O::Transfer { asset: BlackChpokAssetId::Native, recipient, amount } = &request.operation
            else { return Err(E::NativeSupplyLocked); };
        if request.network != self.network { return Err(E::InvalidNetwork); }
        if !blackchpok_valid_account(&request.actor) || !blackchpok_valid_account(recipient)
            || !blackchpok_valid_account(&treasury) || rewards.iter().any(|r| !blackchpok_valid_account(r)) {
            return Err(E::InvalidAccount);
        }
        if request.actor == *recipient { return Err(E::SameAccount); }
        if *amount == 0 { return Err(E::InvalidAmount); }
        if request.nonce != self.blackchpok_next_nonce(request.actor) { return Err(E::InvalidNonce); }
        let next_nonce = request.nonce.checked_add(1).ok_or(E::Overflow)?;
        if !self.nonces.contains_key(&request.actor) && self.nonces.len() >= self.limits.actors as usize {
            return Err(E::Capacity);
        }
        let reward = reward_each.checked_mul(4).ok_or(E::Overflow)?;
        let retained = fee.checked_sub(reward).ok_or(E::InvalidAmount)?;
        let debit = amount.checked_add(fee).ok_or(E::Overflow)?;
        // Require the full debit up front, even if the payer also receives
        // a fixed reward or treasury credit. Aggregate aliases exactly.
        let mut changes = BTreeMap::new();
        changes.insert(request.actor, self.blackchpok_balance(asset,request.actor)
            .checked_sub(debit).ok_or(E::InsufficientBalance)?);
        for (account, units) in std::iter::once((*recipient,*amount))
            .chain(std::iter::once((treasury,retained)))
            .chain(rewards.iter().map(|&account| (account,reward_each))) {
            if units == 0 { continue; }
            let value = changes.entry(account).or_insert_with(|| self.blackchpok_balance(asset,account));
            *value = value.checked_add(units).ok_or(E::Overflow)?;
        }
        let mut projected = self.balances.len();
        for (&account,&value) in &changes {
            if value == 0 && !self.blackchpok_keep_slot((asset,account)) && self.balances.contains_key(&(asset,account)) {
                projected = projected.checked_sub(1).ok_or(E::Invariant)?;
            }
        }
        for (&account,&value) in &changes {
            if value != 0 && !self.balances.contains_key(&(asset,account)) {
                projected = projected.checked_add(1).ok_or(E::Overflow)?;
            }
        }
        if projected > self.limits.balances as usize { return Err(E::Capacity); }
        for (&account,&value) in &changes {
            if value == 0 && !self.blackchpok_keep_slot((asset,account)) { self.balances.remove(&(asset,account)); }
        }
        for (account,value) in changes {
            if value != 0 || self.blackchpok_keep_slot((asset,account)) { self.balances.insert((asset,account),value); }
        }
        self.nonces.insert(request.actor,next_nonce);
        Ok(())
    }

    // Reserve the payer's balance slot until refund, even when spendable is zero.
    fn blackchpok_escrow_move(&mut self,actor:BlackChpokAccountId,nonce:u64,amount:u128,reserve:bool)->Result<(),BlackChpokLedgerError>{
        use BlackChpokLedgerError as E;
        if !self.native_review || amount==0 || !blackchpok_valid_account(&actor){return Err(E::InvalidAmount);}
        if self.blackchpok_next_nonce(actor)!=nonce{return Err(E::InvalidNonce);}
        let next=nonce.checked_add(1).ok_or(E::Overflow)?;
        if !self.nonces.contains_key(&actor)&&self.nonces.len()>=self.limits.actors as usize{return Err(E::Capacity);}
        let key=(BlackChpokAssetId::Native,actor);
        let available=self.blackchpok_balance(key.0,actor); let locked=self.blackchpok_locked(actor);
        let (available,locked)=if reserve{(available.checked_sub(amount).ok_or(E::InsufficientBalance)?,locked.checked_add(amount).ok_or(E::Overflow)?)}else{(available.checked_add(amount).ok_or(E::Overflow)?,locked.checked_sub(amount).ok_or(E::Invariant)?)};
        if !self.balances.contains_key(&key){return Err(E::Invariant);}
        if locked==0{self.native_locked.remove(&actor);}else{self.native_locked.insert(actor,locked);}
        self.balances.insert(key,available); self.nonces.insert(actor,next); Ok(())
    }

    // Consume a previously locked amount, not available balance. All fallible
    // arithmetic and capacity checks precede mutation; no issue or burn.
    fn blackchpok_escrow_pay(&mut self,actor:BlackChpokAccountId,recipient:BlackChpokAccountId,
        nonce:u64,amount:u128)->Result<(),BlackChpokLedgerError>{
        use BlackChpokLedgerError as E;
        if !self.native_review || amount==0 || actor==recipient || !blackchpok_valid_account(&recipient){
            return Err(E::InvalidAmount);
        }
        if self.blackchpok_next_nonce(actor)!=nonce{return Err(E::InvalidNonce);}
        let next=nonce.checked_add(1).ok_or(E::Overflow)?;
        let asset=BlackChpokAssetId::Native;
        let locked=self.blackchpok_locked(actor).checked_sub(amount).ok_or(E::InsufficientBalance)?;
        let payer=(asset,actor);let payee=(asset,recipient);
        let available=self.balances.get(&payer).copied().ok_or(E::Invariant)?;
        let credit=self.blackchpok_balance(asset,recipient).checked_add(amount).ok_or(E::Overflow)?;
        let remove=locked==0&&available==0;
        let count=self.balances.len().checked_sub(remove as usize).ok_or(E::Invariant)?
            .checked_add((!self.balances.contains_key(&payee)) as usize).ok_or(E::Overflow)?;
        if count>self.limits.balances as usize{return Err(E::Capacity);}
        if locked==0{self.native_locked.remove(&actor);}else{self.native_locked.insert(actor,locked);}
        if remove{self.balances.remove(&payer);}
        self.balances.insert(payee,credit);self.nonces.insert(actor,next);Ok(())
    }

    // Nested Result separates ledger rejection from trusted hook failure.
    // The hook cannot access this exclusively borrowed ledger.
    fn blackchpok_apply_after<E>(
        &mut self, request: &BlackChpokExecutionRequest,
        before_commit: impl FnOnce() -> Result<(), E>,
    ) -> Result<Result<BlackChpokExecutionReceipt, E>, BlackChpokLedgerError> {
        let (changes, next_nonce) = self.blackchpok_plan(request, false)?;
        if let Err(error) = before_commit() { return Ok(Err(error)); }
        Ok(Ok(self.blackchpok_commit(request.actor, changes, next_nonce)))
    }

    fn blackchpok_commit(&mut self, actor: BlackChpokAccountId,
        changes: BlackChpokChanges, next_nonce: u64) -> BlackChpokExecutionReceipt {
        // BLACKCHPOK_AI: BOUNDARY=validated in-memory commit; no fallible
        // logical operations below this line. OOM/crash is still possible.
        for change in changes.balances.iter().flatten() {
            if change.value == 0 && !self.blackchpok_keep_slot(change.key) { self.balances.remove(&change.key); }
        }
        for change in changes.balances.iter().flatten() {
            if change.value != 0 || self.blackchpok_keep_slot(change.key) { self.balances.insert(change.key, change.value); }
        }
        if let Some(record) = changes.record { self.assets.insert(changes.asset, record); }
        self.nonces.insert(actor, next_nonce);
        BlackChpokExecutionReceipt { asset: changes.asset, next_nonce }
    }

    /// Explicit full audit for replay/checkpoint validation, not a per-tx scan.
    /// Arithmetic consistency is not evidence of signatures or finality.
    pub fn blackchpok_audit(&self) -> Result<(), BlackChpokLedgerError> {
        use BlackChpokLedgerError as E;
        if self.network == [0;32] || self.assets.len() > self.limits.assets as usize
            || self.balances.len() > self.limits.balances as usize
            || self.nonces.len() > self.limits.actors as usize { return Err(E::Invariant); }
        let native = self.blackchpok_record(BlackChpokAssetId::Native)?;
        if native.symbol != "CHPOK" || native.issuer.is_some() || native.mintable
            || native.maximum_issuance != blackchpok_native_cap(native.decimals)?
            || (!self.native_review && (native.lifetime_issued != 0 || native.burned != 0)) { return Err(E::Invariant); }
        let mut totals = BTreeMap::<BlackChpokAssetId, u128>::new();
        for (&(asset, account), &amount) in &self.balances {
            if !blackchpok_valid_account(&account) || (amount == 0 && !self.blackchpok_keep_slot((asset,account))) || !self.assets.contains_key(&asset) { return Err(E::Invariant); }
            let total = totals.entry(asset).or_insert(0);
            *total = total.checked_add(amount).ok_or(E::Overflow)?;
        }
        for (&account,&locked) in &self.native_locked {
            if !self.native_review || locked==0 || !self.balances.contains_key(&(BlackChpokAssetId::Native,account)) {return Err(E::Invariant);}
            let total=totals.entry(BlackChpokAssetId::Native).or_insert(0);
            *total=total.checked_add(locked).ok_or(E::Overflow)?;
        }
        for (&asset, record) in &self.assets {
            if record.maximum_issuance == 0 || record.lifetime_issued > record.maximum_issuance
                || record.blackchpok_circulating()? != totals.get(&asset).copied().unwrap_or(0) { return Err(E::Invariant); }
            if let BlackChpokAssetId::Issued { creator, nonce } = asset {
                if !blackchpok_valid_account(&creator) || record.issuer != Some(creator)
                    || !blackchpok_valid_symbol(&record.symbol)
                    || 10u128.checked_pow(u32::from(record.decimals)).is_none()
                    || self.blackchpok_next_nonce(creator) <= nonce
                    || (!record.mintable && record.lifetime_issued != record.maximum_issuance) { return Err(E::Invariant); }
            }
        }
        for (actor, nonce) in &self.nonces {
            if !blackchpok_valid_account(actor) || *nonce == 0 { return Err(E::Invariant); }
        }
        Ok(())
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use BlackChpokLedgerError as E;
    use BlackChpokOperation as O;
    const BLACKCHPOK_NET: BlackChpokNetworkId = [9;32];
    const BLACKCHPOK_A: BlackChpokAccountId = [1;32];
    const BLACKCHPOK_B: BlackChpokAccountId = [2;32];
    const BLACKCHPOK_C: BlackChpokAccountId = [3;32];
    fn blackchpok_ledger() -> BlackChpokLedger {
        BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET, 8, BlackChpokLedgerLimits { assets: 8, balances: 16, actors: 8 }).unwrap()
    }
    fn blackchpok_request(actor: BlackChpokAccountId, nonce: u64, operation: O) -> BlackChpokExecutionRequest {
        BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor, nonce, operation }
    }
    fn blackchpok_create(ledger: &mut BlackChpokLedger, policy: BlackChpokSupplyPolicy, initial: u128) -> BlackChpokAssetId {
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 0, O::CreateAsset { symbol: "TEST".into(), decimals: 2, initial, policy })).unwrap().asset
    }
    fn blackchpok_rejected(ledger: &mut BlackChpokLedger, request: BlackChpokExecutionRequest, error: E) {
        let before = ledger.clone();
        assert_eq!(ledger.blackchpok_apply(&request), Err(error));
        assert_eq!(*ledger, before);
        ledger.blackchpok_audit().unwrap();
    }
    #[test]
    fn blackchpok_native_cap_and_precision() {
        assert_eq!(blackchpok_native_cap(0), Ok(777_000_000));
        assert_eq!(blackchpok_native_cap(8), Ok(77_700_000_000_000_000));
        assert!(blackchpok_native_cap(29).is_ok());
        assert_eq!(blackchpok_native_cap(30), Err(E::InvalidPrecision));
        assert_eq!(blackchpok_native_cap(255), Err(E::InvalidPrecision));
    }
    #[test]
    fn blackchpok_constructor_rejects_invalid_inputs() {
        let limits = BlackChpokLedgerLimits { assets: 1, balances: 1, actors: 1 };
        assert_eq!(BlackChpokLedger::blackchpok_new([0;32], 8, limits), Err(E::InvalidNetwork));
        assert_eq!(BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET, 30, limits), Err(E::InvalidPrecision));
        assert_eq!(BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET, 8, BlackChpokLedgerLimits { assets: 0, ..limits }), Err(E::InvalidLimits));
    }
    #[test]
    fn blackchpok_native_supply_is_locked() {
        let mut ledger = blackchpok_ledger();
        assert_eq!(ledger.blackchpok_asset(BlackChpokAssetId::Native).unwrap().blackchpok_circulating(), Ok(0));
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::Mint { asset: BlackChpokAssetId::Native, recipient: BLACKCHPOK_A, amount: 1 }), E::NativeSupplyLocked);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::Burn { asset: BlackChpokAssetId::Native, amount: 1 }), E::NativeSupplyLocked);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::Transfer { asset: BlackChpokAssetId::Native, recipient: BLACKCHPOK_B, amount: 1 }), E::InsufficientBalance);
    }
    #[test]
    fn blackchpok_native_review_allocations_and_unsigned_paths_are_atomic() {
        let mut ledger = blackchpok_ledger();
        let before = ledger.clone();
        for (allocations, total) in [
            (vec![(BLACKCHPOK_A, 10), (BLACKCHPOK_A, 5)], 15),
            (vec![(BLACKCHPOK_B, 5), (BLACKCHPOK_A, 10)], 15),
            (vec![(BLACKCHPOK_A, 0)], 0),
            (vec![(BLACKCHPOK_A, 10)], 11),
            (vec![(BLACKCHPOK_A, u128::MAX)], u128::MAX),
        ] {
            assert!(ledger.blackchpok_initialize_native_review(&allocations,total).is_err());
            assert_eq!(ledger,before);
        }
        ledger.blackchpok_initialize_native_review(&[(BLACKCHPOK_A,10),(BLACKCHPOK_B,5)],15).unwrap();
        let asset = BlackChpokAssetId::Native;
        for operation in [O::Mint { asset, recipient:BLACKCHPOK_A, amount:1 },
            O::Transfer { asset, recipient:BLACKCHPOK_B, amount:1 }, O::Burn { asset, amount:1 }] {
            blackchpok_rejected(&mut ledger,blackchpok_request(BLACKCHPOK_A,0,operation),E::NativeSupplyLocked);
        }
        let request = blackchpok_request(BLACKCHPOK_A,0,O::Transfer { asset,recipient:BLACKCHPOK_B,amount:3 });
        ledger.blackchpok_apply_native_review(&request).unwrap();
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_A),7);
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_B),8);
        ledger.blackchpok_audit().unwrap();
    }
    #[test]
    fn blackchpok_escrow_payout_capacity_and_conservation(){
        let asset=BlackChpokAssetId::Native;
        let mut ledger=BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET,8,
            BlackChpokLedgerLimits{assets:1,balances:1,actors:8}).unwrap();
        ledger.blackchpok_initialize_native_review(&[(BLACKCHPOK_A,20)],20).unwrap();
        ledger.blackchpok_escrow_move(BLACKCHPOK_A,0,10,true).unwrap();
        let before=ledger.clone();
        assert_eq!(ledger.blackchpok_escrow_pay(BLACKCHPOK_A,BLACKCHPOK_B,1,10),Err(E::Capacity));
        assert_eq!(ledger,before);
        ledger.blackchpok_escrow_move(BLACKCHPOK_A,1,10,true).unwrap();
        ledger.blackchpok_escrow_pay(BLACKCHPOK_A,BLACKCHPOK_B,2,20).unwrap();
        assert_eq!(ledger.blackchpok_locked(BLACKCHPOK_A),0);
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_B),20);
        assert_eq!(ledger.blackchpok_next_nonce(BLACKCHPOK_A),3);
        let before=ledger.clone();
        assert!(ledger.blackchpok_escrow_pay(BLACKCHPOK_A,BLACKCHPOK_B,2,20).is_err());
        assert_eq!(ledger,before);ledger.blackchpok_audit().unwrap();
    }

    #[test]
    fn blackchpok_escrow_retains_refund_capacity() {
        let mut ledger=BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET,8,BlackChpokLedgerLimits{assets:1,balances:1,actors:8}).unwrap();
        ledger.blackchpok_initialize_native_review(&[(BLACKCHPOK_A,20)],20).unwrap();
        ledger.blackchpok_escrow_move(BLACKCHPOK_A,0,10,true).unwrap();
        let before=ledger.clone();
        assert_eq!(ledger.blackchpok_apply_native_review(&blackchpok_request(BLACKCHPOK_A,1,O::Transfer{
            asset:BlackChpokAssetId::Native,recipient:BLACKCHPOK_B,amount:10})),Err(E::Capacity));
        assert_eq!(ledger,before);
        ledger.blackchpok_escrow_move(BLACKCHPOK_A,1,10,true).unwrap();
        assert_eq!(ledger.blackchpok_balance(BlackChpokAssetId::Native,BLACKCHPOK_A),0);
        assert_eq!(ledger.blackchpok_locked(BLACKCHPOK_A),20);
        ledger.blackchpok_audit().unwrap();
        ledger.blackchpok_escrow_move(BLACKCHPOK_A,2,20,false).unwrap();
        assert_eq!(ledger.blackchpok_balance(BlackChpokAssetId::Native,BLACKCHPOK_A),20);
        assert_eq!(ledger.blackchpok_locked(BLACKCHPOK_A),0);
        ledger.blackchpok_audit().unwrap();
    }

    #[test]
    fn blackchpok_fee_debit_alias_capacity_and_conservation() {
        let mut ledger = blackchpok_ledger();
        let asset = BlackChpokAssetId::Native;
        let rewards = [BLACKCHPOK_A,[4;32],[5;32],[6;32]];
        ledger.blackchpok_initialize_native_review(&[(BLACKCHPOK_A,20)],20).unwrap();
        let request = |nonce,amount| blackchpok_request(BLACKCHPOK_A,nonce,
            O::Transfer { asset,recipient:BLACKCHPOK_B,amount });
        let before = ledger.clone();
        // Payer reward must not subsidize the required up-front debit.
        assert_eq!(ledger.blackchpok_apply_fee_review(&request(0,15),6,BLACKCHPOK_B,1,&rewards),Err(E::InsufficientBalance));
        assert_eq!(ledger,before);
        assert_eq!(ledger.blackchpok_apply_fee_review(&request(0,10),6,BLACKCHPOK_B,2,&rewards),Err(E::InvalidAmount));
        assert_eq!(ledger,before);
        assert_eq!(ledger.blackchpok_apply_fee_review(&request(0,u128::MAX),6,BLACKCHPOK_B,1,&rewards),Err(E::Overflow));
        assert_eq!(ledger,before);
        ledger.blackchpok_apply_fee_review(&request(0,14),6,BLACKCHPOK_B,1,&rewards).unwrap();
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_A),1);
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_B),16);
        for account in [[4;32],[5;32],[6;32]] { assert_eq!(ledger.blackchpok_balance(asset,account),1); }
        assert_eq!(ledger.blackchpok_next_nonce(BLACKCHPOK_A),1);
        assert_eq!(ledger.blackchpok_next_nonce(BLACKCHPOK_B),0);
        ledger.blackchpok_apply_fee_review(&request(1,1),0,BLACKCHPOK_B,0,&rewards).unwrap();
        assert_eq!(ledger.blackchpok_balance(asset,BLACKCHPOK_A),0);
        assert_eq!(ledger.blackchpok_asset(asset).unwrap().lifetime_issued,20);
        ledger.blackchpok_audit().unwrap();
        let mut small = BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET,8,
            BlackChpokLedgerLimits { assets:1,balances:2,actors:8 }).unwrap();
        small.blackchpok_initialize_native_review(&[(BLACKCHPOK_A,20)],20).unwrap();
        let before = small.clone();
        assert_eq!(small.blackchpok_apply_fee_review(&request(0,14),6,BLACKCHPOK_B,1,&rewards),Err(E::Capacity));
        assert_eq!(small,before);
    }

    #[test]
    fn blackchpok_supply_ceiling_does_not_reopen_after_burn() {
        let mut supply = blackchpok_ledger().blackchpok_asset(BlackChpokAssetId::Native).unwrap().clone();
        let cap = supply.maximum_issuance;
        supply.blackchpok_issue(cap).unwrap();
        supply.blackchpok_record_burn(1).unwrap();
        assert_eq!(supply.blackchpok_issue(1), Err(E::SupplyCap));
        assert_eq!(supply.blackchpok_circulating(), Ok(cap - 1));
    }
    #[test]
    fn blackchpok_fixed_asset_transfer_and_burn() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 100);
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient: BLACKCHPOK_B, amount: 30 })).unwrap();
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_B, 0, O::Burn { asset, amount: 5 })).unwrap();
        assert_eq!(ledger.blackchpok_balance(asset, BLACKCHPOK_A), 70);
        assert_eq!(ledger.blackchpok_balance(asset, BLACKCHPOK_B), 25);
        assert_eq!(ledger.blackchpok_asset(asset).unwrap().blackchpok_circulating(), Ok(95));
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 2, O::Mint { asset, recipient: BLACKCHPOK_A, amount: 1 }), E::MintForbidden);
    }
    #[test]
    fn blackchpok_capped_asset_issuer_and_lifetime_limit() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Capped { maximum: 100 }, 0);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_B, 0, O::Mint { asset, recipient: BLACKCHPOK_B, amount: 1 }), E::MintForbidden);
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 1, O::Mint { asset, recipient: BLACKCHPOK_B, amount: 100 })).unwrap();
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_B, 0, O::Burn { asset, amount: 10 })).unwrap();
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 2, O::Mint { asset, recipient: BLACKCHPOK_B, amount: 1 }), E::SupplyCap);
        assert_eq!(ledger.blackchpok_balance(asset, BLACKCHPOK_B), 90);
    }
    #[test]
    fn blackchpok_assets_have_independent_identity() {
        let mut ledger = blackchpok_ledger();
        let first = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 5);
        let second = ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 1, O::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 9, policy: BlackChpokSupplyPolicy::Fixed })).unwrap().asset;
        assert_ne!(first, second);
        assert_eq!(ledger.blackchpok_balance(first, BLACKCHPOK_A), 5);
        assert_eq!(ledger.blackchpok_balance(second, BLACKCHPOK_A), 9);
        ledger.blackchpok_audit().unwrap();
    }
    #[test]
    fn blackchpok_reserved_symbol_and_bad_metadata() {
        let mut ledger = blackchpok_ledger();
        for symbol in ["CHPOK", "chpok", "A", "A B", "ÄB", "123", "ABCDEFGHIJKLM"] {
            blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::CreateAsset {
                symbol: symbol.into(), decimals: 2, initial: 1, policy: BlackChpokSupplyPolicy::Fixed }), E::InvalidSymbol);
        }
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::CreateAsset {
            symbol: "TEST".into(), decimals: 39, initial: 1, policy: BlackChpokSupplyPolicy::Fixed }), E::InvalidPrecision);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 0, policy: BlackChpokSupplyPolicy::Fixed }), E::InvalidSupply);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 0, O::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 2, policy: BlackChpokSupplyPolicy::Capped { maximum: 1 } }), E::InvalidSupply);
    }
    #[test]
    fn blackchpok_replay_wrong_network_and_nonce_gap() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 100);
        let request = blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient: BLACKCHPOK_B, amount: 20 });
        let mut foreign = request.clone(); foreign.network = [8;32];
        blackchpok_rejected(&mut ledger, foreign, E::InvalidNetwork);
        let mut gap = request.clone(); gap.nonce = 2;
        blackchpok_rejected(&mut ledger, gap, E::InvalidNonce);
        ledger.blackchpok_apply(&request).unwrap();
        blackchpok_rejected(&mut ledger, request, E::InvalidNonce);
    }
    #[test]
    fn blackchpok_bad_transfers_are_atomic() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 5);
        for (recipient, amount, error) in [(BLACKCHPOK_B, 6, E::InsufficientBalance), (BLACKCHPOK_B, 0, E::InvalidAmount),
            (BLACKCHPOK_A, 1, E::SameAccount), ([0;32], 1, E::InvalidAccount)] {
            blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient, amount }), error);
        }
        blackchpok_rejected(&mut ledger, blackchpok_request([0;32], 0, O::Burn { asset, amount: 1 }), E::InvalidAccount);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 1, O::Transfer {
            asset: BlackChpokAssetId::Issued { creator: BLACKCHPOK_C, nonce: 7 }, recipient: BLACKCHPOK_B, amount: 1 }), E::UnknownAsset);
    }
    #[test]
    fn blackchpok_balance_capacity_preserves_full_transfer() {
        let mut ledger = BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET, 8,
            BlackChpokLedgerLimits { assets: 2, balances: 1, actors: 2 }).unwrap();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 5);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient: BLACKCHPOK_B, amount: 1 }), E::Capacity);
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient: BLACKCHPOK_B, amount: 5 })).unwrap();
        assert_eq!(ledger.balances.len(), 1);
        assert_eq!(ledger.blackchpok_balance(asset, BLACKCHPOK_B), 5);
        ledger.blackchpok_audit().unwrap();
    }
    #[test]
    fn blackchpok_registry_and_actor_capacity() {
        let mut ledger = BlackChpokLedger::blackchpok_new(BLACKCHPOK_NET, 8,
            BlackChpokLedgerLimits { assets: 2, balances: 4, actors: 1 }).unwrap();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 5);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 1, O::CreateAsset {
            symbol: "NEXT".into(), decimals: 0, initial: 1, policy: BlackChpokSupplyPolicy::Fixed }), E::Capacity);
        ledger.blackchpok_apply(&blackchpok_request(BLACKCHPOK_A, 1, O::Transfer { asset, recipient: BLACKCHPOK_B, amount: 2 })).unwrap();
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_B, 0, O::Burn { asset, amount: 1 }), E::Capacity);
    }
    #[test]
    fn blackchpok_overflow_and_nonce_exhaustion() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Capped { maximum: u128::MAX }, u128::MAX);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, 1, O::Mint { asset, recipient: BLACKCHPOK_A, amount: 1 }), E::Overflow);
        ledger.nonces.insert(BLACKCHPOK_A, u64::MAX);
        blackchpok_rejected(&mut ledger, blackchpok_request(BLACKCHPOK_A, u64::MAX, O::Burn { asset, amount: 1 }), E::Overflow);
    }
    #[test]
    fn blackchpok_deterministic_replay_and_conservation() {
        let mut left = blackchpok_ledger();
        let mut right = blackchpok_ledger();
        let asset = blackchpok_create(&mut left, BlackChpokSupplyPolicy::Fixed, 1000);
        assert_eq!(asset, blackchpok_create(&mut right, BlackChpokSupplyPolicy::Fixed, 1000));
        let mut random = 42u64;
        let accounts = [BLACKCHPOK_A, BLACKCHPOK_B, BLACKCHPOK_C];
        for _ in 0..10000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let actor = accounts[(random % 3) as usize];
            let recipient = accounts[((random >> 16) % 3) as usize];
            let amount = u128::from((random >> 32) % 31);
            let request = blackchpok_request(actor, left.blackchpok_next_nonce(actor), O::Transfer { asset, recipient, amount });
            let before = left.clone();
            let outcome = left.blackchpok_apply(&request);
            assert_eq!(outcome, right.blackchpok_apply(&request));
            if outcome.is_err() { assert_eq!(left, before); }
            assert_eq!(left, right);
            left.blackchpok_audit().unwrap();
        }
        assert_eq!(left.blackchpok_asset(asset).unwrap().blackchpok_circulating(), Ok(1000));
    }
    #[test]
    fn blackchpok_audit_rejects_corrupt_state() {
        let mut ledger = blackchpok_ledger();
        let asset = blackchpok_create(&mut ledger, BlackChpokSupplyPolicy::Fixed, 100);
        ledger.balances.insert((asset, BLACKCHPOK_A), 101);
        assert_eq!(ledger.blackchpok_audit(), Err(E::Invariant));
    }
}
