//! A reviewed, bounded behavioral screen for the exact published
//! context_policy.py reference. Guardian evaluates const assertions while
//! compiling metadata; no candidate executable, network or host access.
#![forbid(unsafe_code)]
pub const PATH:&str="blackchpok_ide/context_policy.py";
pub const BLOB:&str="785fac896e594b8afc407e42767bb2e4bbd6fe98";
pub const CASES:usize=3*2*8*16;
const HINT:&str="For this exact context policy reference also expose pub const fn migration_retention(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 using your actual implementation. Mode 0 auto, 1 fresh, 2 full; intent 0 non-work, 2 work; flags bits 0 continuation, 1 unfinished, 2 files, 3 semantic_known. Results 1 shallow, 2 medium, 3 deep. Preserve the source behavior and do not create a separate dummy test implementation.";
pub fn hint(source:&str)->&'static str{
    if crate::native_public_migration::git_blob(source.as_bytes())==BLOB{HINT}else{""}
}
const CHECK:&str=r#"
const _: () = {
    let steps = [i32::MIN,-1,0,1,5,6,7,i32::MAX];
    let mut mode = 0;
    while mode < 3 {
        let mut intent = 0;
        while intent <= 2 {
            let mut i = 0;
            while i < steps.len() {
                let mut flags = 0;
                while flags < 16 {
                    let expected = if mode == 1 { 1 }
                    else if mode == 2 { 3 }
                    else if steps[i] < 0 || steps[i] >= 6 || flags & 3 != 0 { 3 }
                    else if flags & 4 != 0 || flags & 8 == 0 || intent == 2 { 2 }
                    else { 1 };
                    // Indexing a one-element array fails const evaluation
                    // when the actual function's result differs.
                    let _: u8 = [0u8; 1][(migration_retention(mode,intent,steps[i],flags) != expected) as usize];
                    flags += 1;
                }
                i += 1;
            }
            intent += 2;
        }
        mode += 1;
    }
};
"#;
pub fn probe_source(path:&str,blob:&str,code:&str)->Option<String>{
    if path!=PATH||blob!=BLOB||code.trim().is_empty()||code.contains('\0')||
        code.len().checked_add(CHECK.len())?>65536{return None;}
    let mut full=code.to_owned();full.push_str(CHECK);Some(full)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn contract_is_pinned_and_never_replaces_candidate(){
        let s=include_str!("../blackchpok_ide/context_policy.py");
        assert_eq!(crate::native_public_migration::git_blob(s.as_bytes()),BLOB);
        assert!(!hint(s).is_empty());assert!(hint("def other(): pass").is_empty());
        let code="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{0}";
        let full=probe_source(PATH,BLOB,code).unwrap();
        assert!(full.starts_with(code));assert!(full.contains("migration_retention(mode,intent,steps[i],flags)"));
        assert!(probe_source(PATH,"changed",code).is_none());
        assert!(probe_source("other.py",BLOB,code).is_none());
        assert_eq!(CASES,768);
    }
}
