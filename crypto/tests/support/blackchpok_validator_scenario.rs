//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VALIDATOR-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: same two-block acceptance scenario across pipe and isolated TLS processes.
//! BOUNDARY: synthetic keys and state; trusted fixture orchestration only.
//! HANDOFF: docs/blackchpok_handoff.md
use aws_lc_rs::{digest::{digest, SHA384}, signature::{KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING}};
use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokOperation,
    BlackChpokSupplyPolicy, blackchpok_chain_admission::{blackchpok_review_envelope, blackchpok_review_message,
        blackchpok_protected_message, blackchpok_protected_envelope}};
use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::BlackChpokCommitVote,
    blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseValue, BlackChpokPhaseVotes, BlackChpokVotePhase},
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver},
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokPhaseReview},
    blackchpok_proposal_exchange::BlackChpokProposalFrame};
use crate::{blackchpok_archive_child, blackchpok_review_bootstrap, blackchpok_validator_protocol::*};

pub(crate) trait BlackChpokValidatorHarness {
    fn blackchpok_receive(&mut self) -> Vec<u8>;
    fn blackchpok_request(&mut self, bytes: Vec<u8>) -> Vec<u8>;
    fn blackchpok_floor(&self) -> &[u8];
    fn blackchpok_retain(&mut self, floor: Vec<u8>);
    fn blackchpok_stop(&mut self);
    fn blackchpok_command(&mut self, command: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![command];
        bytes.extend_from_slice(self.blackchpok_floor());
        bytes.extend_from_slice(payload);
        self.blackchpok_request(bytes)
    }
}

fn blackchpok_key() -> PqdsaKeyPair { PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap() }
fn blackchpok_public(key: &PqdsaKeyPair) -> [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
    key.public_key().as_ref().try_into().unwrap()
}
fn blackchpok_sign(key: &PqdsaKeyPair, message: &[u8]) -> [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
    let mut signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    assert_eq!(key.sign(message, &mut signature).unwrap(), signature.len());
    signature
}
/// Shared synthetic genesis fixture; private keys never enter the config.
pub(crate) fn blackchpok_scenario_config(actor: &PqdsaKeyPair, device: Option<&PqdsaKeyPair>,
    validators: &[[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]]) -> Vec<u8> {
    let mut config = blackchpok_archive_child::blackchpok_config_public(&blackchpok_public(actor), validators);
    if let Some(device) = device {
        let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
        assert!(config.starts_with(domain));
        config[domain.len()-2] = b'2';
        config.extend_from_slice(&blackchpok_public(device));
    }
    config
}

/// Explicit recoverable synthetic genesis; the original v1/v2 helper
/// remains byte-for-byte compatible. Keep delay and actor key order canonical.
pub(crate) fn blackchpok_scenario_recoverable_config(actor: &PqdsaKeyPair, device: &PqdsaKeyPair,
    offline: &PqdsaKeyPair, validators: &[[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]]) -> Vec<u8> {
    let mut config = blackchpok_scenario_config(actor, Some(device), validators);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v2\0";
    assert!(config.starts_with(domain));
    config[domain.len()-2] = b'3';
    let delay_offset = domain.len() + 32 + 8 + 48 + 1 + 12 + 4;
    drop(config.splice(delay_offset..delay_offset, 2u64.to_be_bytes()));
    config.extend_from_slice(&blackchpok_public(offline));
    config
}

/// Shared canonical v4/v5 synthetic fixture; exactly the previous v4 values.
pub(crate) fn blackchpok_scenario_treasury_config(
    owner: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    treasury: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    member: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    validators: &[[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]], governed: bool,
) -> Vec<u8> {
    let mut config = blackchpok_scenario_recoverable_config(owner.0,owner.1,owner.2,validators);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v3\0";
    assert!(config.starts_with(domain));
    config[domain.len()-2] = if governed { b'5' } else { b'4' };
    let offset = domain.len() + 32 + 8 + 48 + 1 + 12 + 4;
    config[offset-2..offset].copy_from_slice(&3u16.to_be_bytes());
    let mut policy = Vec::new();
    policy.extend_from_slice(&[1;32]);
    policy.extend_from_slice(&[2;32]);
    policy.extend_from_slice(&115u128.to_be_bytes());
    policy.extend_from_slice(&500u128.to_be_bytes());
    policy.extend_from_slice(&100u128.to_be_bytes());
    policy.extend_from_slice(&7u64.to_be_bytes());
    policy.extend_from_slice(&3u16.to_be_bytes());
    for (actor,units) in [([1;32],10u128),([2;32],100),([3;32],5)] {
        policy.extend_from_slice(&actor);
        policy.extend_from_slice(&units.to_be_bytes());
    }
    drop(config.splice(offset+8..offset+8,policy));
    for (actor,keys) in [([2;32],treasury),([3;32],member)] {
        config.extend_from_slice(&actor);
        config.extend_from_slice(&blackchpok_public(keys.0));
        config.extend_from_slice(&blackchpok_public(keys.1));
        config.extend_from_slice(&blackchpok_public(keys.2));
    }
    config
}

