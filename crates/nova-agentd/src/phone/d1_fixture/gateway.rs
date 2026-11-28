// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed proof over actual local TLS exporters to the actual Hub actor. Test executable only.
use super::*;
use super::ledger::{Ledger,Reservation};
use crate::{actor::Msg,server::Client,phone::{authority::Authority,Device}};
use nova_agent::{follow::Delivery,wire::{Request,Message}};
use std::{collections::BTreeMap,os::unix::net::UnixStream,path::PathBuf,
    sync::{Mutex,mpsc,atomic::{AtomicU64,Ordering}},time::Instant};
use tls::adapter::Channel;
const CHALLENGE_TTL:u64=60; // Proof freshness for immediate local fixtures, never task duration.
static CLIENT:AtomicU64=AtomicU64::new(1<<62);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum Fault {None,AfterIntent,AfterHub,LostAck,TamperAnswer,WrongChallengeExporter,GrantBeforeList,GrantAfterList,MoveReceipt,MoveUncertainReceipt,
    CrashAfterIntent,CrashAfterHub}
#[derive(Clone)]
struct Pending {challenge:Signed,intent:Intent}
pub(super) struct State {pub boot:Id,pub grant:u64,live:bool,pub start:Instant,pending:BTreeMap<Id,Pending>,pub snapshots:super::cursor::Snapshots,
    pub stale:Option<super::cursor::Stale>}
