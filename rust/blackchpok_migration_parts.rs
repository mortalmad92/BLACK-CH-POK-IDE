//! Conservative native source partitioning. Not a complete Python parser.
//! Public point work requires top-level synchronous functions. Local recovery
//! can also use bounded nightly fragments. Preserve bytes and original order.
//! This yields draft candidates, never semantic parity or publication.
#![forbid(unsafe_code)]
use std::{collections::BTreeSet,ops::Range};

fn balanced_line(line:&str)->bool{
    // Reject escape/continuation, multiline strings, tabs and other
    // control characters rather than guess a Python lexical boundary.
    if line.contains('\\')||line.contains("'''")||line.contains("\"\"\"")||line.chars().any(char::is_control){return false;}
    let mut quote=None;let mut brackets=Vec::new();
    for c in line.chars(){
        if let Some(q)=quote{if c==q{quote=None;}continue;}
        match c{
            '#' => break,
            '\''|'"'=>quote=Some(c),
            '('|'['|'{'=>brackets.push(c),
            ')'|']'|'}'=>{
                let expected=match c{')'=>'(',']'=>'[',_=>'{'};if brackets.pop()!=Some(expected){return false;}
            },
            _=>(),
        }
    }
    quote.is_none()&&brackets.is_empty()
}
pub(crate) fn blackchpok_local_parts(source:&str)->Option<Vec<Range<usize>>>{
    // Retain v1 boundaries for every previously resumable plan. Only the
    // local fallback mirrors tools/rust_migration_nightly.py::module_parts.
    if let Some(parts)=function_parts(source){return Some(parts);}
    bounded_parts(source,3600)
}
/// Recovery-only split; existing persisted v1 plan retains its boundaries.
pub(crate) fn blackchpok_bounded_parts(source:&str,limit:usize)->Option<Vec<Range<usize>>>{
    if limit<4||source.len()<=limit||source.len()>1024*1024||source.contains('\0'){return None;}
    let mut parts=Vec::new();
    let mut start=0;
    while start<source.len(){
        let mut end=(start+limit).min(source.len());
        while !source.is_char_boundary(end){end-=1;}
        if end<source.len(){
            let piece=&source[start..end];
            // Python compares character indices, not UTF-8 offsets.
            let cut=["\ndef ","\nclass ","\n    def "].iter()
                .filter_map(|p|piece.rfind(*p)).max()
                .filter(|&i|piece[..i].chars().count()>=piece.chars().count()/2)
                .or_else(||piece.rfind('\n'));
            if let Some(i)=cut{end=start+i+1;}
        }
        parts.push(start..end);
        start=end;
    }
    Some(parts)
}
/// Recursive recovery must never dispatch a whitespace-only request:
/// the local model rejects it as InvalidConfig. Preserve every source
/// byte by attaching empty slices to a neighboring nonempty slice.
/// Do not change the persisted v1 outer chunk plan or ordinary boundaries.
pub(crate) fn blackchpok_recovery_parts(source:&str,limit:usize)->Option<Vec<Range<usize>>>{
    let raw=blackchpok_bounded_parts(source,limit)?;
    let mut result:Vec<Range<usize>>=Vec::new();
    let mut start=0;
    for range in raw{
        if source.get(range.clone())?.trim().is_empty(){continue;}
        result.push(start..range.end);
        start=range.end;
    }
    // Trailing whitespace is part of the exact final nonempty slice.
    result.last_mut()?.end=source.len();
    // If coalescing cannot make meaningful progress, park rather than
    // recur on the original bytes. Oversized merged whitespace is also
    // a capacity failure, not a backend configuration error.
    if result.len()<2||result.iter().any(|r|r.len()>limit.saturating_mul(2)){return None;}
    Some(result)
}
pub fn blackchpok_function_parts(source:&str)->Option<Vec<Range<usize>>>{
    if source.is_empty()||source.len()>1024*1024||source.contains('\0'){return None;}
    let mut names=BTreeSet::new();let mut starts=Vec::new();
    let mut offset=0;let mut body=false;
    for raw in source.split_inclusive('\n'){
        let line=raw.strip_suffix('\n').unwrap_or(raw);
        let line=line.strip_suffix('\r').unwrap_or(line);
        if !balanced_line(line){return None;}
        let trimmed=line.trim_start_matches(' ');
        if !trimmed.is_empty()&&!trimmed.starts_with('#'){
            if trimmed.len()==line.len(){
                if !starts.is_empty()&&!body{return None;}
                let header=line.strip_prefix("def ")?;
                let (name,_)=header.split_once('(')?;
                let mut bytes=name.bytes();
                if !bytes.next().is_some_and(|b|b==b'_'||b.is_ascii_alphabetic())
                    ||!bytes.all(|b|b==b'_'||b.is_ascii_alphanumeric())
                    ||!header.trim_end().ends_with(':')||!names.insert(name){return None;}
                starts.push(if starts.is_empty(){0}else{offset});body=false;
            }else{
                if starts.is_empty()||trimmed.starts_with("global ")||trimmed.starts_with("nonlocal "){return None;}
                body=true;
            }
        }
        offset+=raw.len();
    }
    if starts.len()<2||!body{return None;}
    starts.push(source.len());
    Some(starts.windows(2).map(|w|w[0]..w[1]).collect())
}

