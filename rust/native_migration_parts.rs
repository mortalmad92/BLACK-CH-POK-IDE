//! Conservative native source partitioning. Not a complete Python parser.
//! Only modules consisting of top-level synchronous functions, comments and
//! blank lines are admitted. Preserve exact bytes and original ordering.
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
pub fn function_parts(source:&str)->Option<Vec<Range<usize>>>{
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
#[cfg(test)]
mod tests{
    use super::*;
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