pub(crate) fn blackchpok_scenario_fee_config(
    owner: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    treasury: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    member: (&PqdsaKeyPair,&PqdsaKeyPair,&PqdsaKeyPair),
    validators: &[[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]],
    rewards: &[(PqdsaKeyPair,PqdsaKeyPair,PqdsaKeyPair)],
) -> Vec<u8> {
    assert_eq!(rewards.len(),4);
    let mut config = blackchpok_scenario_treasury_config(owner,treasury,member,validators,true);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v5\0";
    config[domain.len()-2] = b'6';
    let limits = domain.len()+32+8+48+1;
    config[limits+4..limits+8].copy_from_slice(&16u32.to_be_bytes());
    config[limits+8..limits+12].copy_from_slice(&8u32.to_be_bytes());
    let offset = limits+12+4;
    config[offset-2..offset].copy_from_slice(&7u16.to_be_bytes());
    let mut fee = 6u128.to_be_bytes().to_vec();
    fee.extend_from_slice(&1u128.to_be_bytes());
    for i in 4..=7 { fee.extend_from_slice(&[i;32]); }
    let at = offset+8+120+2+3*48;
    drop(config.splice(at..at,fee));
    for (i,keys) in rewards.iter().enumerate() {
        config.extend_from_slice(&[(i+4) as u8;32]);
        config.extend_from_slice(&blackchpok_public(&keys.0));
        config.extend_from_slice(&blackchpok_public(&keys.1));
        config.extend_from_slice(&blackchpok_public(&keys.2));
    }
    config
}

