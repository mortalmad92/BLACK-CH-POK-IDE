//! Shared native context policy and token-budget arithmetic.
//! Behavioral reference: blackchpok_ide/context_policy.py and context_budget.py.
//! Pure Rust, no Python, model calls, filesystem, memory store or network.
//! Token inputs are measured/estimated by callers; this is not a tokenizer.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionMode { Auto, Fresh, Full }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Retention { Shallow = 1, Medium = 2, Deep = 3 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskFacts {
    pub steps: i32,
    pub continuing: bool,
    pub unfinished: bool,
    pub has_files: bool,
    pub semantic_known: bool,
    pub work_intent: bool,
}

/// Explicit user mode wins; incomplete work always retains deep context in Auto.
pub fn select_retention(mode: RetentionMode, facts: TaskFacts) -> Retention {
    match mode {
        RetentionMode::Fresh => return Retention::Shallow,
        RetentionMode::Full => return Retention::Deep,
        RetentionMode::Auto => {}
    }
    if facts.steps < 0 || facts.continuing || facts.unfinished || facts.steps >= 6 {
        Retention::Deep
    } else if facts.has_files || !facts.semantic_known || facts.work_intent {
        Retention::Medium
    } else {
        Retention::Shallow
    }
}

/// Keep the existing ABI contract, including its invalid-wire sentinel.
pub fn retention(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 {
    let mode = match mode {
        0 => RetentionMode::Auto,
        1 => RetentionMode::Fresh,
        2 => RetentionMode::Full,
        _ => return 0,
    };
    if intent > 2 || flags > 15 { return 0; }
    select_retention(mode, TaskFacts {
        steps, continuing: flags & 1 != 0, unfinished: flags & 2 != 0,
        has_files: flags & 4 != 0, semantic_known: flags & 8 != 0,
        work_intent: intent == 2,
    }) as u32
}

pub const MIN_USABLE_WINDOW: u32 = 2048;
pub const WORKING_WINDOW: u32 = 32768;
pub const CONTEXT_STEP: u64 = 2048;
pub const MIN_ROOM: u32 = 1024;
const DEFAULT_MARGIN: f64 = 0.35;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowMode {
    #[default]
    Auto,
    Full,
    Fast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BudgetRequest {
    /// Actual model slot window, not the configured or advertised model size.
    /// Zero is unknown; plan() returns an empty budget instead of inventing it.
    pub window: u32,
    pub system: u32,
    pub tools: u32,
    pub needed: u32,
    pub mode: WindowMode,
    /// Zero means no additional user ceiling.
    pub ceiling: u32,
    pub room: u32,
    pub margin: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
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
pub enum BudgetError { InvalidMargin, InvalidWindow, InvalidRequest, NoResponseRoom }

/// Adaptive working window, preserving the legacy sizing and rounding order.
/// u32 counts and widened arithmetic prevent wraparound near input extremes.
pub fn working_window(request: BudgetRequest) -> Result<u32, BudgetError> {
    let total = if request.window == 0 { WORKING_WINDOW } else { request.window };
    let top = if request.ceiling == 0 { total } else { total.min(request.ceiling) };
    let floor = MIN_USABLE_WINDOW.min(top);
    if request.mode == WindowMode::Full { return Ok(top); }
    if request.mode == WindowMode::Fast || request.needed == 0 {
        return Ok(top.min(WORKING_WINDOW).max(floor));
    }
    let share = request.margin.unwrap_or(DEFAULT_MARGIN);
    if !share.is_finite() { return Err(BudgetError::InvalidMargin); }
    let share = share.clamp(0.0, 1.0);
    let fixed = u64::from(request.system) + u64::from(request.tools);
    let want = u64::from(request.needed).max(fixed);
    let room = u64::from(request.room.max(MIN_ROOM));
    let variable = (want - fixed).max(room) as f64 * (1.0 + share);
    let subtotal = fixed as f64 + variable;
    let reserve = (subtotal * 0.25).clamp(512.0, 4096.0) as u64;
    let target = (subtotal + reserve as f64) as u64 + 1;
    // Equivalent to the existing generated snap-up formula for nonnegative counts.
    let snapped = (target.div_ceil(CONTEXT_STEP) * CONTEXT_STEP).max(CONTEXT_STEP);
    Ok(snapped.min(u64::from(top)).max(u64::from(floor)) as u32)
}

/// Partition actual context. Oversized fixed costs are reported, not truncated
/// silently. The caller must reduce schemas/system or reject the request.
pub fn plan(request: BudgetRequest) -> Result<Budget, BudgetError> {
    if request.window == 0 { return Ok(Budget::default()); }
    let working = working_window(request)?;
    let answer = ((f64::from(working) * 0.25) as u32).max(256).min(working);
    let safety = ((f64::from(working) * 0.10) as u32).max(128).min(working - answer);
    let free = i64::from(working) - i64::from(answer) - i64::from(safety)
        - i64::from(request.system) - i64::from(request.tools);
    let history_ceiling = (free - i64::from(MIN_ROOM)).max(0) as u32;
    let history = ((f64::from(working) * 0.55) as u32).min(history_ceiling);
    let payload = (free - i64::from(history)).max(0) as u32;
    Ok(Budget {
        window: request.window, working, answer, safety,
        system: request.system, tools: request.tools, history, payload,
        overcommitted: free < 0, low_room: free < 256,
        below_agent_minimum: working < MIN_USABLE_WINDOW,
    })
}

/// Final request guard. Always use the actual slot window and the final prompt
/// token count, including schemas. A successful plan alone is not admission.
pub fn bounded_output_tokens(window: u32, prompt: u32, requested: u32,
                             safety: Option<u32>) -> Result<u32, BudgetError> {
    if window == 0 { return Err(BudgetError::InvalidWindow); }
    if requested == 0 { return Err(BudgetError::InvalidRequest); }
    let reserve = safety.unwrap_or_else(|| ((f64::from(window) * 0.10) as u32).max(128));
    let room = window.checked_sub(prompt).and_then(|n| n.checked_sub(reserve))
        .filter(|&n| n > 0).ok_or(BudgetError::NoResponseRoom)?;
    Ok(requested.min(room))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_and_invalid_wire() {
        assert_eq!(retention(1, 2, -1, 15), 1);
        assert_eq!(retention(2, 0, 0, 8), 3);
        assert_eq!(retention(0, 0, 5, 8), 1);
        assert_eq!(retention(0, 2, 5, 8), 2);
        assert_eq!(retention(0, 0, 6, 8), 3);
        assert_eq!(retention(0, 0, 6, 16), 0);
        assert_eq!(retention(3, 0, 0, 0), 0);
        assert_eq!(retention(0, 3, 0, 0), 0);
        assert_eq!(select_retention(RetentionMode::Auto, TaskFacts {
            unfinished: true, ..TaskFacts::default()
        }), Retention::Deep);
    }

    #[test]
    fn legacy_budget_reference_cases() {
        use WindowMode::*;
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
            let result = plan(BudgetRequest {
                window, system, tools, needed, mode, ceiling, room, margin: Some(margin),
            }).unwrap();
            assert_eq!((result.working,result.answer,result.safety,result.history,result.payload),
                       (w,a,s,h,p));
            assert_eq!(result.overcommitted, free < 0);
            assert_eq!(result.low_room, free < 256);
            assert_eq!(result.below_agent_minimum, w < MIN_USABLE_WINDOW);
        }
    }

    #[test]
    fn unknown_and_extreme_windows_do_not_overflow() {
        assert_eq!(plan(BudgetRequest::default()), Ok(Budget::default()));
        assert_eq!(working_window(BudgetRequest::default()), Ok(WORKING_WINDOW));
        assert_eq!(plan(BudgetRequest {
            window: 1, ..BudgetRequest::default()
        }).unwrap().working, 1);
        let result = plan(BudgetRequest {
            window: u32::MAX, system: u32::MAX, tools: u32::MAX,
            needed: u32::MAX, room: u32::MAX, ..BudgetRequest::default()
        }).unwrap();
        assert_eq!(result.working, u32::MAX);
        assert!(result.overcommitted);
        assert_eq!((result.history,result.payload), (0,0));
        assert_eq!(working_window(BudgetRequest {
            window: 16384, needed: 1, margin: Some(f64::NAN), ..BudgetRequest::default()
        }), Err(BudgetError::InvalidMargin));
    }

    #[test]
    fn output_guard_fails_closed_and_respects_remaining_room() {
        assert_eq!(bounded_output_tokens(16384, 14000, 4096, None), Ok(746));
        assert_eq!(bounded_output_tokens(1000, 900, 100, Some(100)), Err(BudgetError::NoResponseRoom));
        assert_eq!(bounded_output_tokens(1000, u32::MAX, 1, Some(u32::MAX)), Err(BudgetError::NoResponseRoom));
        assert_eq!(bounded_output_tokens(0, 0, 1, None), Err(BudgetError::InvalidWindow));
        assert_eq!(bounded_output_tokens(1000, 0, 0, None), Err(BudgetError::InvalidRequest));
        assert_eq!(bounded_output_tokens(1000, 100, 10, Some(0)), Ok(10));
    }

    #[test]
    fn budget_partitions_respect_actual_window_and_user_ceiling() {
        for window in [1, 127, 256, 1000, 2048, 8192, 16384, 32768, 65536, u32::MAX] {
            for ceiling in [0, 1, 500, 16384] {
                for mode in [WindowMode::Auto, WindowMode::Fast, WindowMode::Full] {
                    let b = plan(BudgetRequest {
                        window, ceiling, mode, system: 2, tools: 3,
                        needed: 2000, ..BudgetRequest::default()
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
