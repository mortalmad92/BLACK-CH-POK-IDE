//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CONTEXT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared exact-token context arithmetic and KV payload estimates.
//! INVARIANT: a caller-supplied measured window is required for runtime admission.
//! BOUNDARY: no tokenizer, inference, hardware allocation or agent execution.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_context_policy.rs; renamed APIs, retained algorithms/tests.
//! Shared native context policy and token-budget arithmetic.
//! Behavioral reference: blackchpok_ide/context_policy.py and context_budget.py.
//! Pure Rust, no Python, model calls, filesystem, memory store or network.
//! Token inputs are measured/estimated by callers; this is not a tokenizer.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRetentionMode { Auto, Fresh, Full }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum BlackChpokRetention { Shallow = 1, Medium = 2, Deep = 3 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlackChpokTaskFacts {
    pub steps: i32,
    pub continuing: bool,
    pub unfinished: bool,
    pub has_files: bool,
    pub semantic_known: bool,
    pub work_intent: bool,
}

/// Explicit user mode wins; incomplete work always retains deep context in Auto.
pub const fn blackchpok_select_retention(mode: BlackChpokRetentionMode, facts: BlackChpokTaskFacts) -> BlackChpokRetention {
    match mode {
        BlackChpokRetentionMode::Fresh => return BlackChpokRetention::Shallow,
        BlackChpokRetentionMode::Full => return BlackChpokRetention::Deep,
        BlackChpokRetentionMode::Auto => {}
    }
    if facts.steps < 0 || facts.continuing || facts.unfinished || facts.steps >= 6 {
        BlackChpokRetention::Deep
    } else if facts.has_files || !facts.semantic_known || facts.work_intent {
        BlackChpokRetention::Medium
    } else {
        BlackChpokRetention::Shallow
    }
}

