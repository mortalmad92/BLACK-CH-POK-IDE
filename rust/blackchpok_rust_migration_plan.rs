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
    pub target_path:String,pub target_symbol:String,pub action:String,pub notes:String,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SourceRoute{
    pub source:Source,pub modules:Vec<String>,pub functions:Vec<FunctionRoute>,
    pub stale_functions:usize,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct MapEntry{
    pub source_path:String,pub source_blob:String,pub primary_module:String,
    pub submodule:String,pub candidate_capabilities:Vec<String>,
    pub secondary_modules:Vec<String>,pub disposition:String,
}
/// One module owns each proposed capability. Source paths are review hints,
/// not authority to execute code, change a route or grant permissions.
pub struct Module{
    pub id:String,
    pub label:String,
    pub capabilities:Vec<String>,
    pub paths:Vec<String>,
    pub depends:Vec<String>,
    pub consumers:Vec<String>,
}
pub struct Plan{
    modules:Vec<Module>,
    owners:BTreeMap<String,String>,
    hints:BTreeMap<String,Vec<String>>,
    reviewed:BTreeMap<String,Vec<FunctionRoute>>,
    source_map:BTreeMap<String,MapEntry>,
}
/// Advisory order bound to immutable inventory slots; never reindex Store.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SourceSchedule{
    sources:Vec<Source>,
    indices:Vec<usize>,
    pub exact:usize,
    pub stale:usize,
    pub unknown:usize,
    pub fallback:bool,
}
impl SourceSchedule{
    pub fn inventory(sources:&[Source])->Self{
        Self{sources:sources.to_vec(),indices:(0..sources.len()).collect(),exact:0,stale:0,unknown:0,fallback:true}
    }
    pub fn indices_for(&self,sources:&[Source])->Option<&[usize]>{
        (self.sources.as_slice()==sources).then_some(self.indices.as_slice())
    }
    /// SR-09: port Python nightly dependency_order's pinned static-import
    /// priority using the existing shared advisory graph. Family ordering
    /// is the tie-breaker, not permission to link candidate modules.
    /// Every original inventory slot survives cycles and unavailable input.
    pub fn prefer_imports(&mut self,sources:&[Source],mut read:impl FnMut(&Source)->Option<String>)->Result<ImportScheduleCounts,&'static str>{
        let order=self.indices_for(sources).ok_or_else(invalid)?.to_vec();
        let index=ImportIndex::new(sources)?;
        let ranks=order.iter().enumerate().map(|(rank,&slot)|(sources[slot].path.as_str(),rank)).collect::<BTreeMap<_,_>>();
        let mut graph=Vec::with_capacity(order.len());
        let mut counts=ImportScheduleCounts::default();
        for (rank,&slot) in order.iter().enumerate(){
            let source=&sources[slot];
            let mut edges=BTreeSet::new();
            if let Some(text)=read(source).filter(|s|s.len()<=512*1024&&crate::native_migration_parts::source_matches(source,s)){
                let outline=crate::native_migration_parts::planning_outline(&text);
                if outline.lexical_scan_finished{
                    counts.scanned+=1;
                    for row in index.inspect(source,&outline){
                        // Python includes conservative candidates even if a
                        // from-import names an attribute rather than a module.
                        // No generated Rust path, network lookup or import execution.
                        for candidate in row.candidates{
                            if let Some(&dep)=ranks.get(candidate.path.as_str()){
                                if dep!=rank{edges.insert(dep);}
                            }
                        }
                    }
                }else{counts.unavailable+=1;}
            }else{counts.unavailable+=1;}
            counts.edges+=edges.len();
            graph.push(edges.into_iter().collect::<Vec<_>>());
        }
        let priority=order_indices(&graph,GraphMode::MigrationAdvisory)?;
        self.indices=priority.into_iter().map(|rank|order[rank]).collect();
        Ok(counts)
    }
}
#[derive(Default,Debug,PartialEq,Eq)]
pub struct ImportScheduleCounts{pub scanned:usize,pub unavailable:usize,pub edges:usize}
/// A review task is a declaration candidate, not an executable migration job.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ReviewState{
    ReviewedReference, NeedsRoute, AmbiguousSymbol, StaleOrUnknownMap,
    NonProductReview, IncompleteScan,
}
#[derive(Debug,PartialEq,Eq)]
pub struct DeclarationReview{
    pub line:usize,pub name:String,pub kind:&'static str,pub state:ReviewState,
}
#[derive(Debug,PartialEq,Eq)]
pub struct SourceReview{
    pub outline:crate::native_migration_parts::PlanningOutline,
    pub unconfirmed_symbols:Vec<String>,
    pub module:Option<String>,
    pub lexical_finished:bool,
    pub declarations:Vec<DeclarationReview>,
    pub unconfirmed_routes:usize,
    pub stale_routes:usize,
}
#[derive(Default,Debug,PartialEq,Eq)]
pub struct ReviewCounts{
    pub sources:usize,pub unavailable:usize,pub incomplete:usize,
    pub declarations:usize,pub referenced:usize,pub needs_route:usize,
    pub ambiguous:usize,pub unmapped:usize,pub non_product:usize,
    pub partial:usize,pub unconfirmed_routes:usize,pub stale_routes:usize,
}
impl ReviewCounts{
    pub fn observe(&mut self,review:Option<&SourceReview>){
        self.sources+=1;
        let Some(row)=review else{self.unavailable+=1;return;};
        if !row.lexical_finished{self.incomplete+=1;}
        self.unconfirmed_routes+=row.unconfirmed_routes;self.stale_routes+=row.stale_routes;
        for d in &row.declarations{
            self.declarations+=1;
            match d.state{
                ReviewState::ReviewedReference=>self.referenced+=1,
                ReviewState::NeedsRoute=>self.needs_route+=1,
                ReviewState::AmbiguousSymbol=>self.ambiguous+=1,
                ReviewState::StaleOrUnknownMap=>self.unmapped+=1,
                ReviewState::NonProductReview=>self.non_product+=1,
                ReviewState::IncompleteScan=>self.partial+=1,
            }
        }
    }
}
/// Repository-local import candidates, never a resolved Python runtime graph.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ImportState{TrackedCandidate,Ambiguous,Unresolved,SelfReference,IncompleteScan}
#[derive(Debug,PartialEq,Eq)]
pub struct ImportReview{
    pub line:usize,pub hint:String,pub state:ImportState,pub candidates:Vec<Source>,
}
pub struct ImportIndex<'a>{paths:BTreeMap<&'a str,&'a Source>}
impl<'a> ImportIndex<'a>{
    pub fn new(sources:&'a [Source])->Result<Self,&'static str>{
        let mut paths=BTreeMap::new();
        for s in sources{
            if !path_ok(&s.path,".py")||!oid(&s.blob)||paths.insert(s.path.as_str(),s).is_some(){return Err(invalid());}
        }
        Ok(Self{paths})
    }
    fn candidates(&self,module:&str,out:&mut BTreeSet<String>){
        if module.is_empty()||!module.split('.').all(ident){return;}
        let p=module.replace('.',"/");
        for path in [format!("{p}.py"),format!("{p}/__init__.py")]{
            if self.paths.contains_key(path.as_str()){out.insert(path);}
        }
    }
    pub fn inspect(&self,source:&Source,outline:&crate::native_migration_parts::PlanningOutline)->Vec<ImportReview>{
        outline.import_refs.iter().map(|r|{
            let hint=match &r.member{Some(m)=>format!("{} import {m}",r.module),None=>r.module.clone()};
            let mut paths=BTreeSet::new();
            let dots=r.module.bytes().take_while(|&b|b==b'.').count();
            let base=if dots==0{Some(r.module.clone())}else{
                let mut parent=source.path.split('/').collect::<Vec<_>>();
                parent.pop();
                if parent.len()<dots||!parent.iter().all(|s|ident(s)){None}else{
                    parent.truncate(parent.len()-(dots-1));
                    let suffix=&r.module[dots..];
                    let mut base=parent.join(".");
                    if !suffix.is_empty(){base.push('.');base.push_str(suffix);}
                    Some(base)
                }
            };
            if outline.lexical_scan_finished{
                if let Some(base)=base{
                    // Match Python pinned_import_targets: a bare relative
                    // from-import names a member module, not the package
                    // initializer itself. Unknown/wildcard members do not
                    // authorize a guessed package edge.
                    if dots==0||r.module.len()>dots{self.candidates(&base,&mut paths);}
                    if let Some(member)=&r.member{
                        if ident(member){self.candidates(&format!("{base}.{member}"),&mut paths);}
                    }
                }
            }
            let candidates=paths.iter().filter_map(|p|self.paths.get(p.as_str()).map(|s|(**s).clone())).collect::<Vec<_>>();
            let state=if !outline.lexical_scan_finished{ImportState::IncompleteScan}
                else{match candidates.as_slice(){
                    []=>ImportState::Unresolved,
                    [s] if s.path==source.path=>ImportState::SelfReference,
                    [_]=>ImportState::TrackedCandidate,
                    _=>ImportState::Ambiguous,
                }};
            ImportReview{line:r.line,hint,state,candidates}
        }).collect()
    }
}
#[derive(Default,Debug,PartialEq,Eq)]
pub struct ImportCounts{
    pub tracked:usize,pub ambiguous:usize,pub unresolved:usize,pub self_reference:usize,pub partial:usize,
}
impl ImportCounts{
    pub fn observe(&mut self,r:&ImportReview){
        match r.state{
            ImportState::TrackedCandidate=>self.tracked+=1,
            ImportState::Ambiguous=>self.ambiguous+=1,
            ImportState::Unresolved=>self.unresolved+=1,
            ImportState::SelfReference=>self.self_reference+=1,
            ImportState::IncompleteScan=>self.partial+=1,
        }
    }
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
        Self::blackchpok_validate_document(&doc)
    }
    // Keep decoding and semantic validation separate. Both compact and
    // formatted documents use exactly the same ownership/graph checks.
    fn blackchpok_validate_document(doc:&Json)->Result<Self,&'static str>{
        if number(doc,"schema_version")?!=1||field(doc,"record_type")?!="architecture_plan_not_runtime_registry"{return Err(invalid());}
        let modules=list(doc,"modules")?;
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
        for f in list(doc,"migration_function_routes")?{
            let route=FunctionRoute{source_path:field(f,"source_path")?.into(),source_blob:field(f,"source_blob")?.into(),
                source_symbol:field(f,"source_symbol")?.into(),start_line:number(f,"start_line")?,end_line:number(f,"end_line")?,
                module:field(f,"module")?.into(),capability:field(f,"capability")?.into(),target_path:field(f,"target_path")?.into(),
                target_symbol:field(f,"target_symbol")?.into(),action:field(f,"action")?.into(),notes:field(f,"notes")?.into()};
            if !oid(&route.source_blob)||!route.source_symbol.split('.').all(ident)||!ident(&route.target_symbol)||route.notes.len()>512
                ||route.start_line==0||route.end_line<route.start_line||route.end_line>1_048_576
                ||!matches!(route.action.as_str(),"reuse_review"|"extend_review")
                ||!hints.get(&route.source_path).is_some_and(|v|v.contains(&route.module))
                ||caps.get(&route.capability)!=Some(&route.module)
                ||!targets.get(&route.module).is_some_and(|v|v.contains(&route.target_path))
                ||!keys.insert((route.source_path.clone(),route.source_blob.clone(),route.source_symbol.clone())){return Err(invalid());}
            reviewed.entry(route.source_path.clone()).or_default().push(route);
        }
        for v in reviewed.values_mut(){v.sort_by_key(|r|(r.start_line,r.end_line));}
        let map=doc.field("source_migration_map").ok_or_else(invalid)?;
        if field(map,"kind")?!="complete_file_inventory_candidate_decomposition"||!oid(field(map,"baseline_commit")?){return Err(invalid());}
        let mut groups=BTreeMap::new();
        for g in list(map,"submodules")?{
            let id=field(g,"id")?;let module=field(g,"module")?;
            let prefix=format!("{module}.");
            if !ids.contains_key(module)||!id.strip_prefix(&prefix).is_some_and(ident){return Err(invalid());}
            let cs=list(g,"capability_ids")?.iter().map(|x|x.text().filter(|c|caps.get(*c).is_some_and(|m|m==module)).map(str::to_owned).ok_or_else(invalid)).collect::<Result<Vec<_>,_>>()?;
            if cs.is_empty()||cs.iter().collect::<BTreeSet<_>>().len()!=cs.len(){return Err(invalid());}
            let role=field(g,"disposition")?;
            if !matches!(role,"product_reference"|"composition_reference"|"compatibility_reference"|"development_reference")
                ||groups.insert(id.to_owned(),(module.to_owned(),cs,role.to_owned())).is_some(){return Err(invalid());}
        }
        let mut source_map=BTreeMap::new();
        for row in list(map,"sources")?{
            let primary=field(row,"primary_module")?;let sub=field(row,"submodule")?;
            let (owner,cs,role)=groups.get(sub).ok_or_else(invalid)?;
            let path=field(row,"source_path")?;let blob=field(row,"source_blob")?;
            let candidates=list(row,"candidate_capabilities")?.iter().map(|x|x.text().map(str::to_owned).ok_or_else(invalid)).collect::<Result<Vec<_>,_>>()?;
            let secondary=list(row,"secondary_modules")?.iter().map(|x|x.text().filter(|m|*m!=primary&&ids.contains_key(*m)).map(str::to_owned).ok_or_else(invalid)).collect::<Result<Vec<_>,_>>()?;
            if !path_ok(path,".py")||!oid(blob)||owner!=primary||cs!=&candidates||role!=field(row,"disposition")?
                ||secondary.iter().collect::<BTreeSet<_>>().len()!=secondary.len()
                ||field(row,"analysis_level")?!="file_route_candidate"||field(row,"function_review")?!="required"{return Err(invalid());}
            let entry=MapEntry{source_path:path.to_owned(),source_blob:blob.to_owned(),primary_module:primary.to_owned(),submodule:sub.to_owned(),
                candidate_capabilities:candidates,secondary_modules:secondary,disposition:role.clone()};
            if source_map.insert(path.to_owned(),entry).is_some(){return Err(invalid());}
        }
        if source_map.is_empty()||source_map.len()!=number(map,"inventory_count")? as usize{return Err(invalid());}
        let names=modules.iter().map(|m|field(m,"id")).collect::<Result<Vec<_>,_>>()?;
        let mut catalog=Vec::new();
        for (index,m) in modules.iter().enumerate(){
            let id=names[index];
            let mut impact=BTreeSet::from([index]);
            loop{
                let before=impact.len();
                for (i,edges) in deps.iter().enumerate(){
                    if edges.iter().any(|n|impact.contains(n)){impact.insert(i);}
                }
                if before==impact.len(){break;}
            }
            impact.remove(&index);
            catalog.push(Module{
                id:id.into(),label:field(m,"label")?.into(),
                capabilities:caps.iter().filter(|(_,owner)|owner.as_str()==id).map(|(c,_)|c.clone()).collect(),
                paths:targets[id].iter().cloned().collect(),
                depends:deps[index].iter().map(|&i|names[i].to_owned()).collect(),
                consumers:impact.into_iter().map(|i|names[i].to_owned()).collect(),
            });
        }
        Ok(Self{hints,reviewed,source_map,modules:catalog,owners:caps})
    }
    /// Dependency-first module order is advisory. Unknown/stale sources
    /// are visited last, never dropped. Receipts retain original indices.
    pub fn schedule(&self,sources:&[Source])->Result<SourceSchedule,&'static str>{
        let ids=self.modules.iter().enumerate().map(|(i,m)|(m.id.as_str(),i)).collect::<BTreeMap<_,_>>();
        let deps=self.modules.iter().map(|m|m.depends.iter().map(|d|
            ids.get(d.as_str()).copied().ok_or_else(invalid)).collect::<Result<Vec<_>,_>>())
            .collect::<Result<Vec<_>,_>>()?;
        let order=order_indices(&deps,GraphMode::Strict)?;
        let mut rank=vec![0;self.modules.len()];
        for (i,module) in order.into_iter().enumerate(){rank[module]=i;}
        let mut scheduled=SourceSchedule::inventory(sources);
        scheduled.fallback=false;
        let mut keyed=Vec::with_capacity(sources.len());
        for (i,source) in sources.iter().enumerate(){
            let key=if let Some(row)=self.mapped_source(source){
                scheduled.exact+=1;
                (rank[*ids.get(row.primary_module.as_str()).ok_or_else(invalid)?],i)
            }else if self.has_map_path(&source.path){
                scheduled.stale+=1;(self.modules.len(),i)
            }else{
                scheduled.unknown+=1;(self.modules.len(),i)
            };
            keyed.push(key);
        }
        keyed.sort_unstable();
        scheduled.indices=keyed.into_iter().map(|(_,i)|i).collect();
        Ok(scheduled)
    }
    /// Inspect exact source bytes locally. Unknown/stale map rows and
    /// partial/ambiguous lexical results are never promoted to reviewed work.
    /// SHA-1 is Git identity, not security or semantic acceptance evidence.
    pub fn review_source(&self,source:&Source,text:&str)->Option<SourceReview>{
        if text.len()>1024*1024||text.contains('\0')||crate::blackchpok_public_migration::blackchpok_git_blob(text.as_bytes())!=source.blob{return None;}
        let outline=crate::native_migration_parts::planning_outline(text);
        let routes=self.route(source);
        let map=self.mapped_source(source);
        let mut names=BTreeMap::<&str,usize>::new();
        for d in &outline.declarations{*names.entry(d.name.as_str()).or_default()+=1;}
        let lines=text.lines().count();
        let matching=|f:&FunctionRoute,d:&crate::native_migration_parts::Declaration|{
            d.line==f.start_line as usize&&d.name==f.source_symbol
                &&matches!(d.kind,"function"|"async_function")
                &&f.end_line as usize<=lines&&names.get(d.name.as_str())==Some(&1)
        };
        let unconfirmed_symbols=routes.functions.iter().filter(|f|
            !outline.lexical_scan_finished||!outline.declarations.iter().any(|d|matching(f,d)))
            .map(|f|f.source_symbol.clone()).collect::<Vec<_>>();
        let unconfirmed_routes=unconfirmed_symbols.len();
        let declarations=outline.declarations.iter().map(|d|{
            let state=if !outline.lexical_scan_finished{ReviewState::IncompleteScan}
                else if names.get(d.name.as_str())!=Some(&1){ReviewState::AmbiguousSymbol}
                else if let Some(m)=map{
                    if m.disposition!="product_reference"{ReviewState::NonProductReview}
                    else if routes.functions.iter().any(|f|matching(f,d)){ReviewState::ReviewedReference}
                    else{ReviewState::NeedsRoute}
                }else{ReviewState::StaleOrUnknownMap};
            DeclarationReview{line:d.line,name:d.name.clone(),kind:d.kind,state}
        }).collect();
        Some(SourceReview{module:map.map(|m|m.primary_module.clone()),lexical_finished:outline.lexical_scan_finished,
            declarations,unconfirmed_routes,stale_routes:routes.stale_functions,outline,unconfirmed_symbols})
    }
    pub fn modules(&self)->&[Module]{&self.modules}
    pub fn owner(&self,capability:&str)->Option<&str>{self.owners.get(capability).map(String::as_str)}
    pub fn mapped(&self,id:&str)->impl Iterator<Item=&MapEntry>{
        let id=id.to_owned();
        self.source_map.values().filter(move |r|r.primary_module==id)
    }
    pub fn shared()->Result<&'static Plan,&'static str>{
        static PLAN:std::sync::OnceLock<Result<Plan,&'static str>>=std::sync::OnceLock::new();
        PLAN.get_or_init(||Plan::parse(include_bytes!("../docs/NATIVE_MODULE_PLAN.json"))).as_ref().map_err(|e|*e)
    }
    pub fn mapped_source(&self,source:&Source)->Option<&MapEntry>{
        self.source_map.get(&source.path).filter(|m|m.source_blob==source.blob)
    }
    pub fn has_map_path(&self,path:&str)->bool{self.source_map.contains_key(path)}
    pub fn mapped_count(&self)->usize{self.source_map.len()}
    pub fn route(&self,source:&Source)->SourceRoute{
        let rows=self.reviewed.get(&source.path).map(Vec::as_slice).unwrap_or(&[]);
        let functions=rows.iter().filter(|f|f.source_blob==source.blob).cloned().collect::<Vec<_>>();
        SourceRoute{source:source.clone(),modules:self.hints.get(&source.path).cloned().unwrap_or_default(),
            stale_functions:rows.len()-functions.len(),functions}
    }
}
// Reviewed exact canonical context implementation: optional budget and
// exact passage projection additions at 57ff35d, with unchanged required
// retention/budget API; both retention functions are now const so the
// same implementation can satisfy the isolated normalized oracle.
// Never derive this pin from the runtime input.
pub(crate) const BLACKCHPOK_REVIEWED_CONTEXT_SHA256:&str="1f0fdd213b8ada0c098e427932b9f8194369b52d1f31800a5e91a342da9d02a2";
fn blackchpok_reviewed_context_source(raw:&str)->Option<String>{
    let target=raw.replace("\r\n","\n");
    (crate::native_migration_compiler::sha256(target.as_bytes())==BLACKCHPOK_REVIEWED_CONTEXT_SHA256).then_some(target)
}
/// Narrow reviewed-reuse candidate for a real missing native ABI module
/// failure on the exact pinned context-policy source. This is a new
/// candidate, not a linked receipt for the failed model bytes. The
/// existing normalized Rust ABI is re-exported for the oracle; no
/// new implementation or generated module is fabricated.
pub(crate) fn blackchpok_reviewed_reuse_candidate(consumer:&Source,draft:&str,
    meta:&crate::native_migration_compiler::Receipt)->Option<String>{
    use crate::native_migration_compiler::{Receipt,State};
    use crate::native_migration_contract::{PATH,BLOB};
    if consumer.path!=PATH||consumer.blob!=BLOB||meta.state!=State::Failed||
        !meta.codes.iter().any(|code|code=="E0583")||
        !draft.lines().any(|line|line.trim()=="mod point_edit;")||
        Receipt::decode(meta.encode().as_bytes(),draft,&meta.image).is_err(){return None;}
    let plan=Plan::shared().ok()?;
    plan.mapped_source(consumer)?;
    let route=plan.route(consumer);
    if plan.owner("context.select")!=Some("M11")||route.functions.len()!=1||
        !route.functions.iter().any(|f|f.source_symbol=="retention"&&f.target_symbol=="select_retention"&&
            f.capability=="context.select"&&f.module=="M11"&&f.action=="reuse_review"&&
            f.target_path=="rust/blackchpok_context_policy.rs"){return None;}
    let target=blackchpok_reviewed_context_source(include_str!("blackchpok_context_policy.rs"))?;
    let candidate=format!("// BC-REVIEWED-REUSE-1 {} {}\n{target}\npub use self::retention as migration_retention;\n",consumer.blob,BLACKCHPOK_REVIEWED_CONTEXT_SHA256);
    crate::native_migration_compiler::blackchpok_metadata_payload(&candidate).ok()?;
    crate::native_migration_contract::probe_source(PATH,BLOB,&candidate)?;
    Some(candidate)
}
/// Bounded SR-09 trial. Only ship the compiled-in, reviewed implementation
/// to local Guardian. No target path from a draft or workspace is opened.
pub(crate) fn blackchpok_interface_snapshot(consumer:&Source,draft:&str)->Option<String>{
    use crate::native_migration_compiler::sha256;
    if draft.len()>65536{return None;}
    let mentions=|path:&str|draft.match_indices(path).any(|(pos,_)|{
        let boundary=|c:char|!c.is_alphanumeric()&&c!='_';
        draft[..pos].chars().next_back().map_or(true,boundary)
            &&draft[pos+path.len()..].chars().next().map_or(true,boundary)
    });
    // SR-09 G5: QueueExecutor.next_task -> TaskQueue.next_pending.
    // Only the pure scoped selection port is offered, never dispatch or
    // storage authority. The local native queue still owns reservation.
    if consumer.path=="blackchpok_ide/task_executor.py"{
        let prefixed=mentions("crate::blackchpok_autonomous_policy");
        if consumer.blob!="ad81885d56b72a9ee603245e97d2b5006f9a7cd8"
            ||(!mentions("crate::autonomous_policy")&&!prefixed)
            ||(!mentions("next_ready")&&!(prefixed&&mentions("blackchpok_next_ready"))){return None;}
        let plan=Plan::shared().ok()?;
        let mapped=plan.mapped_source(consumer)?;
        if mapped.primary_module!="M17"||mapped.disposition!="product_reference"
            ||plan.owner("task.claim")!=Some("M07"){return None;}
        let dependency=Source{path:"blackchpok_ide/queue_engine.py".into(),blob:"e13adcfb39921cf14a8dae00ba2e6f23240dcac0".into()};
        plan.mapped_source(&dependency)?;
        let route=plan.route(&dependency);
        if route.functions.iter().filter(|f|f.source_symbol=="TaskQueue.next_pending"
            &&f.target_symbol=="next_ready"&&f.capability=="task.claim"&&f.module=="M07"
            &&f.action=="extend_review"&&f.target_path=="rust/blackchpok_autonomous_policy.rs").count()!=1{return None;}
        let target=include_str!("blackchpok_autonomous_policy.rs").replace("\r\n","\n");
        if sha256(target.as_bytes())!="2bd034419d90255450f809fa06d7cd77ed0f66bad3b025501778f01c0d96fcdf"{return None;}
        // Match only the existing reviewed queue-selection alias in
        // point_edit_ffi. Other prefixed APIs remain outside this trial.
        let alias=if prefixed{"pub mod blackchpok_autonomous_policy { pub use super::autonomous_policy::{QueueTask,QueueGate,TaskStatus,next_ready,next_ready as blackchpok_next_ready}; }\n"}else{""};
        let snapshot=format!("// SR09 {} {} {}\npub mod autonomous_policy {{\n{target}\n}}\n{alias}pub mod task_executor {{\n{draft}\n}}\n",consumer.blob,dependency.blob,sha256(draft.as_bytes()));
        return (snapshot.len()<=65536).then_some(snapshot);
    }
    if consumer.path!="blackchpok_ide/agent.py"||consumer.blob!="e15bd5e1740aa76d4fb0380f5523af20367ed7ab"{return None;}
    let prefixed=mentions("crate::blackchpok_context_policy");
    let retention=mentions("crate::context_policy")||prefixed;
    // The canonical prefixed module owns both reviewed context capabilities.
    // Require both existing route pins before exposing their narrow aliases;
    // do not infer an API from the spelling of an untrusted draft.
    let budget=prefixed||mentions("crate::context_budget")||["bounded_output_tokens","working_window","plan"]
        .iter().any(|name|retention&&mentions(name));
    if !retention&&!budget{return None;}
    let plan=Plan::shared().ok()?;
    plan.mapped_source(consumer)?;
    use crate::native_migration_contract::{PATH,BLOB,BUDGET_PATH,BUDGET_BLOB};
    let mut pins=String::new();
    for (needed,path,blob,capability,symbols) in [
        (retention,PATH,BLOB,"context.select",
            &[("retention","select_retention")][..]),
        (budget,BUDGET_PATH,BUDGET_BLOB,"context.budget",
            &[("bounded_output_tokens","bounded_output_tokens"),("working_window","working_window"),("plan","plan")][..]),
    ]{
        if !needed{continue;}
        let route=plan.route(&Source{path:path.into(),blob:blob.into()});
        if plan.owner(capability)!=Some("M11")||route.functions.len()!=symbols.len()
            ||!symbols.iter().all(|&(from,to)|route.functions.iter().any(|f|
                f.source_symbol==from&&f.target_symbol==to&&f.capability==capability&&f.module=="M11"
                &&f.action=="reuse_review"&&f.target_path=="rust/blackchpok_context_policy.rs")){return None;}
        if !pins.is_empty(){pins.push(' ');}
        pins.push_str(blob);
    }
    let target=blackchpok_reviewed_context_source(include_str!("blackchpok_context_policy.rs"))?;
    // Only the reviewed budget API and its parameter/result types are re-exported.
    let alias=if budget{"pub mod context_budget { pub use crate::context_policy::{BudgetRequest,Budget,BudgetError,WindowMode,bounded_output_tokens,working_window,plan}; }\n"}else{""};
    let canonical=if prefixed{
        "pub mod blackchpok_context_policy { pub use super::context_policy::{Retention,RetentionMode,TaskFacts,select_retention,select_retention as blackchpok_select_retention,BudgetRequest,Budget,BudgetError,WindowMode,bounded_output_tokens,bounded_output_tokens as blackchpok_bounded_output_tokens,working_window,working_window as blackchpok_working_window,plan,plan as blackchpok_plan}; }\n"
    }else{""};
    let snapshot=format!("// SR09 {} {pins} {}\npub mod context_policy {{\n{target}\n}}\n{alias}{canonical}pub mod agent {{\n{draft}\n}}\n",consumer.blob,sha256(draft.as_bytes()));
    (snapshot.len()<=65536).then_some(snapshot)
}
/// SR-09: a linked diagnostic is a prompt-only projection, never a
/// standalone compiler receipt or a permission to modify a dependency.
/// The private field prevents callers from constructing an unverified view.
pub struct InterfaceDiagnostics{
    view:crate::native_migration_compiler::Receipt,
}
impl InterfaceDiagnostics{
    pub(crate) fn view(&self,meta:&crate::native_migration_compiler::Receipt)->Option<&crate::native_migration_compiler::Receipt>{
        (self.view.sha256==meta.sha256&&self.view.image==meta.image
            &&meta.state==crate::native_migration_compiler::State::Failed).then_some(&self.view)
    }
}
pub(crate) fn blackchpok_interface_diagnostics(consumer:&Source,draft:&str,
    meta:&crate::native_migration_compiler::Receipt,linked:&crate::native_migration_compiler::Receipt)->Option<InterfaceDiagnostics>{
    use crate::native_migration_compiler::{Receipt,State};
    if meta.state!=State::Failed||linked.state!=State::Failed{return None;}
    Receipt::decode(meta.encode().as_bytes(),draft,&meta.image).ok()?;
    let snapshot=interface_snapshot(consumer,draft)?;
    if linked.image!=meta.image{return None;}
    let verified=Receipt::decode(linked.encode().as_bytes(),&snapshot,&meta.image).ok()?;
    // A verified linked failure may contain typed codes but no primary
    // spans. Retain those codes as a whole-candidate advisory view rather
    // than falling back to the obsolete standalone missing-module error.
    // No location or machine suggestion is invented.
    if verified.locations.is_empty(){
        if verified.codes.is_empty(){return None;}
        return Some(InterfaceDiagnostics{view:Receipt{
            codes:verified.codes,locations:vec![],suggestions:vec![],..meta.clone()
        }});
    }
    // The snapshot builder appends the exact unchanged draft as its final
    // sibling module. Project only positions inside that byte range.
    let suffix=format!("{draft}\n}}\n");
    let prefix=snapshot.strip_suffix(&suffix)?;
    let offset=u32::try_from(prefix.bytes().filter(|b|*b==b'\n').count()).ok()?;
    let mut locations=Vec::new();
    for loc in verified.locations{
        let Some(line)=loc.line.checked_sub(offset).filter(|n|*n>0)else{continue;};
        let Some(text)=draft.lines().nth((line-1) as usize)else{continue;};
        if loc.column as usize>text.chars().count().saturating_add(1){continue;}
        if loc.code!="syntax"&&!verified.codes.contains(&loc.code){continue;}
        locations.push(crate::native_migration_compiler::Location{line,..loc});
    }
    if locations.is_empty(){return None;}
    let codes=verified.codes.into_iter().filter(|code|locations.iter().any(|loc|&loc.code==code)).collect();
    let view=Receipt{codes,locations,suggestions:vec![],..meta.clone()};
    Some(InterfaceDiagnostics{view})
}
/// Public planning metadata only; source-only matching requires a unique
/// exact Git blob. This cannot authorize generation or source export.
pub(crate) fn blackchpok_model_route_hint(source:&str,path:Option<&str>)->String{
    if source.len()>1024*1024{return String::new();}
    let Ok(plan)=Plan::shared()else{return String::new();};
    let blob=crate::blackchpok_public_migration::blackchpok_git_blob(source.as_bytes());
    let row=if let Some(path)=path{plan.source_map.get(path).filter(|r|r.source_blob==blob)}
        else{let mut matches=plan.source_map.values().filter(|r|r.source_blob==blob);
            let first=matches.next();if matches.next().is_some(){None}else{first}};
    let Some(row)=row else{return String::new();};
    let mut hint=format!("Target planning hint: {} ({}). Review {}; reuse existing shared behavior. Standalone candidate only; integration and function boundaries require review.",
        row.submodule,row.disposition,row.candidate_capabilities.join(", "));
    // Only embedded, reviewed public metadata bound to the exact source
    // blob. Never send arbitrary extracted source names or private context.
    let routes=plan.reviewed.get(&row.source_path).map(Vec::as_slice).unwrap_or(&[]);
    let exact=routes.iter().filter(|f|f.source_blob==blob);
    for f in exact.take(8){
        use std::fmt::Write;
        let _=write!(hint,"\nReview reference: {} lines {}-{} -> {}::{} [{}; {}].",
            f.source_symbol,f.start_line,f.end_line,f.target_path,f.target_symbol,f.capability,f.action);
        let _=write!(hint," {}",f.notes);
    }
    if routes.iter().filter(|f|f.source_blob==blob).count()>8{
        hint.push_str("\nAdditional reviewed references require local review.");
    }
    if !routes.is_empty(){hint.push_str("\nReferences are not proven parity. Preserve standalone compilation; do not invent imports or bypass Guardian.");}
    hint
}
// Compatibility exports: the same function items, not wrappers.
pub(crate) use self::blackchpok_interface_snapshot as interface_snapshot;
pub(crate) use self::blackchpok_interface_diagnostics as interface_diagnostics;
pub(crate) use self::blackchpok_model_route_hint as model_route_hint;

