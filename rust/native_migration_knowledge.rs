//! Reviewed, versioned migration guidance. Only immutable, public
//! engineering knowledge may be used in a cloud prompt. Local source-based
//! retrieval never enters the cloud exercise. No model output is a rule.
#![forbid(unsafe_code)]

pub const VERSION:&str="python-rust-v1";
pub const CORE:&str="Python-to-Rust migration rules: preserve public API, values, ordering, side effects, error types, persistence and cancellation. Use Rust 1.85.1 compatible stable syntax and existing approved dependencies. Model None with Option, fallible operations with Result; propagate errors instead of unwrap/panic. Use explicit ownership, borrowed slices and short borrows; no unsafe or invented crates. Preserve Python integer range, floor division, Unicode, float/NaN and container semantics when relevant. Do not replace real logic with constants, TODOs, empty bodies or fabricated success. Keep private data local. Metadata compilation is not behavioral parity; differential edge cases and platform tests are required.";
struct Card { id:&'static str, hints:&'static [&'static str], codes:&'static [&'static str], text:&'static str }
const CARDS:&[Card]=&[
    Card{id:"ownership",hints:&[".append(",".extend(",".pop(",".items(",".copy("],codes:&["E0382","E0499","E0502","E0505","E0507","E0596"],
        text:"Ownership: borrow &T or &mut T when possible; separate read and mutation scopes, iterate by reference, use owned values only where lifetime requires. Avoid blanket clone or global locks that change semantics."},
    Card{id:"types",hints:&["None","Optional[","Union[","isinstance(","dataclass","Enum"],codes:&["E0308","E0282","E0283","E0277","E0061"],
        text:"Types: represent heterogeneous variants with enums, optional values with Option, errors with Result. Match branches and iterator item types explicitly. Preserve distinctions between missing, null, false and empty. Do not cast away a mismatch."},
    Card{id:"lifetimes",hints:&["yield ","memoryview(","with open("],codes:&["E0106","E0515","E0597","E0716"],
        text:"Lifetimes: do not return references to locals or temporaries. Tie borrowed outputs to actual inputs, or return owned data. Bind temporary owners before borrowing; never leak memory to satisfy a lifetime."},
    Card{id:"numeric",hints:&["//","%","**","int(","float(","math.","Decimal","nan"],codes:&[],
        text:"Numbers: Python int is arbitrary precision; choose a verified range, checked arithmetic or an approved big-integer type. Signed Rust division truncates toward zero; Python // floors and remainder follows divisor sign. Handle zero, negative divisors, overflow, NaN, rounding and conversions explicitly."},
    Card{id:"text",hints:&["encode(","decode(","len(",".split(",".strip(",".lower(","re."],codes:&["E0277","E0608"],
        text:"Text: Rust str length is bytes, Python str length is code points. Respect Unicode boundaries and character vs byte indices. Preserve exact newline, encoding, error handling and normalization. Avoid indexing UTF-8 by arbitrary byte offsets."},
    Card{id:"collections",hints:&["dict(","set(","sorted(",".items(",".get(","defaultdict","OrderedDict"],codes:&["E0277","E0599"],
        text:"Collections: Python dict preserves insertion order; HashMap does not, BTreeMap sorts. Match ordering and duplicate/update behavior. Use explicit membership and missing-key handling; test stable sorting and empty inputs."},
    Card{id:"errors",hints:&["try:","except ","finally:","raise ","assert "],codes:&["E0277","E0308"],
        text:"Errors: map exception branches to explicit Result/error variants. Preserve cleanup with RAII or explicit finally-equivalent logic; distinguish validation, cancellation, permission and I/O failures. No silent defaults or success on error."},
    Card{id:"filesystem",hints:&["open(","pathlib","os.path","os.replace","fsync","tempfile","shutil"],codes:&[],
        text:"Files: use Path/PathBuf and platform-specific semantics. Preserve encoding, atomic replacement, same-directory staging, fsync, permissions, path validation and recovery. Do not follow unexpected links or overwrite on failed verification."},
    Card{id:"concurrency",hints:&["async ","await ","threading","asyncio","subprocess","Lock(","Queue("],codes:&["E0277","E0373","E0382","E0597"],
        text:"Concurrency: preserve task ordering, cancellation and ownership; never block a UI thread or hold a lock across I/O/await. Use scoped threads or existing approved async runtime; bound queues and verify shutdown. No host command execution in generated candidates."},
    Card{id:"dependencies",hints:&["import ","from "],codes:&["E0432","E0433","E0412","E0425","E0599"],
        text:"Dependencies: inspect real existing Rust interfaces and source contracts. Do not invent imports, API methods, crates or stubs. If dependency context is missing, preserve the requirement for review rather than fake a successful implementation."},
    Card{id:"serialization",hints:&["json.","sqlite","struct.pack","pickle","base64"],codes:&[],
        text:"Data: preserve schema, integer ranges, null vs missing fields, key ordering where observable, wire format, versioning, and exact database transactions. Never replace persistence with in-memory state. Do not deserialize executable data."},
    Card{id:"security",hints:&["hashlib","hmac","secrets","token","wallet","encrypt","permission","auth"],codes:&[],
        text:"Security: retain authorization, cryptographic algorithms and verified formats; use approved crypto implementations, constant-time comparisons where required and secure randomness. Never weaken permission, signature or recovery checks to compile."},
];
/// Short, deterministic local retrieval. Error-code cards outrank source
/// hints. Only the static selected advice is returned, never source text.
pub fn local_advice(source:&str,codes:&[String])->String{
    let mut ranked:Vec<_>=CARDS.iter().enumerate().filter_map(|(index,c)|{
        let errors=c.codes.iter().filter(|code|codes.iter().any(|s|s==**code)).count();
        let hints=c.hints.iter().filter(|hint|source.contains(**hint)).count();
        let score=errors*100+hints;
        (score!=0).then_some((std::cmp::Reverse(score),index,c))
    }).collect();
    ranked.sort_by_key(|(score,index,_)|(*score,*index));
    let mut out=format!("Migration knowledge {VERSION}\n{CORE}");
    for (_,_,card) in ranked.into_iter().take(4){out.push('\n');out.push_str(card.text);}
    out
}
/// Curated map of actual existing native interfaces, local migration only.
    /// These are integration hints, not available dependencies in the isolated
    /// stand-alone metadata compiler. Do not fabricate a replacement API.
pub fn local_project_advice(source:&str)->&'static str{
    if source.contains("def publish_staged(")&&source.contains("def sync_directory("){
        "Existing Rust project interfaces: rust/native_durable.rs has crate::native_durable::sync_directory(&Path) -> io::Result<()> and publish_replace(&Path, &Path) -> io::Result<()> for trusted same-directory replacement; it does not expose a no-replace publish_staged equivalent. publish_existing_edit is for existing workspace edits, not a general substitute. Preserve replace=false collision and hard-link semantics, parent resolution, and Windows error mapping. The isolated metadata compiler does not link project modules or permit unsafe code. Do not invent imports, simulate success, or remove durability; flag unresolved integration needs for review."
    }else if crate::native_migration_contract::hint(source)!=""{
        "Existing Rust project interface: rust/context_policy.rs exposes RetentionMode, Retention, TaskFacts, select_retention and retention. Reuse reviewed behavior in integration; stand-alone metadata verification cannot link this crate. Preserve the actual Python behavior and normalized probe contract, not a separate test-only shim."
    }else{""}
}
pub fn handbook()->String{
    let mut out=format!("Migration knowledge {VERSION}\n{CORE}\n");
    for c in CARDS{out.push_str(c.id);out.push_str(": ");out.push_str(c.text);out.push('\n');}
    out
}
/// A real synthetic reasoning exercise, not a health marker or proof of
/// translation ability. No caller-supplied source, logs, memory or keys.
pub const EXERCISE:&str="Synthetic exercise: for Python -7 // 3 and -7 % 3, which result is equivalent? A: (-2,-1), B: (-3,2), C: (-3,-1). Python floors the quotient; remainder follows the divisor. Return exactly BC_RUST_B if B is correct, BC_RUST_A if A, or BC_RUST_C if C. No explanation.";
pub const EXPECTED:&str="BC_RUST_B";
pub fn cloud_advice()->String{
    format!("Migration knowledge {VERSION}\n{CORE}\n{}",CARDS.iter().find(|c|c.id=="numeric").unwrap().text)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn compiler_codes_prioritize_relevant_cards_and_never_copy_source(){
        let s="private-marker-123\nimport json\nx = -7 // 3";
        let a=local_advice(s,&["E0382".into(),"E0515".into()]);
        assert!(a.contains("Ownership:")&&a.contains("Lifetimes:")&&a.contains("Numbers:"));
        assert!(!a.contains("private-marker-123"));
        assert!(a.find("Ownership:").unwrap()<a.find("Numbers:").unwrap());
        assert!(local_advice("",&[]).len()<1000);
        assert_eq!(CARDS.len(),12);
    }
    #[test]
    fn actual_native_interface_hints_are_local_and_scope_specific(){
        let durable=include_str!("../blackchpok_ide/durable_io.py");
        let existing=include_str!("native_durable.rs");
        let advice=local_project_advice(durable);
        assert!(advice.contains("publish_replace")&&advice.contains("replace=false"));
        assert!(existing.contains("fn sync_directory(")&&existing.contains("fn publish_replace("));
        assert!(!existing.contains("fn publish_staged("));
        let context=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        assert!(local_project_advice(&context).contains("select_retention"));
        assert!(local_project_advice("import os").is_empty());
        assert!(!local_advice(durable,&[]).contains("crate::native_durable"));
        assert!(!cloud_advice().contains("crate::native_durable"));
    }
    #[test]
    fn cloud_material_is_fixed_and_handbook_has_all_cards(){
        assert_eq!(cloud_advice(),cloud_advice());
        assert!(cloud_advice().contains("Numbers:"));
        assert!(!cloud_advice().contains("private-marker-123"));
        for c in CARDS{assert!(handbook().contains(c.text));}
    }
}