/// Runs in the same Hub actor turn as a successful proof check, with owner state still locked.
pub(super) type Then=Box<dyn FnOnce(&crate::hub::Hub,&mut State)+Send>;
pub(crate) struct Gateway {
    pub hub:mpsc::Sender<Msg>,pub authority:Arc<Authority>,pub device:Device,pub binding:Binding,
    pub(super) state:Arc<Mutex<State>>,pub(super) ledger:Ledger,pub(super) dir:PathBuf,created:BTreeMap<u64,i64>,
    pub(super) media:crate::phone::serve::media_store::MediaStore,
}
impl Gateway {
    pub fn new(hub:mpsc::Sender<Msg>,authority:Arc<Authority>,device:Device,dir:PathBuf,created:BTreeMap<u64,i64>,init:bool)
        ->std::io::Result<Self> {
        Ok(Self {hub,authority,device,binding:keys::binding(),state:Arc::new(Mutex::new(State {boot:fresh(),grant:1,live:true,
            start:Instant::now(),pending:BTreeMap::new(),snapshots:Default::default(),stale:None})),
            ledger:Ledger::open(dir.join("d1-delivery"),init)?,
            media:crate::phone::serve::media_store::MediaStore::open(dir.join("d1-media"),init)?,dir,created})
    }
    pub fn target(&self,session:u64,project:&str)->Target {
        use crate::phone::owner::guard::Incarnations;
        Target {session,project:project.into(),incarnation:Incarnation(self.ledger.namespace).incarnation(session,self.created[&session])}
    }
    pub fn grant(&self)->u64 {self.state.lock().unwrap().grant}
    /// False once the device is revoked (terminal for this owner state).
    pub fn live(&self)->bool {self.state.lock().unwrap().live}
    /// The creation stamp this owner pinned for a session's incarnation, if it addresses that session at all.
    pub(super) fn created(&self,session:u64)->Option<i64> {self.created.get(&session).copied()}
    fn control(&self,change:OwnerControl)->std::io::Result<()> {
        let (reply,rx)=mpsc::channel();self.hub.send(Msg::PhoneD1Control {change,reply}).map_err(error)?;rx.recv().map_err(error)?.map_err(error)
    }
    pub fn advance_grant(&self)->std::io::Result<()> {
        let state=self.state.clone();let authority=self.authority.clone();let current=authority.current(self.device.clone())?;
        self.control(Box::new(move|hub| {let mut s=state.lock().map_err(|e|e.to_string())?;s.grant+=1;s.snapshots=Default::default();drop(s);
            for id in authority.reduced(current).map_err(|e|e.to_string())? {hub.drop_client(id);}Ok(())}))
    }
    pub fn expire(&self)->std::io::Result<()> {self.age(CHALLENGE_TTL+1)}
    /// Move the owner's fixture clock forward by `seconds` (challenges and snapshots expire on it).
    pub fn age(&self,seconds:u64)->std::io::Result<()> {
        let state=self.state.clone();self.control(Box::new(move|_|{
            let mut state=state.lock().map_err(|e|e.to_string())?;state.start-=std::time::Duration::from_secs(seconds);Ok(())}))
    }
    /// Run `change` on the actual Hub inside the actor (fixture journal writes, membership moves, inspection).
    pub fn on_hub(&self,change:impl FnOnce(&mut crate::hub::Hub)->std::result::Result<(),String>+Send+'static)->std::io::Result<()> {
        self.control(Box::new(change))
    }
    pub fn revoke(&self)->std::io::Result<()> {
        self.authority.persist_revoke(&self.device.device_id)?;let state=self.state.clone();let authority=self.authority.clone();
            let device=self.device.device_id.clone();
        self.control(Box::new(move|hub|{let mut s=state.lock().map_err(|e|e.to_string())?;s.live=false;s.snapshots=Default::default();drop(s);
            for id in authority.revoke(&device).map_err(|e|e.to_string())? {hub.drop_client(id);}Ok(())}))
    }
    fn issue(&self,request:&Signed,local:Id)->std::io::Result<Signed> {
        verify(request,&keys::public(false)).map_err(error)?;
        let c=&request.document.context;let Payload::Intent(intent)=&request.document.payload else {return Err(error("not Intent"));};
        // Explicit operation allowlist of profile 1: the six typed operations, the media domain and the Targets read.
        // Decisions and Decide (profile «Decisions», docs/phone/b2-decisions.md) are refused before any challenge.
        if !matches!(intent,Intent::Overview {..}|Intent::Tasks {..}|Intent::Questions {..}|Intent::Entries {..}|Intent::Watch {..}
            |Intent::Say {..}|Intent::Media(_)|Intent::Targets {..}) {return Err(error("operation outside the fixture allowlist"));}
        let mut state=self.state.lock().map_err(error)?;
        let now=state.start.elapsed().as_secs();state.pending.retain(|_,p|p.challenge.document.context.deadline>now);
        if !state.live||c.binding!=self.binding||c.declaration!=keys::declaration()||c.channel!=local||c.grant!=state.grant||state.pending.len()>=4 {
            return Err(error("binding/grant/channel/budget"));}
        let mut context=c.clone();context.boot=state.boot;context.challenge=fresh();context.server_nonce=fresh();
        context.deadline=state.start.elapsed().as_secs()+CHALLENGE_TTL;
        let challenge=owner_sign(Document {context,payload:Payload::Challenge {intent:request.digest().map_err(error)?}})?;
        state.pending.insert(challenge.document.context.challenge,Pending {challenge:challenge.clone(),intent:intent.clone()});Ok(challenge)
    }
    pub(super) fn inspect(&self,proof:&Signed,local:Id)->std::io::Result<Intent> {
        verify(proof,&keys::public(false)).map_err(error)?;let state=self.state.lock().map_err(error)?;
        let c=&proof.document.context;let p=state.pending.get(&c.challenge).ok_or_else(||error("unknown/replayed challenge"))?;
        let Payload::Proof {challenge}=&proof.document.payload else {return Err(error("proof purpose"));};
        if !state.live||state.grant!=c.grant||c.channel!=local||c!=&p.challenge.document.context
            ||*challenge!=p.challenge.digest().map_err(error)?||state.start.elapsed().as_secs()>=c.deadline {
            return Err(error("proof binding/challenge/deadline"));}
        Ok(p.intent.clone())
    }
    pub(super) fn guard(&self,proof:Signed,local:Id,intent:&Intent,consume:bool)->Box<dyn FnOnce(&crate::hub::Hub)->bool+Send> {
        self.guard_then(proof,local,intent,consume,None)
    }
    pub(super) fn guard_then(&self,proof:Signed,local:Id,intent:&Intent,consume:bool,then:Option<Then>)
        ->Box<dyn FnOnce(&crate::hub::Hub)->bool+Send> {
        let state=self.state.clone();let expected=intent.target().map(|t|(t.clone(),self.created.get(&t.session).copied()));
        let namespace=self.ledger.namespace;
        Box::new(move |hub| {
            if verify(&proof,&keys::public(false)).is_err() {return false;}
            let Ok(mut state)=state.lock() else {return false;};let c=&proof.document.context;
            let p=if consume {state.pending.remove(&c.challenge)}else{state.pending.get(&c.challenge).cloned()};
            let Some(p)=p else {return false;};
            if !state.live||c.grant!=state.grant||c.boot!=state.boot||c.channel!=local||c!=&p.challenge.document.context
                ||state.start.elapsed().as_secs()>=c.deadline {return false;}
            let Payload::Proof {challenge}=proof.document.payload else {return false;};
            if Some(challenge)!=p.challenge.digest().ok() {return false;}
            // The Hub half is the production owner's guard (owner/guard.rs); the fixture only addresses sessions it pinned.
            if let Some((target,created))=expected {
                if created.is_none()||crate::phone::owner::guard::target(hub,&Incarnation(namespace),&target).is_err() {return false;}
            }
            if let Some(then)=then {then(hub,&mut state);}
            true
        })
    }
    fn authorize(&self,client:&Client,proof:Signed,local:Id,intent:&Intent,req:Option<Request>,consume:bool)->std::io::Result<()> {
        self.authorize_message(client,proof,local,intent,req,consume).map(drop)
    }
    pub(super) fn authorize_message(&self,client:&Client,proof:Signed,local:Id,intent:&Intent,req:Option<Request>,consume:bool)
        ->std::io::Result<Message> {
        let guard=self.guard(proof,local,intent,consume);self.authorize_guarded(client,intent,req,guard)
    }
    pub(super) fn authorize_guarded(&self,client:&Client,intent:&Intent,req:Option<Request>,guard:Box<dyn FnOnce(&crate::hub::Hub)->bool+Send>)
        ->std::io::Result<Message> {
        let (reply,rx)=mpsc::channel();self.hub.send(Msg::PhoneD1 {client:client.clone(),project:intent.project().map(String::from),req,
            say:intent.message().is_some(),guard,files:vec![],reply}).map_err(error)?;
        match rx.recv().map_err(error)? {Message::Error {message}=>Err(error(message)),answer=>Ok(answer)}
    }
    /// A Say whose files the owner already copied (`files::store`) goes to the Hub with them under this guard.
    pub(super) fn authorize_files(&self,client:&Client,intent:&Intent,req:Request,files:Vec<crate::files::Stored>,
        guard:Box<dyn FnOnce(&crate::hub::Hub)->bool+Send>)->std::io::Result<Message> {
        let (reply,rx)=mpsc::channel();self.hub.send(Msg::PhoneD1 {client:client.clone(),project:intent.project().map(String::from),req:Some(req),
            say:true,guard,files,reply}).map_err(error)?;
        match rx.recv().map_err(error)? {Message::Error {message}=>Err(error(message)),answer=>Ok(answer)}
    }
    pub(super) fn durable_admitted(&self,intent:&Intent,delivery:&Delivery)->std::io::Result<bool> {
        durable(&self.hub,&self.dir,intent.target().ok_or_else(||error("no target"))?,delivery)
    }
    fn handle(&self,mut client:Client,proof:Signed,local:Id,fault:Fault)->std::io::Result<Signed> {
        let intent=self.inspect(&proof,local)?;let proof_id=proof.digest().map_err(error)?;let context=proof.document.context.clone();
        let payload=match &intent {
            Intent::Say {target,text,message}=>{
                self.authorize(&client,proof.clone(),local,&intent,None,false)?;
                let reservation=self.ledger.reserve(&intent,&self.binding)?;
                if fault==Fault::CrashAfterIntent {crash_fixture();}
                let delivery=Delivery {device_id:format!("d1-fixture:{}",keys::hex(&digest(&[self.binding.computer,self.binding.device,
                    self.binding.epoch].concat()))),
                    client_msg_id:keys::hex(message)};client.delivery=Some(delivery.clone());
                let outcome=match reservation {
                    Reservation::Known(outcome)=>{self.authorize(&client,proof,local,&intent,None,true)?;outcome},
                    Reservation::New=>{
                        if matches!(fault,Fault::AfterIntent|Fault::MoveUncertainReceipt) {self.authorize(&client,proof,local,&intent,None,true)?;
                            Outcome::Uncertain}
                        else {
                            let request=Request::Say {id:target.session,text:text.clone(),attachments:vec![],follow:nova_agent::follow::Follow::Queue,
                                aside:None,reaction:None,heard:false};
                            self.authorize(&client,proof,local,&intent,Some(request),true)?;
                            if fault==Fault::CrashAfterHub {
                                if !self.durable_admitted(&intent,&delivery)? {return Err(error("crash boundary lacks durable identity"));}
                                crash_fixture();
                            }
                            if fault==Fault::AfterHub {Outcome::Uncertain}
                            else if self.durable_admitted(&intent,&delivery)? {self.ledger.accept(&intent,&self.binding)?;Outcome::Accepted}
                            else {Outcome::Uncertain}
                        }
                    }
                };
                Payload::Receipt {proof:proof_id,delivery:intent.delivery_digest(&self.binding).map_err(error)?,outcome}
            }
            Intent::Media(_)=>self.media(client.clone(),proof.clone(),local,&intent,fault)?,
            Intent::Targets {..}=>self.targets(&client,proof.clone(),local,&intent)?,
            Intent::Overview {..}|Intent::Tasks {..}|Intent::Questions {..}|Intent::Entries {..}=>self.read(&client,proof.clone(),local,&intent,fault)?,
            _=>return Err(error("unsupported actual operation")),
        };
        owner_sign(Document {context,payload})
    }
    pub fn serve(&self,socket:UnixStream,config:Arc<rustls::ServerConfig>,fault:Fault)->std::io::Result<Signed> {
        self.serve_any(socket,config,fault)?.ok_or_else(||error("Watch cancelled before its first frame"))
    }
    /// Serve one fresh connection. A Watch answers with its last released frame (none if cancelled before Ack).
    pub fn serve_any(&self,socket:UnixStream,config:Arc<rustls::ServerConfig>,fault:Fault)->std::io::Result<Option<Signed>> {
        let raw=Arc::new(socket.try_clone()?);let mut channel=Channel::owner(socket,config)?;channel.handshake()?;
        let id=CLIENT.fetch_add(1,Ordering::Relaxed);let permit=self.authority.register(self.device.clone(),id,raw.clone())?;
        let writer=permit.clone();channel.guard(Arc::new(move |bytes| {writer.write(bytes)?;Ok(bytes.len())}));
        let (tx,events)=mpsc::sync_channel(crate::server::QUEUE);let wake=tx.clone();
        let mut client=Client::new(id,tx,Some(raw.clone()));client.phone=Some(permit);client.snapshots=true;
        let local=channel.exporter.unwrap();
        let result=(|| {
            let request=receive(&mut channel)?;let mut challenge=self.issue(&request,local)?;
            if fault==Fault::WrongChallengeExporter {challenge.document.context.channel=fresh();challenge=owner_sign(challenge.document)?;}
            send(&mut channel,&challenge)?;
            let proof=receive(&mut channel)?;
            if matches!(self.inspect(&proof,local)?,Intent::Watch {..}) {
                let streamed=self.watch(super::watch::Watch {channel:&mut channel,client:client.clone(),events,wake,raw:raw.clone(),proof,local});
                let _=raw.shutdown(std::net::Shutdown::Both);return streamed;
            }
            let answer=self.handle(client.clone(),proof,local,fault)?;
            if matches!(fault,Fault::MoveReceipt|Fault::MoveUncertainReceipt) {
                let Payload::Intent(intent)=&request.document.payload else {return Err(error("fixture intent"));};
                let target=intent.target().ok_or_else(||error("fixture target"))?;
                let project=self.device.projects.iter().find(|p|*p!=&target.project).ok_or_else(||error("second fixture project"))?.clone();
                let (reply,rx)=mpsc::channel();self.hub.send(Msg::Request {client:client.clone(),
                    req:Request::JoinProject {id:target.session,project},reply}).map_err(error)?;
                if !matches!(rx.recv().map_err(error)?,Message::Ok) {return Err(error("fixture JoinProject"));}
            }
            if fault==Fault::LostAck {return Err(error("injected lost ACK AFTER durable outcome"));}
            if fault==Fault::TamperAnswer {
                let mut tampered=answer.clone();let Payload::Receipt {outcome,..}=&mut tampered.document.payload else {return Err(error("test receipt"));};
                *outcome=Outcome::Conflict;send(&mut channel,&tampered)?;
            }else {send(&mut channel,&answer)?;}
            channel.close()?;channel.expect_clean_end()?;Ok(Some(answer))
        })();
        if let Ok(mut state)=self.state.lock() {state.pending.retain(|_,p|p.challenge.document.context.channel!=local);}
        let _=self.hub.send(Msg::PhoneGone {authority:self.authority.clone(),client:id});result
    }
}
/// The fixture's incarnation names: its ledger namespace, the session and its creation stamp.
struct Incarnation(Id);
impl crate::phone::owner::guard::Incarnations for Incarnation {
    fn incarnation(&self,session:u64,created:i64)->Id {
        let mut bytes=b"D1-FIXTURE-SESSION-INCARNATION\0".to_vec();bytes.extend(self.0);bytes.extend(session.to_be_bytes());
        bytes.extend(created.to_be_bytes());digest(&bytes)
    }
}
pub(crate) fn send(channel:&mut Channel,s:&Signed)->std::io::Result<()> {
    let bytes=encode(s).map_err(error)?;channel.send(&(bytes.len() as u32).to_be_bytes())?;channel.send(&bytes)
}
pub(crate) fn receive(channel:&mut Channel)->std::io::Result<Signed> {
    let mut header=[0;4];channel.read_exact(&mut header)?;let n=u32::from_be_bytes(header) as usize;
    if n>MAX_FRAME+64 {return Err(error("framing budget"));}let mut bytes=vec![0;n];channel.read_exact(&mut bytes)?;decode(&bytes).map_err(error)
}
/// The test client: the nova-phone client adapter over actual TLS (see `client_port`).
pub(crate) fn client(channel:Channel,intent:Intent,grant:u64)->std::io::Result<Signed> {
    let mut tls=super::client_port::Tls::open(channel)?;
    nova_phone::app::client::call(&super::client_port::device(grant),&super::client_port::Keys,&mut super::client_port::Rng,&mut tls,&intent)
        .map_err(|e|error(format!("{e:?}")))
}

pub(crate) fn owner_sign(document:Document)->std::io::Result<Signed> {
    let key=keys::public(true);let algorithm=key.role.algorithm();let bytes=preimage(&document,algorithm,key.id()).map_err(error)?;
    Ok(Signed {algorithm,key:key.id(),document,signature:keys::raw_sign(true,&bytes)})
}

fn crash_fixture()->! {
    // SAFETY: selected isolated test process only; actual death without destructors after a durability boundary.
    unsafe {libc::_exit(86)}
}