/// Keep the existing ABI contract, including its invalid-wire sentinel.
pub const fn blackchpok_retention(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 {
    let mode = match mode {
        0 => BlackChpokRetentionMode::Auto,
        1 => BlackChpokRetentionMode::Fresh,
        2 => BlackChpokRetentionMode::Full,
        _ => return 0,
    };
    if intent > 2 || flags > 15 { return 0; }
    blackchpok_select_retention(mode, BlackChpokTaskFacts {
        steps, continuing: flags & 1 != 0, unfinished: flags & 2 != 0,
        has_files: flags & 4 != 0, semantic_known: flags & 8 != 0,
        work_intent: intent == 2,
    }) as u32
}

pub const BLACKCHPOK_MIN_USABLE_WINDOW: u32 = 2048;
pub const BLACKCHPOK_WORKING_WINDOW: u32 = 32768;
pub const BLACKCHPOK_CONTEXT_STEP: u64 = 2048;
pub const BLACKCHPOK_MIN_ROOM: u32 = 1024;
const BLACKCHPOK_DEFAULT_MARGIN: f64 = 0.35;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlackChpokWindowMode {
    #[default]
    Auto,
    Full,
    Fast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlackChpokBudgetRequest {
    /// Actual model slot window, not the configured or advertised model size.
    /// Zero is unknown; blackchpok_plan() returns an empty budget instead of inventing it.
    pub window: u32,
    pub system: u32,
    pub tools: u32,
    pub needed: u32,
    pub mode: BlackChpokWindowMode,
    /// Zero means no additional user ceiling.
    pub ceiling: u32,
    pub room: u32,
    pub margin: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlackChpokBudget {
    pub window: u32,
    pub working: u32,
    pub answer: u32,
    pub safety: u32,
    pub system: u32,
    pub tools: u32,
    pub history: u32,
    pub payload: u32,
    /// True when fixed costs plus reserves exceed the actual working window.
    pub overcommitted: bool,
    /// Same low-room diagnostic threshold as the legacy planner.
    pub low_room: bool,
    pub below_agent_minimum: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokBudgetError { InvalidMargin, InvalidWindow, InvalidRequest, NoResponseRoom }

/// Adaptive working window, preserving the legacy sizing and rounding order.
/// u32 counts and widened arithmetic prevent wraparound near input extremes.
pub fn blackchpok_working_window(request: BlackChpokBudgetRequest) -> Result<u32, BlackChpokBudgetError> {
    if request.window==0{return Err(BlackChpokBudgetError::InvalidWindow);}
    let total=request.window;
    let top = if request.ceiling == 0 { total } else { total.min(request.ceiling) };
    let floor = BLACKCHPOK_MIN_USABLE_WINDOW.min(top);
    if request.mode == BlackChpokWindowMode::Full { return Ok(top); }
    if request.mode == BlackChpokWindowMode::Fast || request.needed == 0 {
        return Ok(top.min(BLACKCHPOK_WORKING_WINDOW).max(floor));
    }
    let share = request.margin.unwrap_or(BLACKCHPOK_DEFAULT_MARGIN);
    if !share.is_finite() { return Err(BlackChpokBudgetError::InvalidMargin); }
    let share = share.clamp(0.0, 1.0);
    let fixed = u64::from(request.system) + u64::from(request.tools);
    let want = u64::from(request.needed).max(fixed);
    let room = u64::from(request.room.max(BLACKCHPOK_MIN_ROOM));
    let variable = (want - fixed).max(room) as f64 * (1.0 + share);
    let subtotal = fixed as f64 + variable;
    let reserve = (subtotal * 0.25).clamp(512.0, 4096.0) as u64;
    let target = (subtotal + reserve as f64) as u64 + 1;
    // Equivalent to the existing generated snap-up formula for nonnegative counts.
    let snapped = (target.div_ceil(BLACKCHPOK_CONTEXT_STEP) * BLACKCHPOK_CONTEXT_STEP).max(BLACKCHPOK_CONTEXT_STEP);
    Ok(snapped.min(u64::from(top)).max(u64::from(floor)) as u32)
}

/// Partition actual context. Oversized fixed costs are reported, not truncated
/// silently. The caller must reduce schemas/system or reject the request.
pub fn blackchpok_plan(request: BlackChpokBudgetRequest) -> Result<BlackChpokBudget, BlackChpokBudgetError> {
    if request.window == 0 { return Ok(BlackChpokBudget::default()); }
    let working = blackchpok_working_window(request)?;
    let answer = ((f64::from(working) * 0.25) as u32).max(256).min(working);
    let safety = ((f64::from(working) * 0.10) as u32).max(128).min(working - answer);
    let free = i64::from(working) - i64::from(answer) - i64::from(safety)
        - i64::from(request.system) - i64::from(request.tools);
    let history_ceiling = (free - i64::from(BLACKCHPOK_MIN_ROOM)).max(0) as u32;
    let history = ((f64::from(working) * 0.55) as u32).min(history_ceiling);
    let payload = (free - i64::from(history)).max(0) as u32;
    Ok(BlackChpokBudget {
        window: request.window, working, answer, safety,
        system: request.system, tools: request.tools, history, payload,
        overcommitted: free < 0, low_room: free < 256,
        below_agent_minimum: working < BLACKCHPOK_MIN_USABLE_WINDOW,
    })
}

/// Admit optional curated knowledge only from measured rendered token counts.
    /// Limit added material to 1/32 of actual context, at most 1024 tokens,
    /// while retaining the same requested response room. This is a conservative
    /// optional-reference policy, not a limit on required source or tools.
pub fn blackchpok_optional_reference_budget(window:u32,base:u32,requested:u32)->u32{
    if blackchpok_bounded_output_tokens(window,base,requested,None)!=Ok(requested)||requested==0{return 0;}
    let reserve=((f64::from(window)*0.10) as u32).max(128);
    window.saturating_sub(base).saturating_sub(reserve).saturating_sub(requested)
        .min(1024).min(window/32)
}
pub fn blackchpok_optional_knowledge_fits(window:u32,base:u32,rich:u32,requested:u32)->bool{
    requested>0&&rich.saturating_sub(base)<=blackchpok_optional_reference_budget(window,base,requested)&&
    blackchpok_bounded_output_tokens(window,base,requested,None)==Ok(requested)&&
    blackchpok_bounded_output_tokens(window,rich,requested,None)==Ok(requested)
}

/// Exact, query-centered optional passage in UTF-8 byte coordinates.
/// No summarization, model calls, permission changes or source mutation.
/// The byte ceiling bounds projection work; final rendered token admission
/// is still mandatory. Return None without lexical evidence so a semantic
/// hit can retain its existing full-reference or other-source fallback.
pub fn blackchpok_reference_passage(text:&str,query:&str,limit:usize)->Option<std::ops::Range<usize>>{
    use std::collections::{BTreeSet,BTreeMap,VecDeque};
    if limit==0||text.len()<=limit||text.len()>65536{return None;}
    let word=|ch:char|ch.is_alphanumeric()||ch=='_';
    let mut qend=query.len().min(4096);
    while !query.is_char_boundary(qend){qend-=1;}
    let stop=["what","this","that","here","there","show","image","photo","screenshot","picture","describe","tell",
        "window","screen","program","app","project","code","file","step","steps",
        "покажи","показати","програма","програму","проєкт","проєкту","зображення","скріншот","вікно","екран","файл","файли","завдання"];
    let mut terms=BTreeSet::new();
    for token in query[..qend].split(|ch|!word(ch)){
        if token.chars().count()<3||token.len()>128{continue;}
        let term=token.to_lowercase();
        if !stop.contains(&term.as_str()){terms.insert(term);}
        if terms.len()==24{break;}
    }
    if terms.is_empty(){return None;}
    let mut recent=VecDeque::<(usize,usize,String)>::new();
    let mut counts=BTreeMap::<String,usize>::new();
    let mut best=None;
    let mut best_score=(0usize,0usize);
    let mut start=None;
    // A sentinel closes the final token. All offsets are original bytes.
    for (i,ch) in text.char_indices().chain(std::iter::once((text.len(),' '))){
        if word(ch){start.get_or_insert(i);continue;}
        let Some(a)=start.take()else{continue;};
        if i-a>limit||i-a>128{continue;}
        let key=text[a..i].to_lowercase();
        if !terms.contains(&key){continue;}
        *counts.entry(key.clone()).or_default()+=1;
        recent.push_back((a,i,key));
        while recent.front().is_some_and(|(first,_,_)|i-*first>limit){
            let (_,_,old)=recent.pop_front()?;
            let count=counts.get_mut(&old)?;
            *count-=1;
            if *count==0{counts.remove(&old);}
        }
        let score=(counts.len(),recent.len().min(3*counts.len()));
        if score>best_score{
            best_score=score;
            best=Some((recent.front()?.0,i));
        }
    }
    let (first,last)=best?;
    let mut from=first.saturating_sub(limit/4).min(text.len()-limit).max(last.saturating_sub(limit));
    while !text.is_char_boundary(from){from+=1;}
    let mut to=from.saturating_add(limit).min(text.len());
    while !text.is_char_boundary(to){to-=1;}
    (from<=first&&to>=last&&from<to).then_some(from..to)
}

/// Final request guard. Always use the actual slot window and the final prompt
/// token count, including schemas. A successful blackchpok_plan alone is not admission.
pub fn blackchpok_bounded_output_tokens(window: u32, prompt: u32, requested: u32,
                             safety: Option<u32>) -> Result<u32, BlackChpokBudgetError> {
    if window == 0 { return Err(BlackChpokBudgetError::InvalidWindow); }
    if requested == 0 { return Err(BlackChpokBudgetError::InvalidRequest); }
    let reserve = safety.unwrap_or_else(|| ((f64::from(window) * 0.10) as u32).max(128));
    let room = window.checked_sub(prompt).and_then(|n| n.checked_sub(reserve))
        .filter(|&n| n > 0).ok_or(BlackChpokBudgetError::NoResponseRoom)?;
    Ok(requested.min(room))
}

/// GGML storage payload per row, without backend alignment or allocator overhead.
/// Quantization is only a candidate estimate, not a runtime capability claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokKvFormat { F16, Q8_0, Q4_0 }
impl BlackChpokKvFormat {
    pub fn blackchpok_parse(s: &str) -> Option<Self> {
        match s { "f16" => Some(Self::F16), "q8_0" => Some(Self::Q8_0),
            "q4_0" => Some(Self::Q4_0), _ => None }
    }
    fn blackchpok_row_bytes(self, width: u32) -> Option<u64> {
        if width == 0 { return None; }
        let n = u64::from(width);
        match self {
            Self::F16 => n.checked_mul(2),
            Self::Q8_0 if width % 32 == 0 => (n / 32).checked_mul(34),
            Self::Q4_0 if width % 32 == 0 => (n / 32).checked_mul(18),
            _ => None,
        }
    }
}
/// Uniform attention geometry. For heterogeneous/MLA/recurrent caches, callers
/// must obtain backend-specific measurements instead of using this estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokKvShape {
    pub layers: u32, pub key_width: u32, pub value_width: u32, pub slots: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokKvEstimate {
    pub bytes_per_token_all_slots: u64,
    pub payload_bytes: u64,
    pub max_context_by_payload: u32,
    pub fits_payload_budget: bool,
}
/// Caller supplies bytes left AFTER weights, scratch buffers, system reserve and
/// backend overhead. Shared/unified RAM is counted once by the caller. No SSD
/// capacity is treated as RAM. This cannot authorize loading or quantization.
pub fn blackchpok_estimate_kv(shape: BlackChpokKvShape, key: BlackChpokKvFormat, value: BlackChpokKvFormat,
                   context_per_slot: u32, available_payload_bytes: u64) -> Option<BlackChpokKvEstimate> {
    if shape.layers == 0 || shape.slots == 0 || context_per_slot == 0 { return None; }
    let row = key.blackchpok_row_bytes(shape.key_width)?.checked_add(value.blackchpok_row_bytes(shape.value_width)?)?;
    let per_token = row.checked_mul(u64::from(shape.layers))?.checked_mul(u64::from(shape.slots))?;
    let payload = per_token.checked_mul(u64::from(context_per_slot))?;
    Some(BlackChpokKvEstimate {
        bytes_per_token_all_slots: per_token, payload_bytes: payload,
        max_context_by_payload: (available_payload_bytes / per_token).min(u64::from(u32::MAX)) as u32,
        fits_payload_budget: payload <= available_payload_bytes,
    })
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;

    #[test]
    fn blackchpok_reference_passage_selects_late_exact_unicode_bytes(){
        let text=format!("{}migration PORT=4711 український модуль {}","irrelevant filler ".repeat(200),"tail ".repeat(100));
        let span=blackchpok_reference_passage(&text,"migration PORT український",120).unwrap();
        assert!(span.len()<=120&&text.is_char_boundary(span.start)&&text.is_char_boundary(span.end));
        assert!(text[span.clone()].contains("PORT=4711")&&text[span].contains("український"));
        let repeated=format!("{} checksum verified {}","checksum ".repeat(70),"tail ".repeat(70));
        let span=blackchpok_reference_passage(&repeated,"checksum verified",80).unwrap();
        assert!(repeated[span].contains("checksum verified"));
        assert!(blackchpok_reference_passage(&text,"unrelated",120).is_none());
        assert!(blackchpok_reference_passage(&text,"migration",0).is_none());
        assert!(blackchpok_reference_passage("small","small",120).is_none());
    }
    #[test]
    fn blackchpok_kv_payload_budget_quantization_slots_and_overflow() {
        let shape = BlackChpokKvShape { layers: 48, key_width: 1024, value_width: 1024, slots: 1 };
        let budget = 2 * 1024 * 1024 * 1024;
        let f = blackchpok_estimate_kv(shape, BlackChpokKvFormat::F16, BlackChpokKvFormat::F16, 16384, budget).unwrap();
        let q8 = blackchpok_estimate_kv(shape, BlackChpokKvFormat::Q8_0, BlackChpokKvFormat::Q8_0, 16384, budget).unwrap();
        let q4 = blackchpok_estimate_kv(shape, BlackChpokKvFormat::Q4_0, BlackChpokKvFormat::Q4_0, 16384, budget).unwrap();
        assert_eq!(f.payload_bytes, 3 * 1024 * 1024 * 1024);
        assert_eq!(q8.bytes_per_token_all_slots, 48 * 2 * 32 * 34);
        assert_eq!(q4.bytes_per_token_all_slots, 48 * 2 * 32 * 18);
        assert!(!f.fits_payload_budget && q8.fits_payload_budget && q4.fits_payload_budget);
        assert!(f.max_context_by_payload < q8.max_context_by_payload);
        let two = blackchpok_estimate_kv(BlackChpokKvShape { slots: 2, ..shape }, BlackChpokKvFormat::Q8_0, BlackChpokKvFormat::Q8_0, 16384, budget).unwrap();
        assert_eq!(two.payload_bytes, q8.payload_bytes * 2);
        assert!(!two.fits_payload_budget);
        assert!(blackchpok_estimate_kv(BlackChpokKvShape { key_width: 33, ..shape }, BlackChpokKvFormat::Q8_0, BlackChpokKvFormat::F16, 1, budget).is_none());
        assert!(blackchpok_estimate_kv(BlackChpokKvShape { slots: 0, ..shape }, BlackChpokKvFormat::F16, BlackChpokKvFormat::F16, 1, budget).is_none());
        assert!(blackchpok_estimate_kv(BlackChpokKvShape { layers: u32::MAX, slots: u32::MAX, ..shape }, BlackChpokKvFormat::F16, BlackChpokKvFormat::F16, u32::MAX, u64::MAX).is_none());
        assert_eq!(blackchpok_estimate_kv(shape, BlackChpokKvFormat::F16, BlackChpokKvFormat::F16, 1, 0).unwrap().max_context_by_payload, 0);
    }

    #[test]
    fn blackchpok_precedence_and_invalid_wire() {
        assert_eq!(blackchpok_retention(1, 2, -1, 15), 1);
        assert_eq!(blackchpok_retention(2, 0, 0, 8), 3);
        assert_eq!(blackchpok_retention(0, 0, 5, 8), 1);
        assert_eq!(blackchpok_retention(0, 2, 5, 8), 2);
        assert_eq!(blackchpok_retention(0, 0, 6, 8), 3);
        assert_eq!(blackchpok_retention(0, 0, 6, 16), 0);
        assert_eq!(blackchpok_retention(3, 0, 0, 0), 0);
        assert_eq!(blackchpok_retention(0, 3, 0, 0), 0);
        assert_eq!(blackchpok_select_retention(BlackChpokRetentionMode::Auto, BlackChpokTaskFacts {
            unfinished: true, ..BlackChpokTaskFacts::default()
        }), BlackChpokRetention::Deep);
    }

    #[test]
    fn blackchpok_legacy_budget_reference_cases() {
        use BlackChpokWindowMode::*;
        // (total, system, tools, needed, mode, ceiling, room, margin,
        //  working, answer, safety, history, payload, free).
        let fixtures = [
            (16384,1200,800,3000,Auto,0,1024,0.35,6144,1536,614,970,1024,1994),
            (32768,3000,4000,20000,Auto,0,10000,0.35,28672,7168,2867,10613,1024,11637),
            (131072,0,0,0,Auto,0,0,0.35,32768,8192,3276,18022,3278,21300),
            (16384,0,0,1,Auto,1000,0,0.35,1000,256,128,0,616,616),
            (1024,900,500,2000,Full,0,0,0.35,1024,256,128,0,0,-760),
            (131072,1000,1000,80000,Fast,40000,0,0.35,32768,8192,3276,18022,1278,19300),
            (16384,0,0,1,Auto,0,0,0.0,2048,512,204,308,1024,1332),
            (16384,0,0,1,Auto,0,0,1.0,4096,1024,409,1639,1024,2663),
        ];
        for (window,system,tools,needed,mode,ceiling,room,margin,w,a,s,h,p,free) in fixtures {
            let result = blackchpok_plan(BlackChpokBudgetRequest {
                window, system, tools, needed, mode, ceiling, room, margin: Some(margin),
            }).unwrap();
            assert_eq!((result.working,result.answer,result.safety,result.history,result.payload),
                       (w,a,s,h,p));
            assert_eq!(result.overcommitted, free < 0);
            assert_eq!(result.low_room, free < 256);
            assert_eq!(result.below_agent_minimum, w < BLACKCHPOK_MIN_USABLE_WINDOW);
        }
    }

    #[test]
    fn blackchpok_unknown_and_extreme_windows_do_not_overflow() {
        assert_eq!(blackchpok_plan(BlackChpokBudgetRequest::default()), Ok(BlackChpokBudget::default()));
        assert_eq!(blackchpok_working_window(BlackChpokBudgetRequest::default()), Err(BlackChpokBudgetError::InvalidWindow));
        assert_eq!(blackchpok_plan(BlackChpokBudgetRequest {
            window: 1, ..BlackChpokBudgetRequest::default()
        }).unwrap().working, 1);
        let result = blackchpok_plan(BlackChpokBudgetRequest {
            window: u32::MAX, system: u32::MAX, tools: u32::MAX,
            needed: u32::MAX, room: u32::MAX, ..BlackChpokBudgetRequest::default()
        }).unwrap();
        assert_eq!(result.working, u32::MAX);
        assert!(result.overcommitted);
        assert_eq!((result.history,result.payload), (0,0));
        assert_eq!(blackchpok_working_window(BlackChpokBudgetRequest {
            window: 16384, needed: 1, margin: Some(f64::NAN), ..BlackChpokBudgetRequest::default()
        }), Err(BlackChpokBudgetError::InvalidMargin));
    }

    #[test]
    fn blackchpok_output_guard_fails_closed_and_respects_remaining_room() {
        assert_eq!(blackchpok_bounded_output_tokens(16384, 14000, 4096, None), Ok(746));
        assert_eq!(blackchpok_bounded_output_tokens(1000, 900, 100, Some(100)), Err(BlackChpokBudgetError::NoResponseRoom));
        assert_eq!(blackchpok_bounded_output_tokens(1000, u32::MAX, 1, Some(u32::MAX)), Err(BlackChpokBudgetError::NoResponseRoom));
        assert_eq!(blackchpok_bounded_output_tokens(0, 0, 1, None), Err(BlackChpokBudgetError::InvalidWindow));
        assert_eq!(blackchpok_bounded_output_tokens(1000, 0, 0, None), Err(BlackChpokBudgetError::InvalidRequest));
        assert_eq!(blackchpok_bounded_output_tokens(1000, 100, 10, Some(0)), Ok(10));
    }

    #[test]
    fn blackchpok_budget_partitions_respect_actual_window_and_user_ceiling() {
        for window in [1, 127, 256, 1000, 2048, 8192, 16384, 32768, 65536, u32::MAX] {
            for ceiling in [0, 1, 500, 16384] {
                for mode in [BlackChpokWindowMode::Auto, BlackChpokWindowMode::Fast, BlackChpokWindowMode::Full] {
                    let b = blackchpok_plan(BlackChpokBudgetRequest {
                        window, ceiling, mode, system: 2, tools: 3,
                        needed: 2000, ..BlackChpokBudgetRequest::default()
                    }).unwrap();
                    assert!(b.working <= window && (ceiling == 0 || b.working <= ceiling));
                    let used: u64 = [b.answer,b.safety,b.system,b.tools,b.history,b.payload]
                        .into_iter().map(u64::from).sum();
                    if !b.overcommitted { assert_eq!(used, u64::from(b.working)); }
                    else { assert_eq!((b.history,b.payload), (0,0)); }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn blackchpok_optional_knowledge_uses_measured_delta_and_keeps_reply_room(){
    assert!(blackchpok_optional_knowledge_fits(4096,1000,1128,1024));
    assert!(!blackchpok_optional_knowledge_fits(4096,1000,1129,1024));
    assert!(blackchpok_optional_knowledge_fits(2048,500,564,512));
    assert!(!blackchpok_optional_knowledge_fits(2048,500,565,512));
    assert!(!blackchpok_optional_knowledge_fits(4096,3900,3901,1024));
    assert!(!blackchpok_optional_knowledge_fits(4096,1000,1000,0));
    assert_eq!(blackchpok_optional_reference_budget(4096,1000,1024),128);
    assert_eq!(blackchpok_optional_reference_budget(4096,2663,1024),0);
    assert_eq!(blackchpok_optional_reference_budget(4096,2653,1024),10);
    assert_eq!(blackchpok_optional_reference_budget(0,0,1024),0);
    assert_eq!(blackchpok_optional_reference_budget(16384,1000,1024),512);
    assert_eq!(blackchpok_optional_reference_budget(32768,1000,1024),1024);
    assert_eq!(blackchpok_optional_reference_budget(131072,1000,1024),1024);
    assert!(blackchpok_optional_knowledge_fits(32768,1000,2024,1024));
    assert!(!blackchpok_optional_knowledge_fits(32768,1000,2025,1024));
}

// Compare the existing shared implementation, not a separately generated
// migration shim, with the independently reviewed normalized source oracle.
#[cfg(test)]
#[test]
fn blackchpok_normalized_python_retention_contract_on_canonical_module(){
    for mode in 0..3{for intent in [0,2]{for steps in [i32::MIN,-1,0,1,5,6,7,i32::MAX]{
        for flags in 0..16{
            let expected=if mode==1{1}else if mode==2{3}
                else if steps<0||steps>=6||flags&3!=0{3}
                else if flags&4!=0||flags&8==0||intent==2{2}else{1};
            assert_eq!(blackchpok_retention(mode,intent,steps,flags),expected);
        }
    }}}
}


/// Reuse only the exact token prefix in a verified identical cache
/// scope. The last token is always recomputed, never cached final logits.
/// Identity binds model, tokenizer, template, position and backend/cache
/// geometry externally. Zero or absent identity is not cache authority.
pub fn blackchpok_common_prefix(scope:[u8;48],next_scope:[u8;48],cached:&[u32],next:&[u32])->usize{
    if scope==[0;48]||scope!=next_scope{return 0;}
    cached.iter().zip(next).take_while(|(a,b)|a==b).count().min(next.len().saturating_sub(1))
}
#[test]
fn blackchpok_exact_cache_prefix_never_reuses_final_logits(){
    let s=[1;48];
    assert_eq!(blackchpok_common_prefix(s,s,&[1,2,3,4],&[1,2,3]),2);
    assert_eq!(blackchpok_common_prefix(s,s,&[1,2,3],&[1,2,4,5]),2);
    assert_eq!(blackchpok_common_prefix(s,s,&[1,2],&[9,2]),0);
    assert_eq!(blackchpok_common_prefix(s,s,&[1],&[1]),0);
    assert_eq!(blackchpok_common_prefix(s,s,&[1],&[]),0);
    assert_eq!(blackchpok_common_prefix(s,[2;48],&[1,2],&[1,2]),0);
    assert_eq!(blackchpok_common_prefix([0;48],[0;48],&[1,2],&[1,2]),0);
}