pub(crate) fn blackchpok_scenario_fees(scope: [u8;48],
    owner: (&PqdsaKeyPair,&PqdsaKeyPair), treasury: (&PqdsaKeyPair,&PqdsaKeyPair))
    -> BlackChpokEconomicScenario {
    use blackchpok_chain_core::blackchpok_chain_admission::{
        BlackChpokEconomicAction as A, BlackChpokEconomicIntent, BlackChpokFeeSchedule,
        blackchpok_fee_policy_message,blackchpok_fee_policy_envelope,
        blackchpok_fee_transfer_message,blackchpok_fee_transfer_envelope,
        blackchpok_governed_mint_message,blackchpok_governed_mint_envelope,
        blackchpok_economic_message,blackchpok_economic_envelope,
    };
    let asset = BlackChpokAssetId::Native;
    let transfer = |keys: (&PqdsaKeyPair,&PqdsaKeyPair),actor,nonce,revision,expires,recipient,amount,fee| {
        let request = BlackChpokExecutionRequest { network:[9;32],actor,nonce,
            operation:BlackChpokOperation::Transfer { asset,recipient,amount } };
        let message = blackchpok_fee_transfer_message(scope,&request,1,revision,expires,fee).unwrap();
        blackchpok_fee_transfer_envelope(scope,&request,1,revision,expires,fee,
            &blackchpok_sign(keys.0,&message),&blackchpok_sign(keys.1,&message)).unwrap()
    };
    let send = |nonce,revision,expires,recipient,amount,fee| transfer(owner,[1;32],nonce,revision,expires,recipient,amount,fee);
    let policy = |nonce,revision,height,activation,action,valid_through| BlackChpokEconomicIntent {
        scope,network:[9;32],actor:[1;32],epoch:1,nonce,revision,height,activation,action,
        lifetime_budget:500,block_budget:100,valid_through,
    };
    let change = |keys: (&PqdsaKeyPair,&PqdsaKeyPair),intent:&BlackChpokEconomicIntent,fee,reward_each| {
        let schedule = BlackChpokFeeSchedule { fee,reward_each };
        let message = blackchpok_fee_policy_message(intent,schedule).unwrap();
        blackchpok_fee_policy_envelope(intent,schedule,&blackchpok_sign(keys.0,&message),&blackchpok_sign(keys.1,&message)).unwrap()
    };
    let first = policy(0,1,2,4,A::Propose,7);
    let second = policy(4,2,6,8,A::Propose,12);
    let cancel = BlackChpokEconomicIntent { nonce:5,height:7,action:A::Cancel,..second };
    let mint_request = BlackChpokExecutionRequest { network:[9;32],actor:[1;32],nonce:3,
        operation:BlackChpokOperation::Mint { asset,recipient:[1;32],amount:50 } };
    let mint_message = blackchpok_governed_mint_message(scope,&mint_request,1,2,7).unwrap();
    let mint = blackchpok_governed_mint_envelope(scope,&mint_request,1,2,7,
        &blackchpok_sign(owner.0,&mint_message),&blackchpok_sign(owner.1,&mint_message)).unwrap();
    let legacy = blackchpok_scenario_protected_actor(owner.0,owner.1,scope,[1;32],1,1,
        BlackChpokOperation::Transfer { asset,recipient:[3;32],amount:1 });
    let old_message = blackchpok_economic_message(&first).unwrap();
    let old_policy = blackchpok_economic_envelope(&first,&blackchpok_sign(owner.0,&old_message),
        &blackchpok_sign(owner.1,&old_message)).unwrap();
    let frames = vec![
        transfer(treasury,[2;32],0,1,1,[1;32],20,6),
        change(owner,&first,10,2),
        send(1,1,3,[3;32],10,6),
        send(2,2,4,[3;32],4,10),
        mint,
        change(owner,&second,0,0),
        change(owner,&cancel,0,0),
        send(6,2,8,[4;32],5,10),
        blackchpok_scenario_protected_actor(owner.0,owner.1,scope,[1;32],1,7,
            BlackChpokOperation::Burn { asset,amount:5 }),
    ];
    let invalids = vec![
        vec![transfer(treasury,[2;32],0,1,1,[1;32],20,5),
            transfer(treasury,[2;32],0,1,1,[1;32],95,6)],
        vec![change(owner,&first,10,3),change((owner.0,owner.0),&first,10,2),old_policy],
        vec![send(1,2,3,[3;32],10,10),send(1,1,2,[3;32],10,6),legacy],
        vec![send(2,1,4,[3;32],4,6),send(2,2,4,[3;32],5,10),send(2,2,4,[3;32],4,9)],
        vec![send(3,2,5,[3;32],1,10)],
        vec![change(owner,&second,0,1),change(treasury,&second,0,0)],
        vec![change(owner,&cancel,10,2),frames[5].clone()],
        vec![send(6,2,8,[4;32],5,0),send(6,2,7,[4;32],5,10),
            send(6,2,8,[1;32],1,10),send(6,2,8,[8;32],1,10)],
        vec![frames[7].clone(),send(7,2,9,[3;32],31,10)],
    ];
    BlackChpokEconomicScenario { frames,invalids,expected:vec![([1;32],30),([2;32],82),([3;32],19),
        ([4;32],11),([5;32],6),([6;32],6),([7;32],6)],issued:165,burned:5 }
}

pub(crate) struct BlackChpokEconomicScenario {
    pub frames: Vec<Vec<u8>>,
    pub invalids: Vec<Vec<Vec<u8>>>,
    pub expected: Vec<([u8;32],u128)>,
    pub issued: u128,
    pub burned: u128,
}

