//! Read-only source-to-capability planning for modular migration.
//! Path hints are not ownership or generation permission. Reviewed function
//! routes bind an exact Git blob; stale and unknown sources stay visible.
#![forbid(unsafe_code)]
use crate::{native_migration::{decode_json,Json,Source},autonomous_policy::{order_indices,GraphMode}};
use std::collections::{BTreeMap,BTreeSet};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FunctionRoute{
    pub source_path:String,pub source_blob:String,pub source_symbol:String,
    pub start_line:u32,pub end_line:u32,pub module:String,pub capability:String,
    pub target_path:String,pub target_symbol:String,pub action:String,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SourceRoute{
    pub source:Source,pub modules:Vec<String>,pub functions:Vec<FunctionRoute>,
    pub stale_functions:usize,
}
pub struct Plan{
    hints:BTreeMap<String,Vec<String>>,
    reviewed:BTreeMap<String,Vec<FunctionRoute>>,
}
fn invalid()->&'static str{"Invalid modular migration plan"}
fn field<'a>(j:&'a Json,k:&str)->Result<&'a str,&'static str>{
    j.field(k).and_then(Json::text).filter(|s|!s.is_empty()&&s.len()<=1024&&!s.chars().any(char::is_control)).ok_or_else(invalid)
}
fn list<'a>(j:&'a Json,k:&str)->Result<&'a [Json],&'static str>{
    j.field(k).and_then(Json::rows).ok_or_else(invalid)
}
fn number(j:&Json,k:&str)->Result<u32,&'static str>{
    match j.field(k){Some(Json::Number(s))=>s.parse().map_err(|_|invalid()),_=>Err(invalid())}
}
fn path_ok(p:&str,extension:&str)->bool{
    p.ends_with(extension)&&!p.contains(['\\',':'])&&!p.chars().any(char::is_control)
        &&p.split('/').all(|s|!matches!(s,""|"."|".."))
}
fn ident(s:&str)->bool{
    !s.is_empty()&&s.bytes().next().is_some_and(|b|b.is_ascii_alphabetic()||b==b'_')
        &&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')
}
fn oid(s:&str)->bool{
    matches!(s.len(),40|64)&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
}
impl Plan{
    pub fn parse(raw:&[u8])->Result<Self,&'static str>{
        let doc=decode_json(raw).map_err(|_|invalid())?;
        if number(&doc,"schema_version")?!=1||field(&doc,"record_type")?!="architecture_plan_not_runtime_registry"{return Err(invalid());}
        let modules=list(&doc,"modules")?;
        if modules.is_empty()||modules.len()>256{return Err(invalid());}
        let mut ids=BTreeMap::new();let mut caps=BTreeMap::new();
        let mut targets=BTreeMap::<String,BTreeSet<String>>::new();
        let mut hints=BTreeMap::<String,Vec<String>>::new();
        for (i,m) in modules.iter().enumerate(){
            let id=field(m,"id")?;
            if id.len()!=3||!id.starts_with('M')||!id.as_bytes()[1..].iter().all(u8::is_ascii_digit)
                ||ids.insert(id.to_owned(),i).is_some(){return Err(invalid());}
            let native=targets.entry(id.to_owned()).or_default();
            for p in list(m,"native_reference_paths")?{
                let p=p.text().filter(|s|path_ok(s,".rs")&&s.starts_with("rust/")).ok_or_else(invalid)?;
                if !native.insert(p.to_owned()){return Err(invalid());}
            }
            for p in list(m,"python_reference_paths")?{
                let p=p.text().filter(|s|path_ok(s,".py")).ok_or_else(invalid)?;
                let entry=hints.entry(p.to_owned()).or_default();
                if entry.iter().any(|s|s==id){return Err(invalid());}
                entry.push(id.to_owned());
            }
            for c in list(m,"proposed_capability_ids")?{
                let c=c.text().filter(|s|s.len()<=160&&s.contains('.')&&s.split('.').all(ident)).ok_or_else(invalid)?;
                if caps.insert(c.to_owned(),id.to_owned()).is_some(){return Err(invalid());}
            }
        }
        let deps=modules.iter().map(|m|list(m,"depends_on")?.iter().map(|x|
            x.text().and_then(|s|ids.get(s)).copied().ok_or_else(invalid)).collect::<Result<Vec<_>,_>>())
            .collect::<Result<Vec<_>,_>>()?;
        order_indices(&deps,GraphMode::Strict).map_err(|_|invalid())?;
        for v in hints.values_mut(){v.sort();}
        let mut reviewed=BTreeMap::<String,Vec<FunctionRoute>>::new();
        let mut keys=BTreeSet::new();
        for f in list(&doc,"migration_function_routes")?{
            let route=FunctionRoute{source_path:field(f,"source_path")?.into(),source_blob:field(f,"source_blob")?.into(),
                source_symbol:field(f,"source_symbol")?.into(),start_line:number(f,"start_line")?,end_line:number(f,"end_line")?,
                module:field(f,"module")?.into(),capability:field(f,"capability")?.into(),target_path:field(f,"target_path")?.into(),
                target_symbol:field(f,"target_symbol")?.into(),action:field(f,"action")?.into()};
            if !oid(&route.source_blob)||!ident(&route.source_symbol)||!ident(&route.target_symbol)
                ||route.start_line==0||route.end_line<route.start_line||route.end_line>1_048_576
                ||!matches!(route.action.as_str(),"reuse_review"|"extend_review")
                ||!hints.get(&route.source_path).is_some_and(|v|v.contains(&route.module))
                ||caps.get(&route.capability)!=Some(&route.module)
                ||!targets.get(&route.module).is_some_and(|v|v.contains(&route.target_path))
                ||!keys.insert((route.source_path.clone(),route.source_blob.clone(),route.source_symbol.clone())){return Err(invalid());}
            reviewed.entry(route.source_path.clone()).or_default().push(route);
        }
        for v in reviewed.values_mut(){v.sort_by_key(|r|(r.start_line,r.end_line));}
        Ok(Self{hints,reviewed})
    }
    pub fn route(&self,source:&Source)->SourceRoute{
        let rows=self.reviewed.get(&source.path).map(Vec::as_slice).unwrap_or(&[]);
        let functions=rows.iter().filter(|f|f.source_blob==source.blob).cloned().collect::<Vec<_>>();
        SourceRoute{source:source.clone(),modules:self.hints.get(&source.path).cloned().unwrap_or_default(),
            stale_functions:rows.len()-functions.len(),functions}
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    const PLAN:&[u8]=include_bytes!("../docs/NATIVE_MODULE_PLAN.json");
    #[test]
    fn exact_reviewed_route_and_unknown_or_stale_are_not_guessed(){
        let p=Plan::parse(PLAN).unwrap();
        let src=Source{path:"blackchpok_ide/context_policy.py".into(),blob:crate::native_migration_contract::BLOB.into()};
        let route=p.route(&src);
        assert_eq!(route.modules,vec!["M11"]);
        assert_eq!(route.functions.len(),1);
        assert_eq!(route.functions[0].target_symbol,"select_retention");
        let stale=p.route(&Source{blob:"0".repeat(40),..src});
        assert!(stale.functions.is_empty());assert_eq!(stale.stale_functions,1);
        let unknown=p.route(&Source{path:"other.py".into(),blob:"a".repeat(40)});
        assert!(unknown.modules.is_empty()&&unknown.functions.is_empty());
        let cross=p.route(&Source{path:"blackchpok_ide/hardware.py".into(),blob:"a".repeat(40)});
        assert_eq!(cross.modules,vec!["M01","M06"]);assert!(cross.functions.is_empty());
    }
    #[test]
    fn invalid_dependency_or_wrong_capability_owner_refused(){
        let raw=std::str::from_utf8(PLAN).unwrap();
        let cyclic=raw.replacen(r#""depends_on": []"#,r#""depends_on": ["M01"]"#,1);
        assert_ne!(cyclic,raw);assert!(Plan::parse(cyclic.as_bytes()).is_err());
        let wrong=raw.replacen(r#""capability": "context.select""#,r#""capability": "storage.commit""#,1);
        assert_ne!(wrong,raw);assert!(Plan::parse(wrong.as_bytes()).is_err());
    }
}