/// Bounded local prompt data. A prior declaration is a navigation hint,
/// never proof of scope. No body text or draft from adjacent fragments.
pub(crate) fn blackchpok_part_context(outline:&PlanningOutline,ordinal:usize,total:usize,lines:Range<usize>)->String{
    let declarations=&outline.declarations;
    let first=declarations.partition_point(|d|d.line<lines.start);
    let mut text=format!("Module part {}/{}.",ordinal+1,total);
    if let Some(prev)=first.checked_sub(1).and_then(|i|declarations.get(i)){
        if prev.name.len()<=256{text.push_str(&format!(" Previous declaration: {}.",prev.name));}
    }
    let mut names=String::new();
    for d in declarations[first..].iter().take_while(|d|d.line<lines.end){
        if names.len()+d.name.len()+usize::from(!names.is_empty())*2>600{break;}
        if !names.is_empty(){names.push_str(", ");}
        names.push_str(&d.name);
    }
    if !names.is_empty(){text.push_str(&format!(" Declarations in this part: {names}."));}
    text
}

/// Lexical planning evidence only. A declaration is not an implementation
/// task, an AST, a resolved import, a body boundary or an accepted route.
#[derive(Debug,PartialEq,Eq)]
pub struct Declaration {
    pub kind: &'static str,
    pub name: String,
    pub line: usize,
}
#[derive(Debug,PartialEq,Eq)]
pub struct ImportRef {
    pub line:usize,
    pub module:String,
    /// A from-import member might be an attribute, not a module.
    pub member:Option<String>,
}
/// A lexical UI obligation candidate, not a resolved widget or event.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum UiKind{Control,Layout,Interaction,Appearance}
#[derive(Debug,PartialEq,Eq)]
pub struct UiHint{pub line:usize,pub column:usize,pub kind:UiKind,pub symbol:String}
#[derive(Debug,PartialEq,Eq)]
pub struct PlanningOutline {
    pub declarations: Vec<Declaration>,
    pub imports: Vec<(usize,String)>,
    pub import_refs: Vec<ImportRef>,
    pub ui_hints: Vec<UiHint>,
    /// False on unsupported input or unresolved lexical state. Even true
    /// only describes this scanner, not syntactic or semantic completeness.
    pub lexical_scan_finished: bool,
}
fn ascii_name(s:&str)->bool{
    let mut b=s.bytes();
    b.next().is_some_and(|x|x==b'_'||x.is_ascii_alphabetic())
        &&b.all(|x|x==b'_'||x.is_ascii_alphanumeric())
}
fn import_name(s:&str)->bool{
    !s.is_empty()&&s.len()<=256&&s.bytes().all(|x|x==b'.'||x==b'_'||x.is_ascii_alphanumeric())
}
// Only inspect the already masked code: comments and string contents cannot
// create obligations. Count occurrences, not just distinct widget names.
fn ui_hints(code:&str,line:usize,out:&mut Vec<UiHint>){
    let bytes=code.as_bytes();let mut i=0;
    let ident=|b:u8|b.is_ascii_alphanumeric()||b==b'_';
    while i<bytes.len(){
        if !bytes[i].is_ascii_alphabetic()&&bytes[i]!=b'_'{i+=1;continue;}
        let start=i;i+=1;while i<bytes.len()&&ident(bytes[i]){i+=1;}
        let word=&code[start..i];
        let next=bytes[i..].iter().copied().find(|b|!b.is_ascii_whitespace());
        let member=bytes[..start].iter().rev().copied().find(|b|!b.is_ascii_whitespace())==Some(b'.');
        let kind=if next==Some(b'('){
            match word{
                "Button"|"CTkButton"|"Label"|"CTkLabel"|"Frame"|"CTkFrame"|"LabelFrame"|"Entry"|"CTkEntry"|"Text"|"CTkTextbox"|"Treeview"|"Progressbar"|"CTkProgressBar"|"Notebook"|"Canvas"|"Menu"|"Menubutton"|"Checkbutton"|"CTkCheckBox"|"Radiobutton"|"CTkRadioButton"|"Scrollbar"|"CTkScrollbar"|"Combobox"|"CTkComboBox"|"Scale"|"CTkSlider"|"Spinbox"|"PanedWindow"|"Toplevel"|"CTkToplevel"|"CTkSwitch"|"CTkOptionMenu"|"CTkSegmentedButton"|"QPushButton"|"QLabel"|"QWidget"|"QLineEdit"|"QCheckBox"|"QComboBox"|"QTabWidget"=>Some(UiKind::Control),
                "grid"|"pack"|"place"|"grid_configure"|"pack_configure"|"grid_remove"|"grid_forget"|"pack_forget"|"place_forget"|"grid_rowconfigure"|"grid_columnconfigure"|"rowconfigure"|"columnconfigure"|"addWidget"|"addLayout"|"setLayout"|"setGeometry"|"resize"|"geometry"|"create_window" if member=>Some(UiKind::Layout),
                "bind"|"bind_all"|"unbind"|"unbind_all"|"protocol"|"after"|"after_cancel"|"trace_add"|"connect"|"setEnabled"|"setVisible"|"focus_set"|"focus_force" if member=>Some(UiKind::Interaction),
                "configure"|"config"|"setStyleSheet"|"setFont"|"theme_use"|"create_rectangle"|"create_text"|"create_image" if member=>Some(UiKind::Appearance),
                _=>None
            }
        }else{None};
        if let Some(kind)=kind{out.push(UiHint{line,column:start+1,kind,symbol:word.to_owned()});}
    }
}