pub(crate) fn blackchpok_scenario_economic(scope: [u8;48],
    owner: (&PqdsaKeyPair,&PqdsaKeyPair), treasury: (&PqdsaKeyPair,&PqdsaKeyPair))
    -> BlackChpokEconomicScenario {
    use blackchpok_chain_core::blackchpok_chain_admission::{
        BlackChpokEconomicAction as A, BlackChpokEconomicIntent,
        blackchpok_economic_message, blackchpok_economic_envelope,
        blackchpok_governed_mint_message, blackchpok_governed_mint_envelope,
    };
    let asset = BlackChpokAssetId::Native;
    let mint = |p: &PqdsaKeyPair,a: &PqdsaKeyPair,nonce,revision,expires,recipient,amount| {
        let request = BlackChpokExecutionRequest { network:[9;32],actor:[1;32],nonce,
            operation:BlackChpokOperation::Mint { asset,recipient,amount } };
        let message = blackchpok_governed_mint_message(scope,&request,1,revision,expires).unwrap();
        blackchpok_governed_mint_envelope(scope,&request,1,revision,expires,
            &blackchpok_sign(p,&message),&blackchpok_sign(a,&message)).unwrap()
    };
    let owner_mint = |nonce,revision,expires,recipient,amount| mint(owner.0,owner.1,nonce,revision,expires,recipient,amount);
    let policy = |nonce,revision,height,activation,action,lifetime_budget,block_budget,valid_through| BlackChpokEconomicIntent {
        scope,network:[9;32],actor:[1;32],epoch:1,nonce,revision,height,activation,action,
        lifetime_budget,block_budget,valid_through,
    };
    let signed = |p: &PqdsaKeyPair,a: &PqdsaKeyPair,intent: &BlackChpokEconomicIntent| {
        let message = blackchpok_economic_message(intent).unwrap();
        blackchpok_economic_envelope(intent,&blackchpok_sign(p,&message),&blackchpok_sign(a,&message)).unwrap()
    };
    let signed_owner = |intent: &BlackChpokEconomicIntent| signed(owner.0,owner.1,intent);
    let lower = policy(0,1,2,4,A::Propose,150,25,9);
    let raise = policy(3,2,5,7,A::Propose,200,30,12);
    let cancel = BlackChpokEconomicIntent { nonce:4,height:6,action:A::Cancel,..raise };
    let retry = policy(5,2,7,9,A::Propose,200,30,12);
    let legacy = blackchpok_scenario_protected_actor(owner.0,owner.1,scope,[1;32],1,1,
        BlackChpokOperation::Mint { asset,recipient:[1;32],amount:20 });
    let mut tampered = owner_mint(7,3,12,[3;32],30);
    *tampered.last_mut().unwrap() ^= 1;
    let frames = vec![
        blackchpok_scenario_protected_actor(treasury.0,treasury.1,scope,[2;32],1,0,
            BlackChpokOperation::Transfer { asset,recipient:[1;32],amount:20 }),
        signed_owner(&lower),
        owner_mint(1,1,7,[1;32],20),
        owner_mint(2,2,9,[2;32],15),
        signed_owner(&raise),
        signed_owner(&cancel),
        signed_owner(&retry),
        blackchpok_scenario_protected_actor(owner.0,owner.1,scope,[1;32],1,6,
            BlackChpokOperation::Burn { asset,amount:5 }),
        owner_mint(7,3,12,[3;32],30),
    ];
    let invalids = vec![
        vec![owner_mint(0,1,7,[1;32],1)],
        vec![signed_owner(&BlackChpokEconomicIntent { lifetime_budget:blackchpok_chain_core::blackchpok_native_cap(8).unwrap()+1,..lower }),
            signed(owner.0,owner.0,&lower),
            signed(treasury.0,treasury.1,&BlackChpokEconomicIntent { actor:[2;32],nonce:1,..lower }),
            signed_owner(&BlackChpokEconomicIntent { scope:[8;48],..lower }),
            signed_owner(&BlackChpokEconomicIntent { activation:3,..lower }),
            signed_owner(&BlackChpokEconomicIntent { lifetime_budget:114,..lower })],
        vec![owner_mint(1,1,7,[1;32],36),legacy,frames[1].clone(),
            signed_owner(&policy(1,1,3,5,A::Propose,200,30,12))],
        vec![owner_mint(2,1,7,[2;32],15),owner_mint(2,2,3,[2;32],15),
            owner_mint(2,2,9,[2;32],26)],
        vec![signed_owner(&BlackChpokEconomicIntent { revision:1,..raise })],
        vec![signed_owner(&BlackChpokEconomicIntent { lifetime_budget:201,..cancel }),
            signed(owner.0,owner.0,&cancel)],
        vec![frames[5].clone(),owner_mint(5,3,9,[1;32],1)],
        vec![owner_mint(6,2,9,[1;32],1)],
        vec![owner_mint(7,2,9,[3;32],30),owner_mint(7,3,8,[3;32],30),
            owner_mint(7,3,13,[3;32],30),owner_mint(7,3,12,[3;32],31),tampered],
    ];
    BlackChpokEconomicScenario { frames,invalids,expected:vec![([1;32],45),([2;32],95),([3;32],35)],
        issued:180,burned:5 }
}

