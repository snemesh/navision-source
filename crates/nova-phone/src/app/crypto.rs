// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Purpose/key-ID/algorithm pinned verification; signing stays behind caller ports. No fixture keys here.
use super::{*,wire::{W,Wire}};
pub fn preimage(doc:&Document,algorithm:Algorithm,key:Id)->Result<Vec<u8>> {
    super::validate::document(doc)?;
    if super::codec::payload_bytes(&doc.payload)?.len()>512*1024 {return Err("body budget");}
    let role=doc.payload.role();
    if algorithm!=role.algorithm() || key==[0;32] {return Err("purpose algorithm/key");}
    let mut w=W(MAGIC.to_vec());PROFILE.put(&mut w)?;role.put(&mut w)?;algorithm.put(&mut w)?;key.put(&mut w)?;
    w.raw(&super::codec::document_bytes(doc)?)?;Ok(w.0)
}
pub fn verify(s:&Signed,key:&PublicKey)->Result<()> {
    let role=s.document.payload.role();
    if key.role!=role || s.algorithm!=role.algorithm() || s.key!=key.id() {
        return Err("untrusted purpose/key/algorithm");
    }
    crate::sig::verify_raw(s.algorithm,&key.public,&s.signature,||preimage(&s.document,s.algorithm,s.key))
}
impl Signed {
    pub fn digest(&self)->Result<Id> {Ok(digest(&preimage(&self.document,self.algorithm,self.key)?))}
}
impl Intent {
    pub fn delivery_key(&self,b:&Binding)->Result<Id> {
        let message=self.message().ok_or("not Say")?;
        let mut w=W(b"NAVISION-CONNECT-DELIVERY-PRIMARY\0".to_vec());b.put(&mut w)?;message.put(&mut w)?;Ok(digest(&w.0))
    }
    pub fn delivery_digest(&self,b:&Binding)->Result<Id> {
        if self.message().is_none() {return Err("not Say");}let mut w=W(b"NAVISION-CONNECT-DELIVERY-VALUE\0".to_vec());b.put(&mut w)?;
        w.raw(&super::codec::intent_bytes(self)?)?;Ok(digest(&w.0))
    }
    pub fn selection(&self)->Result<Id> {
        let mut i=self.clone();match &mut i {
            Self::Overview {page}|Self::Tasks {page,..}|Self::Questions {page,..}|Self::Entries {page,..}|Self::Decisions {page,..}
            |Self::TaskList {page,..}|Self::Activity {page,..}|Self::DecisionsAt {page,..}=>page.cursor=None,
            _=>return Err("not paged read"),
        }Ok(digest(&super::codec::intent_bytes(&i)?))
    }
    /// What the `ActionProof` of an approved intent names: the whole intent under its own domain.
    pub fn action(&self)->Result<Id> {
        if !self.approved() {return Err("not an approved intent");}Ok(super::manage::action(&super::codec::intent_bytes(self)?))
    }
}