#[cfg(test)]
mod tests{
    use super::*;
    const PLAN:&[u8]=include_bytes!("../docs/NATIVE_MODULE_PLAN.json");
    #[test]
    fn executor_queue_linkage_is_exact_and_scoped(){
        let mut src=Source{path:"blackchpok_ide/task_executor.py".into(),blob:"ad81885d56b72a9ee603245e97d2b5006f9a7cd8".into()};
        let code="use crate::autonomous_policy::next_ready;";
        let snapshot=interface_snapshot(&src,code).expect("missing reviewed task selection");
        assert!(snapshot.contains("e13adcfb39921cf14a8dae00ba2e6f23240dcac0"));
        assert!(snapshot.contains("pub mod task_executor {"));
        assert!(snapshot.contains("pub fn next_ready("));
        assert!(!snapshot.contains("pub mod native_queue"));
        assert!(interface_snapshot(&src,"use crate::autonomous_policy_extra::next_ready;").is_none());
        assert!(interface_snapshot(&src,"use crate::autonomous_policy::next_ready_other;").is_none());
        assert!(interface_snapshot(&src,&code.repeat(2000)).is_none());
        src.blob="a".repeat(40);
        assert!(interface_snapshot(&src,code).is_none());
        src.path="blackchpok_ide/other.py".into();
        src.blob="ad81885d56b72a9ee603245e97d2b5006f9a7cd8".into();
        assert!(interface_snapshot(&src,code).is_none());
    }
    #[test]
    fn blackchpok_prefixed_interface_uses_existing_reviewed_owners(){
        use crate::native_migration_compiler::{sha256,Receipt,State,Location};
        let agent=Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()};
        let draft="use crate::blackchpok_context_policy::{Retention,RetentionMode,TaskFacts,blackchpok_select_retention};\npub fn depth(steps:i32)->Retention { blackchpok_select_retention(RetentionMode::Auto,TaskFacts { steps,..Default::default() }) }";
        let snapshot=interface_snapshot(&agent,draft).unwrap();
        assert!(snapshot.contains(crate::native_migration_contract::BLOB));
        assert!(snapshot.contains(crate::native_migration_contract::BUDGET_BLOB));
        assert!(snapshot.contains("select_retention as blackchpok_select_retention"));
        assert!(snapshot.contains("bounded_output_tokens as blackchpok_bounded_output_tokens"));
        assert_eq!(snapshot.matches("pub const fn select_retention(").count(),1);
        assert_eq!(snapshot.matches("pub fn bounded_output_tokens(").count(),1);
        assert!(snapshot.ends_with(&format!("{draft}\n}}\n")));
        assert!(!snapshot.contains("estimate_kv as blackchpok_estimate_kv"));
        // These are real aliases of the canonical library, not generated APIs.
        let _:fn(crate::context_policy::RetentionMode,crate::context_policy::TaskFacts)->crate::context_policy::Retention=
            crate::blackchpok_context_policy::blackchpok_select_retention;
        let _:fn(u32,u32,u32,Option<u32>)->Result<u32,crate::context_policy::BudgetError>=
            crate::blackchpok_context_policy::blackchpok_bounded_output_tokens;
        let budget="use crate::blackchpok_context_policy::{BudgetError,blackchpok_bounded_output_tokens};\npub fn cap(w:u32,p:u32,r:u32)->Result<u32,BudgetError>{blackchpok_bounded_output_tokens(w,p,r,None)}";
        assert!(interface_snapshot(&agent,budget).unwrap().ends_with(&format!("{budget}\n}}\n")));
        // Preserve legacy snapshot format and avoid false prefix matches.
        let legacy=interface_snapshot(&agent,"use crate::context_policy::Retention;").unwrap();
        assert!(!legacy.contains("pub mod blackchpok_context_policy {"));
        assert!(interface_snapshot(&agent,"use crate::blackchpok_context_policy_extra::Retention;").is_none());
        assert!(interface_snapshot(&Source{blob:"a".repeat(40),..agent.clone()},draft).is_none());
        assert!(interface_snapshot(&agent,&draft.repeat(500)).is_none());