pub(crate) fn blackchpok_scenario_protected_epoch(actor: &PqdsaKeyPair, device: &PqdsaKeyPair,
    scope: [u8;48], epoch: u64, nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
    blackchpok_scenario_protected_actor(actor, device, scope, [1;32], epoch, nonce, operation)
}

pub(crate) fn blackchpok_scenario_protected_actor(actor: &PqdsaKeyPair, device: &PqdsaKeyPair,
    scope: [u8;48], account: [u8;32], epoch: u64, nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
    let request = BlackChpokExecutionRequest { network: [9;32], actor: account, nonce, operation };
    let message = blackchpok_protected_message(scope, &request, epoch).unwrap();
    blackchpok_protected_envelope(scope, &request, epoch, &blackchpok_sign(actor, &message),
        &blackchpok_sign(device, &message)).unwrap()
}

pub(crate) fn blackchpok_scenario_recovery(intent: &blackchpok_chain_core::blackchpok_chain_admission::BlackChpokRecoveryIntent,
    signers: &[&PqdsaKeyPair]) -> Vec<u8> {
    use blackchpok_chain_core::blackchpok_chain_admission::{blackchpok_recovery_message, blackchpok_recovery_envelope};
    let message = blackchpok_recovery_message(intent).unwrap();
    let signatures: Vec<_> = signers.iter().map(|key| blackchpok_sign(key, &message)).collect();
    blackchpok_recovery_envelope(intent, &signatures).unwrap()
}

pub(crate) fn blackchpok_scenario_frame(actor: &PqdsaKeyPair, device: Option<&PqdsaKeyPair>,
    scope: [u8;48], nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
    let request = BlackChpokExecutionRequest { network: [9; 32], actor: [1; 32], nonce, operation };
    if let Some(device) = device {
        blackchpok_scenario_protected_epoch(actor, device, scope, 1, nonce, request.operation)
    } else {
        let signature = blackchpok_sign(actor, &blackchpok_review_message(&request).unwrap());
        blackchpok_review_envelope(&request, &signature).unwrap()
    }
}
fn blackchpok_child_certificate(nodes: &mut [impl BlackChpokValidatorHarness], blocks: &BlackChpokReviewBlocks,
    phase: BlackChpokVotePhase, value: BlackChpokPhaseValue) -> Vec<u8> {
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
    let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
    for (index, node) in nodes.iter_mut().enumerate() {
        let bytes = node.blackchpok_command(BLACKCHPOK_SIGN, &[]);
        assert_eq!(bytes.len(), 2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);
        let observed = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        assert_eq!(observed, index as u16);
        votes.blackchpok_submit(value, BlackChpokCommitVote {
            index: observed, signature: bytes[2..].try_into().unwrap(),
        }).unwrap();
        if index < 2 { assert!(votes.blackchpok_certificate(value).is_err()); }
    }
    votes.blackchpok_certificate(value).unwrap()
}