/// Walk physical lines without executing Python or installing dependencies.
/// Strings, comments, bracket continuations and escaped line endings are
/// excluded from header recognition. Imports are lexical hints, not edges.
pub fn blackchpok_source_matches(source:&crate::native_migration::Source,text:&str)->bool{
    crate::native_public_migration::git_blob(text.as_bytes())==source.blob
}
pub fn blackchpok_planning_outline(source:&str)->PlanningOutline{
    let mut out=PlanningOutline{declarations:Vec::new(),imports:Vec::new(),import_refs:Vec::new(),ui_hints:Vec::new(),lexical_scan_finished:false};
    if source.len()>1024*1024||source.contains('\0'){return out;}
    let mut quote:Option<(u8,bool)>=None;
    let mut brackets=Vec::new();
    let mut continued=false;
    let mut scopes:Vec<(usize,String)>=Vec::new();
    for (idx,raw) in source.lines().enumerate(){
        let ongoing=quote.is_some()||!brackets.is_empty()||continued;
        let bytes=raw.as_bytes();
        let mut code=Vec::with_capacity(bytes.len());
        let mut i=0;
        let mut escaped_newline=false;
        while i<bytes.len(){
            let b=bytes[i];
            if let Some((q,triple))=quote{
                if b==b'\\'{
                    let n=(bytes.len()-i).min(2);
                    escaped_newline=n==1;
                    code.extend(std::iter::repeat(b' ').take(n));i+=n;continue;
                }
                let n=if b==q&&triple&&bytes.get(i..i+3)==Some(&[q,q,q][..]){3}
                    else if b==q&&!triple{1}else{0};
                if n!=0{quote=None;code.extend(std::iter::repeat(b' ').take(n));i+=n;}
                else{code.push(b' ');i+=1;}
                continue;
            }
            match b{
                b'#'=>break,
                b'\''|b'"'=>{
                    let triple=bytes.get(i..i+3)==Some(&[b,b,b][..]);
                    let n=if triple{3}else{1};quote=Some((b,triple));
                    code.extend(std::iter::repeat(b' ').take(n));i+=n;continue;
                },
                b'('|b'['|b'{'=>brackets.push(b),
                b')'|b']'|b'}'=>{
                    let expected=match b{b')'=>b'(',b']'=>b'[',_=>b'{'};
                    if brackets.pop()!=Some(expected){return out;}
                },
                _=>(),
            }
            code.push(b);i+=1;
        }
        if quote.is_some_and(|(_,triple)|!triple)&&!escaped_newline{return out;}
        let Ok(code)=std::str::from_utf8(&code)else{return out;};
        continued=quote.is_none()&&code.trim_end().ends_with('\\');
        ui_hints(code,idx+1,&mut out.ui_hints);
        if ongoing{continue;}
        let statement=code.trim_start_matches(' ');
        if statement.starts_with(['\t','\x0c']){return out;}
        let statement=statement.trim_end();
        if statement.is_empty(){continue;}
        let indent=code.len()-code.trim_start_matches(' ').len();
        while scopes.last().is_some_and(|(depth,_)|*depth>=indent){scopes.pop();}
        let header=statement.strip_prefix("async def ").map(|s|("async_function",s))
            .or_else(||statement.strip_prefix("def ").map(|s|("function",s)))
            .or_else(||statement.strip_prefix("class ").map(|s|("class",s)));
        if let Some((kind,tail))=header{
            let name=tail.split(|c:char|c.is_whitespace()||matches!(c,'('|':'|'[')).next().unwrap_or("");
            if !ascii_name(name)||name.len()>256{return out;}
            let qualified=if let Some((_,parent))=scopes.last(){format!("{parent}.{name}")}else{name.to_owned()};
            if qualified.len()>1024{return out;}
            out.declarations.push(Declaration{kind,name:qualified.clone(),line:idx+1});
            scopes.push((indent,qualified));
        }else if let Some(tail)=statement.strip_prefix("from "){
            if let Some(name)=tail.split_whitespace().next().filter(|s|import_name(s)){
                out.imports.push((idx+1,name.to_owned()));
                let members=tail.strip_prefix(name).and_then(|s|s.trim_start().strip_prefix("import "))
                    .map(str::trim).filter(|s|!s.contains(['(',')','\\',';','*']));
                let mut parsed=Vec::new();
                if let Some(members)=members{
                    for item in members.split(','){
                        let words=item.split_whitespace().collect::<Vec<_>>();
                        if let Some(member)=words.first().filter(|s|ascii_name(s)){
                            if words.len()==1||(words.len()==3&&words[1]=="as"&&ascii_name(words[2])){
                                parsed.push((*member).to_owned());continue;
                            }
                        }
                        parsed.clear();break;
                    }
                }
                if parsed.is_empty(){out.import_refs.push(ImportRef{line:idx+1,module:name.into(),member:None});}
                else{for member in parsed{out.import_refs.push(ImportRef{line:idx+1,module:name.into(),member:Some(member)});}}
            }
        }else if let Some(tail)=statement.strip_prefix("import "){
            for item in tail.split(','){
                if let Some(name)=item.split_whitespace().next().filter(|s|import_name(s)){
                    out.imports.push((idx+1,name.to_owned()));
                    out.import_refs.push(ImportRef{line:idx+1,module:name.into(),member:None});
                }
            }
        }
    }
    out.lexical_scan_finished=quote.is_none()&&brackets.is_empty()&&!continued;
    out
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn ui_obligation_role_rehearsal_counts_controls_layout_and_handlers(){
        let source="class Panel:\n    def draw(self):\n        # ttk.Button(fake)\n        note = 'x.grid(); self.bind()'\n        a = ttk.Button(\n            self.frame, command=self.run)\n        a.grid(row=0, column=1); a.bind('<Key>', self.run)\n        a.configure(state='disabled')\n        b = ttk.Button(self.frame)\n        b.pack()\n";
        let o=planning_outline(source);
        assert!(o.lexical_scan_finished);
        let got=o.ui_hints.iter().map(|v|(v.line,v.kind,v.symbol.as_str())).collect::<Vec<_>>();
        assert_eq!(got,vec![(5,UiKind::Control,"Button"),(7,UiKind::Layout,"grid"),(7,UiKind::Interaction,"bind"),(8,UiKind::Appearance,"configure"),(9,UiKind::Control,"Button"),(10,UiKind::Layout,"pack")]);
        assert_eq!(o.declarations.len(),2);
        assert!(planning_outline("message = '''Button(x)\nself.grid()\n'''\n").ui_hints.is_empty());
        assert!(!planning_outline("ttk.Button(\n").lexical_scan_finished);
        assert!(planning_outline("some_other_function()\n").ui_hints.is_empty());
    }
    #[test]
    fn outline_ignores_strings_and_continuations_and_qualifies_declarations(){
        let s="from . import tools\nimport os, sys as system\n\"\"\"doc\nclass Fake:\n    def fake(): pass\n\"\"\"\nclass Real:\n    @decorator(\n        'def bogus(): pass')\n    async def run(self,\n                  value):\n        from pkg.sub import item\n        def nested(): pass\n        return value\n\ndef next():\n    return 'def ghost():'\n";
        let o=planning_outline(s);
        assert!(o.lexical_scan_finished);
        assert_eq!(o.declarations.iter().map(|d|(d.kind,d.name.as_str(),d.line)).collect::<Vec<_>>(),
            vec![("class","Real",7),("async_function","Real.run",10),("function","Real.run.nested",13),("function","next",16)]);
        assert_eq!(o.imports,vec![(1,".".into()),(2,"os".into()),(2,"sys".into()),(12,"pkg.sub".into())]);
        assert_eq!(o.import_refs[0],ImportRef{line:1,module:".".into(),member:Some("tools".into())});
        assert_eq!(o.import_refs[3],ImportRef{line:12,module:"pkg.sub".into(),member:Some("item".into())});
    }
    #[test]
    fn outline_marks_unresolved_lexical_input_and_does_not_authorize_parts(){
        let s="def first():\n    return 1\nvalue = '''\ndef fake(): pass\n";
        let o=planning_outline(s);
        assert!(!o.lexical_scan_finished);
        assert_eq!(o.declarations.len(),1);
        assert!(function_parts(s).is_none());
        assert!(!planning_outline("def one():\n\tpass\n").lexical_scan_finished);
        assert!(!planning_outline("value = ]\ndef fake(): pass\n").lexical_scan_finished);
        assert!(!planning_outline("value = (\n").lexical_scan_finished);
        assert!(planning_outline("").lexical_scan_finished);
    }
    #[test]
    fn part_hints_bound_names_and_never_copy_adjacent_bodies(){
        let source="class A:\n    def run(self):\n        secret = 'private'\n        return secret\n    def finish(self):\n        pass\n";
        let outline=planning_outline(source);
        let text=part_context(&outline,1,3,4..6);
        assert!(text.contains("Previous declaration: A.run."));
        assert!(text.contains("Declarations in this part: A.finish."));
        assert!(!text.contains("secret")&&!text.contains("private"));
        let many=(0..500).map(|i|format!("def item_{i}(): pass\n")).collect::<String>();
        let hint=part_context(&planning_outline(&many),0,2,1..501);
        assert!(hint.len()<700&&!hint.contains("item_499"));
    }
    #[test]
    fn nightly_local_boundaries_preserve_unicode_and_cloud_scope(){
        let source=format!("# {}\nclass A:\n    def f(self):\n        pass\n{}","ї".repeat(1750),"x".repeat(4000));
        let parts=local_parts(&source).unwrap();
        assert_eq!(parts.iter().map(|r|r.len()).collect::<Vec<_>>(),[3512,30,3600,400]);
        assert_eq!(parts.iter().map(|r|&source[r.clone()]).collect::<String>(),source);
        assert!(function_parts(&source).is_none());
        assert!(local_parts(&"x".repeat(3600)).is_none());
        assert!(local_parts(&"\0".repeat(4000)).is_none());
    }
    #[test]
    fn exact_order_and_crlf_preserved(){
        let s="# header\r\ndef one(x):\r\n    return x + 1\r\n\r\ndef two(x):\r\n    return one(x)\r\n";
        let parts=function_parts(s).unwrap();
        assert_eq!(parts.len(),2);
        assert_eq!(parts.iter().map(|r|&s[r.clone()]).collect::<String>(),s);
        assert!(s[parts[1].clone()].starts_with("def two"));
    }
    #[test]
    fn rejects_ambiguous_module_scope_and_lexical_boundaries(){
        for s in [
            "import os\ndef a():\n    pass\ndef b():\n    pass\n",
            "@decorator\ndef a():\n    pass\ndef b():\n    pass\n",
            "def a():\n    x = '''hi\ndef b():\n    pass\n'''\n",
            "def a():\n    x = (\n        1)\ndef b():\n    pass\n",
            "def a():\n\tpass\ndef b():\n    pass\n",
            "def a():\n    pass\ndef a():\n    pass\n",
            "def a():\n# no body\ndef b():\n    pass\n",
            "def a():\n    global x\ndef b():\n    pass\n",
            "def a():\n    pass\n",
        ]{assert!(function_parts(s).is_none(),"{s}");}
    }
}

// Legacy API names are re-exports of the same function items.
pub(crate) use self::blackchpok_local_parts as local_parts;
pub(crate) use self::blackchpok_bounded_parts as bounded_parts;
pub use self::blackchpok_function_parts as function_parts;
pub(crate) use self::blackchpok_part_context as part_context;
pub use self::blackchpok_source_matches as source_matches;
pub use self::blackchpok_planning_outline as planning_outline;