        let queue=Source{path:"blackchpok_ide/task_executor.py".into(),blob:"ad81885d56b72a9ee603245e97d2b5006f9a7cd8".into()};
        let selection="use crate::blackchpok_autonomous_policy::{QueueTask,QueueGate,blackchpok_next_ready};\npub fn select(tasks:&[QueueTask<'_>],chat:&str,gate:QueueGate)->Result<Option<usize>,&'static str>{blackchpok_next_ready(tasks,chat,gate)}";
        let linked=interface_snapshot(&queue,selection).unwrap();
        assert!(linked.contains("next_ready as blackchpok_next_ready"));
        assert_eq!(linked.matches("pub fn next_ready(").count(),1);
        assert!(linked.ends_with(&format!("{selection}\n}}\n")));
        assert!(!linked.contains("pub mod native_queue"));
        assert_eq!(crate::blackchpok_autonomous_policy::blackchpok_next_ready(&[],"chat",Default::default()),Ok(None));
        assert!(interface_snapshot(&queue,"use crate::blackchpok_autonomous_policy::blackchpok_next_ready_other;").is_none());
        assert!(interface_snapshot(&queue,"use crate::blackchpok_autonomous_policy_extra::blackchpok_next_ready;").is_none());
        assert!(interface_snapshot(&queue,"use crate::blackchpok_autonomous_policy::blackchpok_decide;").is_none());
        assert!(interface_snapshot(&Source{blob:"b".repeat(40),..queue.clone()},selection).is_none());