pub(crate) fn blackchpok_run_scenario(nodes: &mut [impl BlackChpokValidatorHarness],
    archive: &std::path::Path, anchor: &std::path::Path, protected: bool) {
    assert_eq!(nodes.len(), 3);
    let actor = blackchpok_key();
    let device = protected.then(blackchpok_key);
    let mut public: Vec<[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]> = nodes.iter_mut()
        .map(|node| node.blackchpok_receive().try_into().unwrap()).collect();
    // Fourth member is offline; no fourth signature is produced.
    let offline = blackchpok_key();
    public.push(blackchpok_public(&offline));
    drop(offline);
    let config = blackchpok_scenario_config(&actor, device.as_ref(), &public);
    let hash: [u8; 48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
    let mut request = vec![BLACKCHPOK_INIT];
    request.extend_from_slice(&hash);
    request.extend_from_slice(&config);
    let mut reference = BlackChpokPhaseReview::blackchpok_new(
        blackchpok_review_bootstrap::blackchpok_genesis(&config, hash, None).unwrap()).unwrap();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(archive, anchor,
        blackchpok_review_bootstrap::blackchpok_genesis(&config, hash, None).unwrap()).unwrap();
    for node in nodes.iter_mut() {
        let floor = node.blackchpok_request(request.clone());
        node.blackchpok_retain(floor);
    }
    let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
    let operations = [
        BlackChpokOperation::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed },
        BlackChpokOperation::Transfer { asset, recipient: [2; 32], amount: 30 },
    ];
    for (height, operation) in operations.into_iter().enumerate() {
        let frame = blackchpok_scenario_frame(&actor, device.as_ref(), hash, height as u64, operation.clone());
        let blocks = reference.blackchpok_blocks();
        if let Some(device) = device.as_ref() {
            let legacy = blackchpok_scenario_frame(&actor, None, hash, height as u64, operation.clone());
            let mut bad = frame.clone();
            *bad.last_mut().unwrap() ^= 1;
            let foreign = blackchpok_scenario_frame(&actor, Some(device), [6;48], height as u64, operation.clone());
            // Both signatures may be genuine yet for another genesis.
            let request = BlackChpokExecutionRequest { network: [9;32], actor: [1;32],
                nonce: height as u64, operation: operation.clone() };
            let message = blackchpok_protected_message(hash, &request, 1).unwrap();
            let same_key = blackchpok_protected_envelope(hash, &request, 1,
                &blackchpok_sign(&actor, &message), &blackchpok_sign(&actor, &message)).unwrap();
            let old = nodes[height].blackchpok_floor().to_vec();
            for invalid in [&legacy[..], &bad[..], &foreign[..], &same_key[..]] {
                assert_eq!(nodes[height].blackchpok_command(BLACKCHPOK_PROPOSE, invalid), vec![BLACKCHPOK_REJECTED]);
                assert_eq!(nodes[height].blackchpok_floor(), old.as_slice());
                assert!(blocks.blackchpok_propose(&[invalid]).is_err());
            }
        }
        let encoded = nodes[height].blackchpok_command(BLACKCHPOK_PROPOSE, &frame);
        let proposal = BlackChpokProposalFrame::blackchpok_decode(&encoded).unwrap();
        let value = proposal.blackchpok_verify(blocks, 0).unwrap();
        let mut damaged = encoded.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for node in nodes.iter_mut() {
            let old = node.blackchpok_floor().to_vec();
            assert_eq!(node.blackchpok_command(BLACKCHPOK_PREVOTE, &damaged), vec![BLACKCHPOK_REJECTED]);
            let floor = node.blackchpok_command(BLACKCHPOK_PREVOTE, &encoded);
            node.blackchpok_retain(floor);
            // External acknowledgment must advance before the child will sign.
            let mut stale = vec![BLACKCHPOK_SIGN];
            stale.extend_from_slice(&old);
            assert_eq!(node.blackchpok_request(stale), vec![BLACKCHPOK_REJECTED]);
        }
        let prevotes = blackchpok_child_certificate(nodes, blocks, BlackChpokVotePhase::Prevote, value);
        for node in nodes.iter_mut() {
            let floor = node.blackchpok_command(BLACKCHPOK_PRECOMMIT, &prevotes);
            node.blackchpok_retain(floor);
        }
        let precommits = blackchpok_child_certificate(nodes, blocks, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: proposal.proposal,
            prevote: &prevotes, precommit: &precommits }.blackchpok_encode().unwrap();
        let accepted = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(reference.blackchpok_accept(proposal.proposal, 0, &prevotes, &precommits).unwrap(), accepted.head);
        let mut identity = accepted.head.height.to_be_bytes().to_vec();
        identity.extend_from_slice(&accepted.head.block);
        identity.extend_from_slice(&accepted.head.state);
        identity.extend_from_slice(&accepted.record_digest);
        for node in nodes.iter_mut() {
            let floor = node.blackchpok_command(BLACKCHPOK_ADVANCE, &bundle);
            node.blackchpok_retain(floor);
            assert_eq!(&node.blackchpok_floor()[8..8 + identity.len()], identity.as_slice());
        }
    }
    assert_eq!(observer.blackchpok_identity().unwrap().head.height, 2);
    assert_eq!(observer.blackchpok_balance(asset, [1; 32]).unwrap().unwrap().amount, 70);
    assert_eq!(observer.blackchpok_balance(asset, [2; 32]).unwrap().unwrap().amount, 30);
    assert_eq!(reference.blackchpok_blocks().blackchpok_ledger().blackchpok_next_nonce([1; 32]), 2);
    for node in nodes.iter_mut() { node.blackchpok_stop(); }
}
