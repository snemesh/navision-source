// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Target-independent durable global delivery table. No receipt eviction or automatic uncertain replay.
use super::*;
use serde::{Serialize,Deserialize};
use std::{collections::BTreeMap,fs::{File,OpenOptions},io::{Read,Write},os::unix::fs::{OpenOptionsExt,PermissionsExt},path::PathBuf,sync::Mutex};
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {key:String,value:Id,accepted:bool}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {version:u8,namespace:Id,rows:Vec<Row>}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {payload:String,checksum:Id}
struct State {rows:BTreeMap<String,Row>,healthy:bool}
pub(super) struct Ledger {dir:PathBuf,_lock:crate::phone::held::Held,pub namespace:Id,state:Mutex<State>}
pub(super) enum Reservation {New,Known(Outcome)}
impl Ledger {
    pub fn open(dir:PathBuf,init:bool)->std::io::Result<Self> {
        if !dir.is_absolute() {return Err(error("absolute ledger path required"));}
        if init {std::fs::create_dir(&dir)?;std::fs::set_permissions(&dir,std::fs::Permissions::from_mode(0o700))?;
            File::open(dir.parent().ok_or_else(||error("ledger parent"))?)?.sync_all()?;}
        if !std::fs::symlink_metadata(&dir)?.file_type().is_dir() {return Err(error("ledger directory"));}
        let lock=OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(dir.join("lock"))?;
        // Exclusive for this Ledger's lifetime; an owner that ends gives it back itself (`held`).
        let lock=crate::phone::held::Held::take(lock)?;
        match std::fs::symlink_metadata(dir.join("pending")) {
            Ok(_)=>return Err(error("D1 ledger unfinished transaction; recovery denied")),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
        }
        let s=if init {Snapshot {version:1,namespace:fresh(),rows:vec![]}}else{
            let file=OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(dir.join("snapshot"))?;
            if !file.metadata()?.is_file()||file.metadata()?.len()>1024*1024 {return Err(error("D1 ledger budget"));}
            let mut bytes=vec![];file.take(1024*1024+1).read_to_end(&mut bytes)?;
            if bytes.len()>1024*1024 {return Err(error("D1 ledger growing file"));}
            let e:Envelope=serde_json::from_slice(&bytes)?;
            if digest(e.payload.as_bytes())!=e.checksum {return Err(error("D1 ledger checksum"));}
            serde_json::from_str(&e.payload)?
        };
        let rows:BTreeMap<_,_>=s.rows.iter().cloned().map(|r|(r.key.clone(),r)).collect();
        if s.version!=1||s.namespace==[0;32]||rows.len()!=s.rows.len()||rows.len()>1024
            ||rows.values().any(|r|r.key.len()!=64||!r.key.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||r.value==[0;
                32]) {return Err(error("D1 ledger invalid records"));}
        let ledger=Self {dir,_lock:lock,namespace:s.namespace,state:Mutex::new(State {rows,healthy:true})};
        if init {ledger.save(&ledger.state.lock().unwrap().rows)?;}Ok(ledger)
    }
    fn save(&self,rows:&BTreeMap<String,Row>)->std::io::Result<()> {
        let payload=serde_json::to_string(&Snapshot {version:1,namespace:self.namespace,rows:rows.values().cloned().collect()})?;
        let bytes=serde_json::to_vec(&Envelope {checksum:digest(payload.as_bytes()),payload})?;
        if bytes.len()>1024*1024 {return Err(error("D1 ledger quota; no eviction"));}
        let mut marker=OpenOptions::new().create_new(true).write(true).mode(0o600).open(self.dir.join("pending"))?;
        marker.write_all(b"unfinished D1 delivery transaction")?;marker.sync_all()?;File::open(&self.dir)?.sync_all()?;
        nova_paths::file::write_private(&self.dir.join("snapshot"),&bytes)?;File::open(&self.dir)?.sync_all()?;
        std::fs::remove_file(self.dir.join("pending"))?;File::open(&self.dir)?.sync_all()
    }
    pub fn reserve(&self,intent:&Intent,b:&Binding)->std::io::Result<Reservation> {
        let key=keys::hex(&intent.delivery_key(b).map_err(error)?);let value=intent.delivery_digest(b).map_err(error)?;
        let mut state=self.state.lock().map_err(error)?;if !state.healthy {return Err(error("D1 ledger frozen"));}
        if let Some(row)=state.rows.get(&key) {return Ok(Reservation::Known(if row.value!=value {Outcome::Conflict}
            else if row.accepted {Outcome::Accepted}else{Outcome::Uncertain}));}
        if state.rows.len()==1024 {return Err(error("D1 ledger quota"));}
        let mut rows=state.rows.clone();rows.insert(key.clone(),Row {key,value,accepted:false});
        if let Err(e)=self.save(&rows) {state.healthy=false;return Err(e);}state.rows=rows;Ok(Reservation::New)
    }
    /// Read-only lookup of a message id of this binding: `None` = no reservation (absent), else accepted or not.
    /// Absent means only «not in this ledger»: without an anti-rollback anchor it never proves «never delivered».
    pub fn status(&self,message:[u8;16],b:&Binding)->std::io::Result<Option<bool>> {
        let probe=Intent::Say {target:Target {project:String::new(),session:0,incarnation:[0;32]},message,text:String::new()};
        let key=keys::hex(&probe.delivery_key(b).map_err(error)?);let state=self.state.lock().map_err(error)?;
        if !state.healthy {return Err(error("D1 ledger frozen"));}Ok(state.rows.get(&key).map(|r|r.accepted))
    }
    pub fn accept(&self,intent:&Intent,b:&Binding)->std::io::Result<()> {
        let key=keys::hex(&intent.delivery_key(b).map_err(error)?);let value=intent.delivery_digest(b).map_err(error)?;
        let mut state=self.state.lock().map_err(error)?;if !state.healthy {return Err(error("D1 ledger frozen"));}
        let mut rows=state.rows.clone();let row=rows.get_mut(&key).ok_or_else(||error("missing intent"))?;
        if row.value!=value {return Err(error("changed delivery digest"));}row.accepted=true;
        if let Err(e)=self.save(&rows) {state.healthy=false;return Err(e);}state.rows=rows;Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_global_ledger_corrupt_missing_pending_symlink_and_duplicate_rows_fail_closed() {
        for fault in ["corrupt","missing","pending","dangling","snapshot-link","lock-link","duplicate"] {
            let root=crate::journal::tests::scratch();std::fs::create_dir_all(&root).unwrap();let path=root.join("d1");
            let ledger=Ledger::open(path.clone(),true).unwrap();let intent=keys::intents().pop().unwrap();
            assert!(matches!(ledger.reserve(&intent,&keys::binding()).unwrap(),Reservation::New));drop(ledger);
            match fault {
                "corrupt"=>std::fs::write(path.join("snapshot"),b"partial").unwrap(),
                "missing"=>std::fs::remove_file(path.join("snapshot")).unwrap(),
                "pending"=>std::fs::write(path.join("pending"),b"unfinished").unwrap(),
                "dangling"=>std::os::unix::fs::symlink("missing",path.join("pending")).unwrap(),
                "snapshot-link"|"lock-link"=>{let name=if fault=="snapshot-link" {"snapshot"}else{"lock"};
                    std::fs::rename(path.join(name),root.join("saved")).unwrap();std::os::unix::fs::symlink(root.join("saved"),path.join(name)).unwrap();},
                _=>{let e:Envelope=serde_json::from_slice(&std::fs::read(path.join("snapshot")).unwrap()).unwrap();
                    let mut s:Snapshot=serde_json::from_str(&e.payload).unwrap();s.rows.push(s.rows[0].clone());
                    let payload=serde_json::to_string(&s).unwrap();std::fs::write(path.join("snapshot"),
                        serde_json::to_vec(&Envelope {checksum:digest(payload.as_bytes()),payload}).unwrap()).unwrap();}
            }
            assert!(Ledger::open(path,false).is_err(),"{fault}");
        }
    }
    #[test]
    fn both_ledger_and_state_rollback_cannot_be_detected_without_independent_anchor() {
        let root=crate::journal::tests::scratch();std::fs::create_dir_all(&root).unwrap();let path=root.join("d1");
        let ledger=Ledger::open(path.clone(),true).unwrap();let before=std::fs::read(path.join("snapshot")).unwrap();
        let intent=keys::intents().pop().unwrap();ledger.reserve(&intent,&keys::binding()).unwrap();drop(ledger);
        std::fs::write(path.join("snapshot"),before).unwrap();let ledger=Ledger::open(path,false).unwrap();
        assert!(matches!(ledger.reserve(&intent,&keys::binding()).unwrap(),Reservation::New),"known undetectable unanchored rollback");
    }
    /// #1995: a program another thread starts holds a copy of the locked file between its fork and exec.
    #[test]
    fn a_ledger_reopens_while_a_child_forked_in_its_life_still_lives() {
        let root=crate::journal::tests::scratch();std::fs::create_dir_all(&root).unwrap();let path=root.join("d1");
        let ledger=Ledger::open(path.clone(),true).unwrap();let copy=crate::phone::held::tests::ForkedCopy::now();drop(ledger);
        let again=Ledger::open(path.clone(),false).expect("the ledger that ended gave its lock back");
        assert!(Ledger::open(path,false).is_err(),"exclusive while it lives");drop((again,copy));std::fs::remove_dir_all(root).unwrap();
    }
}