        // New alias lines are outside the candidate. Project only exact
        // draft-relative diagnostics and leave the standalone META intact.
        let offset=snapshot.strip_suffix(&format!("{draft}\n}}\n")).unwrap().lines().count() as u32;
        let image=format!("sha256:{}","a".repeat(64));
        let meta=Receipt{sha256:sha256(draft.as_bytes()),image:image.clone(),state:State::Failed,
            codes:vec!["E0432".into()],locations:vec![],suggestions:vec![]};
        let linked=Receipt{sha256:sha256(snapshot.as_bytes()),image,state:State::Failed,
            codes:vec!["E0308".into(),"E0432".into()],locations:vec![
                Location{code:"E0308".into(),line:offset+2,column:1},
                Location{code:"E0432".into(),line:offset-1,column:1}],suggestions:vec![]};
        let view=interface_diagnostics(&agent,draft,&meta,&linked).unwrap();
        assert_eq!(view.view(&meta).unwrap().locations,vec![Location{code:"E0308".into(),line:2,column:1}]);
        assert_eq!(meta.codes,vec!["E0432"]);
        assert!(interface_diagnostics(&agent,&format!("{draft} "),&meta,&linked).is_none());
    }
    #[test]
    fn linked_diagnostic_projection_is_exact_and_excludes_dependency_positions(){
        use crate::native_migration_compiler::{sha256,Receipt,State,Location};
        let src=Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()};
        let draft="use crate::context_budget;\nfn f(){let _=context_budget::bounded_output_tokens(1,2,3,true);}";
        let snapshot=interface_snapshot(&src,draft).unwrap();
        let offset=snapshot.strip_suffix(&format!("{draft}\n}}\n")).unwrap().lines().count() as u32;
        let image=format!("sha256:{}","a".repeat(64));
        let meta=Receipt{sha256:sha256(draft.as_bytes()),image:image.clone(),state:State::Failed,
            codes:vec!["E0433".into()],locations:vec![],suggestions:vec![]};
        let linked=Receipt{sha256:sha256(snapshot.as_bytes()),image,state:State::Failed,
            codes:vec!["E0308".into(),"E0425".into()],locations:vec![
                Location{code:"E0308".into(),line:offset+2,column:1},
                Location{code:"E0425".into(),line:2,column:1}],suggestions:vec![]};
        // SR-09: validate canonical (code, line, column) ordering before projecting.
        let mut unordered=linked.clone();
        unordered.locations.reverse();
        assert!(interface_diagnostics(&src,draft,&meta,&unordered).is_none());
        let evidence=interface_diagnostics(&src,draft,&meta,&linked).unwrap();
        let view=evidence.view(&meta).unwrap();
        assert_eq!(view.codes,vec!["E0308"]);
        assert_eq!(view.locations,vec![Location{code:"E0308".into(),line:2,column:1}]);
        assert!(view.suggestions.is_empty());
        assert_eq!(meta.codes,vec!["E0433"]);
        assert!(interface_diagnostics(&src,&format!("{draft} "),&meta,&linked).is_none());
        let mut unlocated=linked.clone();unlocated.locations.clear();
        let code_only=interface_diagnostics(&src,draft,&meta,&unlocated).unwrap();
        let code_only=code_only.view(&meta).unwrap();
        assert_eq!(code_only.codes,linked.codes);
        assert!(code_only.locations.is_empty()&&code_only.suggestions.is_empty());
        assert!(crate::native_migration_point::line_repair("def f(): return 1",draft,code_only).is_none());
        unlocated.codes.clear();
        assert!(interface_diagnostics(&src,draft,&meta,&unlocated).is_none());
        let mut wrong=linked.clone();wrong.image=format!("sha256:{}","b".repeat(64));
        assert!(interface_diagnostics(&src,draft,&meta,&wrong).is_none());
        wrong=linked.clone();wrong.locations.retain(|loc|loc.code=="E0425");
        assert!(interface_diagnostics(&src,draft,&meta,&wrong).is_none());
        wrong=linked;wrong.locations[0].column=65536;
        assert!(interface_diagnostics(&src,draft,&meta,&wrong).is_none());
    }
    #[test]
    fn blackchpok_context_source_pin_rejects_unreviewed_changes_and_accepts_line_endings(){
        let raw=include_str!("blackchpok_context_policy.rs").replace("\r\n","\n");
        assert_eq!(blackchpok_reviewed_context_source(&raw).as_deref(),Some(raw.as_str()));
        let windows=raw.replace('\n',"\r\n");
        assert_eq!(blackchpok_reviewed_context_source(&windows).as_deref(),Some(raw.as_str()));
        assert!(blackchpok_reviewed_context_source(&format!("{raw}\n// unreviewed")).is_none());
        assert!(blackchpok_reviewed_context_source(&raw.replace("pub fn bounded_output_tokens(","pub fn changed_output_tokens(")).is_none());
    }
    #[test]
    fn context_budget_linkage_requires_reviewed_routes(){
        let src=Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()};
        let code="use crate::context_budget::bounded_output_tokens;";
        let linked=interface_snapshot(&src,code).expect("missing agent budget dependency");
        assert!(linked.contains(crate::native_migration_contract::BUDGET_BLOB));
        let both=interface_snapshot(&src,&format!("{code} use crate::context_policy::Retention;")).unwrap();
        assert!(both.contains(crate::native_migration_contract::BLOB));
        assert!(both.contains(crate::native_migration_contract::BUDGET_BLOB));
        assert_eq!(both.matches("pub const fn select_retention(").count(),1);
        assert_eq!(linked.matches("pub fn bounded_output_tokens(").count(),1);
        assert!(interface_snapshot(&src,"use crate::context_budget_other::plan;").is_none());
        assert!(interface_snapshot(&src,"use crate::context_policy_extra::Retention;").is_none());
    }
    #[test]
    fn interface_trial_is_pinned_to_consumer_and_bounded(){
        let mut consumer=Source{path:"blackchpok_ide/agent.py".into(),blob:"e15bd5e1740aa76d4fb0380f5523af20367ed7ab".into()};
        let code="use crate::context_policy::Retention;";
        let trial=interface_snapshot(&consumer,code).unwrap();
        assert!(trial.contains("pub mod agent {"));
        assert!(interface_snapshot(&consumer,"use crate::unknown::A;").is_none());
        assert!(interface_snapshot(&consumer,&code.repeat(1800)).is_none());
        consumer.blob="a".repeat(40);
        assert!(interface_snapshot(&consumer,code).is_none());
    }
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
    fn imports_are_candidates_not_runtime_dependencies(){
        let make=|p:&str|Source{path:p.into(),blob:"a".repeat(40)};
        let sources=vec![make("pkg/a.py"),make("pkg/b.py"),make("pkg/__init__.py"),
            make("other.py"),make("other/__init__.py"),make("pkg/nested/c.py")];
        let idx=ImportIndex::new(&sources).unwrap();
        let text="from .b import value\nfrom . import b\nimport other\nimport os\nimport pkg.a\nfrom .. import b\n";
        let o=crate::native_migration_parts::planning_outline(text);
        let r=idx.inspect(&sources[0],&o);
        assert_eq!(r.iter().map(|r|r.state).collect::<Vec<_>>(),vec![
            ImportState::TrackedCandidate,ImportState::TrackedCandidate,ImportState::Ambiguous,
            ImportState::Unresolved,ImportState::SelfReference,ImportState::Unresolved]);
        assert_eq!(r[0].candidates[0].path,"pkg/b.py");
        assert_eq!(r[1].candidates,vec![sources[1].clone()]);
        let o=crate::native_migration_parts::planning_outline("from ..b import x\n");
        assert_eq!(idx.inspect(&sources[5],&o)[0].candidates[0].path,"pkg/b.py");
        let o=crate::native_migration_parts::planning_outline("import other\nvalue = (\n");
        assert_eq!(idx.inspect(&sources[0],&o)[0].state,ImportState::IncompleteScan);
        assert!(idx.inspect(&sources[0],&o)[0].candidates.is_empty());
        let mut duplicate=sources.clone();duplicate.push(sources[0].clone());
        assert!(ImportIndex::new(&duplicate).is_err());
    }
    #[test]
    fn pinned_import_priority_keeps_cycles_slots_and_stale_sources(){
        let texts=["from . import b\n","from .c import f\n","def f(): return 1\n","import pkg.e\n","import pkg.d\n","import pkg.a\n","import pkg.a\nvalue = (\n"];
        let sources=texts.iter().enumerate().map(|(i,text)|Source{
            path:format!("pkg/{}.py",(b'a'+i as u8) as char),
            blob:crate::blackchpok_public_migration::blackchpok_git_blob(text.as_bytes())
        }).collect::<Vec<_>>();
        let mut schedule=SourceSchedule::inventory(&sources);
        let counts=schedule.prefer_imports(&sources,|s|{
            let i=sources.iter().position(|x|x==s).unwrap();
            Some(if i==5{"# stale".to_owned()}else{texts[i].to_owned()})
        }).unwrap();
        assert_eq!(counts,ImportScheduleCounts{scanned:5,unavailable:2,edges:4});
        let order=schedule.indices_for(&sources).unwrap();
        assert_eq!(order,&[2,1,0,5,6,3,4]);
        assert_eq!(order.iter().copied().collect::<BTreeSet<_>>().len(),sources.len());
        let mut changed=sources.clone();changed.swap(0,1);
        assert!(schedule.prefer_imports(&changed,|_|None).is_err());
        assert_eq!(schedule.indices_for(&sources),Some(&[2,1,0,5,6,3,4][..]));
    }
    #[test]
    fn review_distinguishes_exact_routes_unknown_symbols_and_source_integrity(){
        let p=Plan::shared().unwrap();
        let text=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        let source=Source{path:"blackchpok_ide/context_policy.py".into(),blob:crate::blackchpok_public_migration::blackchpok_git_blob(text.as_bytes())};
        let review=p.review_source(&source,&text).unwrap();
        assert!(review.lexical_finished);
        assert_eq!(review.unconfirmed_routes,0);
        assert!(review.declarations.iter().any(|d|d.name=="retention"&&d.state==ReviewState::ReviewedReference));
        assert!(review.declarations.iter().any(|d|d.name=="Retention"&&d.state==ReviewState::NeedsRoute));
        assert!(p.review_source(&source,&(text.clone()+"# different")).is_none());
        let unknown=Source{path:"unknown.py".into(),..source.clone()};
        assert!(p.review_source(&unknown,&text).unwrap().declarations.iter().all(|d|d.state==ReviewState::StaleOrUnknownMap));
        let dup="def a(): pass\ndef a(): pass\n";
        let s=Source{path:"unknown.py".into(),blob:crate::blackchpok_public_migration::blackchpok_git_blob(dup.as_bytes())};
        let review=p.review_source(&s,dup).unwrap();
        assert!(review.declarations.iter().all(|d|d.state==ReviewState::AmbiguousSymbol));
        let mut counts=ReviewCounts::default();counts.observe(Some(&review));counts.observe(None);
        assert_eq!((counts.sources,counts.declarations,counts.ambiguous,counts.unavailable),(2,2,2,1));
    }
    #[test]
    fn schedule_keeps_slots_and_visits_dependencies_first(){
        let plan=Plan::shared().unwrap();
        let make=|id:&str|{let row=plan.mapped(id).next().unwrap();
            Source{path:row.source_path.clone(),blob:row.source_blob.clone()}};
        let parent=make("M01");let child=make("M03");
        let stale=Source{blob:"0".repeat(40),..parent.clone()};
        let unknown=Source{path:"unknown.py".into(),blob:"a".repeat(40)};
        let sources=vec![child,unknown,parent,stale];
        let schedule=plan.schedule(&sources).unwrap();
        assert_eq!(schedule.indices_for(&sources),Some(&[2,0,1,3][..]));
        assert_eq!((schedule.exact,schedule.stale,schedule.unknown,schedule.fallback),(2,1,1,false));
        let mut changed=sources.clone();changed.swap(0,2);
        assert!(schedule.indices_for(&changed).is_none());
        assert_eq!(SourceSchedule::inventory(&sources).indices_for(&sources),Some(&[0,1,2,3][..]));
    }
    #[test]
    fn shared_catalog_has_unique_owners_and_reverse_closure(){
        let plan=Plan::shared().unwrap();
        assert!(std::ptr::eq(plan,Plan::shared().unwrap()));
        assert_eq!(plan.owner("ui.action"),Some("M28"));
        assert_eq!(plan.owner("context.select"),Some("M11"));
        assert_eq!(plan.owner("unknown.action"),None);
        for module in plan.modules(){
            assert!(!module.consumers.contains(&module.id));
            for dep in &module.depends {
                let parent=plan.modules().iter().find(|m|&m.id==dep).unwrap();
                assert!(parent.consumers.contains(&module.id));
                assert!(module.consumers.iter().all(|c|parent.consumers.contains(c)));
            }
        }
        assert_eq!(plan.modules().iter().map(|m|plan.mapped(&m.id).count()).sum::<usize>(),plan.mapped_count());
    }
    #[test]
    fn full_inventory_map_requires_exact_blob(){
        let p=Plan::parse(PLAN).unwrap();assert_eq!(p.mapped_count(),367);
        let source=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        let s=Source{path:"blackchpok_ide/context_policy.py".into(),blob:crate::blackchpok_public_migration::blackchpok_git_blob(source.as_bytes())};
        assert_eq!(p.mapped_source(&s).unwrap().primary_module,"M11");
        let hint=model_route_hint(&source,None);
        assert!(hint.contains("M11.context_policy"));
        assert!(hint.contains("retention lines 18-46 -> rust/blackchpok_context_policy.rs::select_retention"));
        assert!(hint.contains("not proven parity"));
        assert_eq!(hint,model_route_hint(&source,Some("blackchpok_ide/context_policy.py")));
        assert!(model_route_hint(&source,Some("wrong.py")).is_empty());
        assert!(model_route_hint(&(source+"# changed"),None).is_empty());
        let stale=Source{blob:"0".repeat(40),..s};
        assert!(p.has_map_path(&stale.path)&&p.mapped_source(&stale).is_none());
    }
    #[test]
    fn shared_queue_and_scheduler_references_are_scoped_and_not_acceptance(){
        let p=Plan::parse(PLAN).unwrap();
        let source=include_str!("../blackchpok_ide/queue_engine.py").replace("\r\n","\n");
        let s=Source{path:"blackchpok_ide/queue_engine.py".into(),blob:crate::blackchpok_public_migration::blackchpok_git_blob(source.as_bytes())};
        let route=p.route(&s);
        assert_eq!(route.functions.len(),2);
        assert_eq!(route.functions[0].source_symbol,"TaskQueue.add");
        assert_eq!(route.functions[1].target_symbol,"next_ready");
        assert!(route.functions.iter().all(|f|f.action=="extend_review"));
        let hint=model_route_hint(&source,Some(&s.path));
        assert!(hint.contains("TaskQueue.next_pending"));
        assert!(hint.contains("never dispatch from a planning hint"));
        let source=include_str!("../blackchpok_ide/autonomous.py").replace("\r\n","\n");
        let hint=model_route_hint(&source,Some("blackchpok_ide/autonomous.py"));
        assert!(hint.contains("autonomous_decision lines 876-889 -> rust/blackchpok_autonomous_policy.rs::decision"));
        assert!(hint.contains("six-byte flags"));
    }
    #[test]
    fn invalid_dependency_or_wrong_capability_owner_refused(){
        // Mutate decoded fields, not whitespace-dependent JSON substrings.
        // Positive controls prove the same validator accepts the real plan.
        let valid=Plan::parse(PLAN).unwrap();
        assert_eq!(valid.owner("context.select"),Some("M11"));
        assert_eq!(valid.owner("storage.commit"),Some("M03"));
        let mut cyclic=decode_json(PLAN).unwrap();
        assert!(Plan::blackchpok_validate_document(&cyclic).is_ok());
        let Json::Object(root)=&mut cyclic else{panic!("plan object")};
        let Some(Json::Array(modules))=root.get_mut("modules") else{panic!("modules array")};
        let module=modules.iter_mut().find(|m|m.field("id").and_then(Json::text)==Some("M01")).unwrap();
        let Json::Object(module)=module else{panic!("module object")};
        let Some(Json::Array(deps))=module.get_mut("depends_on") else{panic!("dependencies array")};
        assert!(deps.is_empty());
        deps.push(Json::String("M01".into()));
        assert!(Plan::blackchpok_validate_document(&cyclic).is_err());

        let mut wrong=decode_json(PLAN).unwrap();
        let Json::Object(root)=&mut wrong else{panic!("plan object")};
        let Some(Json::Array(routes))=root.get_mut("migration_function_routes") else{panic!("routes array")};
        let route=routes.iter_mut().find(|r|r.field("capability").and_then(Json::text)==Some("context.select")).unwrap();
        assert_eq!(route.field("module").and_then(Json::text),Some("M11"));
        let Json::Object(route)=route else{panic!("route object")};
        let capability=route.get_mut("capability").unwrap();
        assert_eq!(capability.text(),Some("context.select"));
        *capability=Json::String("storage.commit".into());
        assert!(Plan::blackchpok_validate_document(&wrong).is_err());
    }
}
