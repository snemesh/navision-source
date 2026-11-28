// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bounded binary primitives shared by the signed codecs; field order lives in each codec, never serde/JSON canonicalization.
pub type Result<T> = std::result::Result<T, &'static str>;
pub const MAX_FRAME: usize = 512 * 1024 + 1024;
pub const MAX_TEXT: usize = 64 * 1024;
pub const MAX_TOKEN: usize = 4096;
pub(crate) struct W(pub Vec<u8>);
pub(crate) struct R<'a> { pub bytes: &'a [u8], pub at: usize }
pub(crate) trait Wire: Sized { fn put(&self, w: &mut W) -> Result<()>; fn get(r: &mut R<'_>) -> Result<Self>; }
impl W {
    pub fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        if self.0.len().saturating_add(bytes.len()) > MAX_FRAME { return Err("frame budget"); }
        self.0.extend_from_slice(bytes); Ok(())
    }
}
impl R<'_> {
    pub fn raw(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).ok_or("length overflow")?;
        let value = self.bytes.get(self.at..end).ok_or("truncated")?; self.at = end; Ok(value)
    }
}
macro_rules! integer { ($t:ty,$n:expr) => { impl Wire for $t {
    fn put(&self,w:&mut W)->Result<()> { w.raw(&self.to_be_bytes()) }
    fn get(r:&mut R<'_>)->Result<Self> { Ok(Self::from_be_bytes(r.raw($n)?.try_into().map_err(|_|"integer")?)) }
}}; }
integer!(u8,1); integer!(u16,2); integer!(u32,4); integer!(u64,8); integer!(i64,8);
impl<const N:usize> Wire for [u8;N] {
    fn put(&self,w:&mut W)->Result<()> { w.raw(self) }
    fn get(r:&mut R<'_>)->Result<Self> { r.raw(N)?.try_into().map_err(|_|"fixed width") }
}
impl Wire for bool {
    fn put(&self,w:&mut W)->Result<()> { (*self as u8).put(w) }
    fn get(r:&mut R<'_>)->Result<Self> { match u8::get(r)? { 0=>Ok(false),1=>Ok(true),_=>Err("noncanonical boolean") } }
}
impl Wire for String {
    fn put(&self,w:&mut W)->Result<()> {
        if self.len()>MAX_TEXT || self.contains('\0') { return Err("text budget/NUL"); }
        (self.len() as u32).put(w)?; w.raw(self.as_bytes())
    }
    fn get(r:&mut R<'_>)->Result<Self> {
        let n=u32::get(r)? as usize; if n>MAX_TEXT { return Err("text budget"); }
        let s=std::str::from_utf8(r.raw(n)?).map_err(|_|"UTF8")?.to_owned(); if s.contains('\0') { return Err("text NUL"); } Ok(s)
    }
}
impl<T:Wire> Wire for Option<T> {
    fn put(&self,w:&mut W)->Result<()> { match self { None=>0u8.put(w),Some(x)=>{1u8.put(w)?;x.put(w)} } }
    fn get(r:&mut R<'_>)->Result<Self> { match u8::get(r)? { 0=>Ok(None),1=>Ok(Some(T::get(r)?)),_=>Err("optional tag") } }
}
impl<T:Wire> Wire for Vec<T> {
    fn put(&self,w:&mut W)->Result<()> {
        if self.len()>128 { return Err("collection budget"); } (self.len() as u16).put(w)?; for x in self { x.put(w)?; } Ok(())
    }
    fn get(r:&mut R<'_>)->Result<Self> {
        let n=u16::get(r)?; if n>128 { return Err("collection budget"); }
        (0..n).map(|_|T::get(r)).collect()
    }
}
pub(crate) fn token_put(value:&[u8],w:&mut W,limit:usize)->Result<()> {
    if value.len()>limit { return Err("token budget"); } (value.len() as u32).put(w)?; w.raw(value)
}
pub(crate) fn token_get(r:&mut R<'_>,limit:usize)->Result<Vec<u8>> {
    let n=u32::get(r)? as usize; if n>limit { return Err("token budget"); } Ok(r.raw(n)?.to_vec())
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Token(pub Vec<u8>);
impl Wire for Token {
    fn put(&self,w:&mut W)->Result<()> { token_put(&self.0,w,MAX_TOKEN) }
    fn get(r:&mut R<'_>)->Result<Self> { Ok(Self(token_get(r,MAX_TOKEN)?)) }
}
macro_rules! record { ($t:path { $($field:ident),+ }) => { impl Wire for $t {
    fn put(&self,w:&mut W)->Result<()> { $(self.$field.put(w)?;)+ Ok(()) }
    fn get(r:&mut R<'_>)->Result<Self> { Ok(Self { $($field:Wire::get(r)?),+ }) }
}}; }
pub(crate) use record;
