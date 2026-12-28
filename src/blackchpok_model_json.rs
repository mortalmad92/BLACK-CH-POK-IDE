//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MODEL-JSON; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Strict bounded JSON for typed local model actions; rejects duplicate keys and trailing data.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_migration.rs.
#![forbid(unsafe_code)]
use std::collections::BTreeMap;
use crate::blackchpok_agent::BlackChpokModelError;
#[derive(Debug,PartialEq)]
pub(crate) enum BlackChpokJson { Null, Bool(bool), Number(String), String(String), Array(Vec<BlackChpokJson>), Object(BTreeMap<String,BlackChpokJson>) }
impl BlackChpokJson {
    pub(crate) fn blackchpok_field(&self,k:&str)->Option<&Self>{match self{Self::Object(m)=>m.get(k),_=>None}}
    pub(crate) fn blackchpok_text(&self)->Option<&str>{match self{Self::String(s)=>Some(s),_=>None}}
    pub(crate) fn blackchpok_rows(&self)->Option<&[Self]>{match self{Self::Array(v)=>Some(v),_=>None}}
}
struct BlackChpokJsonDecoder<'a>{raw:&'a[u8],pos:usize,nodes:usize}
impl<'a> BlackChpokJsonDecoder<'a>{
    fn blackchpok_ws(&mut self){while self.raw.get(self.pos).is_some_and(|b|matches!(b,b' '|b'\t'|b'\n'|b'\r')){self.pos+=1;}}
    fn blackchpok_eat(&mut self,b:u8)->bool{self.blackchpok_ws();if self.raw.get(self.pos)==Some(&b){self.pos+=1;true}else{false}}
    fn blackchpok_byte(&mut self)->Result<u8,BlackChpokModelError>{let b=*self.raw.get(self.pos).ok_or(BlackChpokModelError::InvalidResponse)?;self.pos+=1;Ok(b)}
    fn blackchpok_hex4(&mut self)->Result<u16,BlackChpokModelError>{
        let mut n=0u16;
        for _ in 0..4{let b=self.blackchpok_byte()?;let d=match b{b'0'..=b'9'=>b-b'0',b'a'..=b'f'=>b-b'a'+10,b'A'..=b'F'=>b-b'A'+10,_=>return Err(BlackChpokModelError::InvalidResponse)};n=n*16+u16::from(d);}
        Ok(n)
    }
    fn blackchpok_string(&mut self)->Result<String,BlackChpokModelError>{
        if !self.blackchpok_eat(b'"'){return Err(BlackChpokModelError::InvalidResponse);}
        let mut out=Vec::new();
        loop{match self.blackchpok_byte()?{
            b'"'=>return String::from_utf8(out).map_err(|_|BlackChpokModelError::InvalidResponse),
            0..=31=>return Err(BlackChpokModelError::InvalidResponse),
            b'\\'=>match self.blackchpok_byte()?{
                b'"'=>out.push(b'"'),b'\\'=>out.push(b'\\'),b'/'=>out.push(b'/'),b'b'=>out.push(8),
                b'f'=>out.push(12),b'n'=>out.push(10),b'r'=>out.push(13),b't'=>out.push(9),
                b'u'=>{let a=self.blackchpok_hex4()?;let code=if (0xd800..=0xdbff).contains(&a){
                    if self.blackchpok_byte()?!=b'\\'||self.blackchpok_byte()?!=b'u'{return Err(BlackChpokModelError::InvalidResponse);}
                    let b=self.blackchpok_hex4()?;if !(0xdc00..=0xdfff).contains(&b){return Err(BlackChpokModelError::InvalidResponse);}
                    0x10000+((u32::from(a)-0xd800)<<10)+(u32::from(b)-0xdc00)
                }else{u32::from(a)};
                    let ch=char::from_u32(code).ok_or(BlackChpokModelError::InvalidResponse)?;
                    out.extend_from_slice(ch.encode_utf8(&mut[0;4]).as_bytes());
                },_=>return Err(BlackChpokModelError::InvalidResponse)},
            b=>out.push(b),
        }}
    }
    fn blackchpok_literal(&mut self,s:&[u8])->Result<(),BlackChpokModelError>{
        if !self.raw[self.pos..].starts_with(s){return Err(BlackChpokModelError::InvalidResponse);}
        self.pos+=s.len();Ok(())
    }
    fn blackchpok_digits(&mut self)->usize{let start=self.pos;while self.raw.get(self.pos).is_some_and(u8::is_ascii_digit){self.pos+=1;}self.pos-start}
    fn blackchpok_number(&mut self)->Result<BlackChpokJson,BlackChpokModelError>{
        let start=self.pos;
        if self.raw.get(self.pos)==Some(&b'-'){self.pos+=1;}
        if self.raw.get(self.pos)==Some(&b'0'){self.pos+=1;}else if self.blackchpok_digits()==0{return Err(BlackChpokModelError::InvalidResponse);}
        if self.raw.get(self.pos)==Some(&b'.'){self.pos+=1;if self.blackchpok_digits()==0{return Err(BlackChpokModelError::InvalidResponse);}}
        if self.raw.get(self.pos).is_some_and(|b|matches!(b,b'e'|b'E')){
            self.pos+=1;if self.raw.get(self.pos).is_some_and(|b|matches!(b,b'+'|b'-')){self.pos+=1;}
            if self.blackchpok_digits()==0{return Err(BlackChpokModelError::InvalidResponse);}
        }
        Ok(BlackChpokJson::Number(std::str::from_utf8(&self.raw[start..self.pos]).map_err(|_|BlackChpokModelError::InvalidResponse)?.into()))
    }
    fn blackchpok_value(&mut self,depth:usize)->Result<BlackChpokJson,BlackChpokModelError>{
        self.blackchpok_ws();self.nodes+=1;
        if depth>32||self.nodes>262144{return Err(BlackChpokModelError::InvalidResponse);}
        match self.raw.get(self.pos).copied().ok_or(BlackChpokModelError::InvalidResponse)?{
            b'n'=>{self.blackchpok_literal(b"null")?;Ok(BlackChpokJson::Null)},b't'=>{self.blackchpok_literal(b"true")?;Ok(BlackChpokJson::Bool(true))},
            b'f'=>{self.blackchpok_literal(b"false")?;Ok(BlackChpokJson::Bool(false))},b'"'=>Ok(BlackChpokJson::String(self.blackchpok_string()?)),
            b'['=>{self.pos+=1;let mut rows=Vec::new();if self.blackchpok_eat(b']'){return Ok(BlackChpokJson::Array(rows));}
                loop{rows.push(self.blackchpok_value(depth+1)?);if self.blackchpok_eat(b']'){break;}if !self.blackchpok_eat(b','){return Err(BlackChpokModelError::InvalidResponse);}}
                Ok(BlackChpokJson::Array(rows))},
            b'{'=>{self.pos+=1;let mut rows=BTreeMap::new();if self.blackchpok_eat(b'}'){return Ok(BlackChpokJson::Object(rows));}
                loop{let k=self.blackchpok_string()?;if !self.blackchpok_eat(b':'){return Err(BlackChpokModelError::InvalidResponse);}
                    if rows.insert(k,self.blackchpok_value(depth+1)?).is_some(){return Err(BlackChpokModelError::InvalidResponse);}
                    if self.blackchpok_eat(b'}'){break;}if !self.blackchpok_eat(b','){return Err(BlackChpokModelError::InvalidResponse);}}
                Ok(BlackChpokJson::Object(rows))},
            b'-'|b'0'..=b'9'=>self.blackchpok_number(),_=>Err(BlackChpokModelError::InvalidResponse)
        }
    }
}
pub(crate) fn blackchpok_decode_json(raw:&[u8])->Result<BlackChpokJson,BlackChpokModelError>{
    if raw.len()>4*1024*1024{return Err(BlackChpokModelError::InvalidResponse);}
    let mut d=BlackChpokJsonDecoder{raw,pos:0,nodes:0};let v=d.blackchpok_value(0)?;d.blackchpok_ws();
    if d.pos!=raw.len(){return Err(BlackChpokModelError::InvalidResponse);}Ok(v)
}
