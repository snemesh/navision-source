// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual TLS, actual Hub actor and actual disk; agent engine is World's trait fake, not an external ACP process.
use super::*;
use crate::{actor::Msg,hub::world::{World,Fakes},journal::tests::scratch,phone::{store,authority::Authority,Device}};
use nova_agent::{projects::{MemoryStore,Project},wire::{Request,Item}};
use std::{collections::BTreeMap,path::PathBuf,sync::{Mutex,mpsc},thread::{self,JoinHandle},time::Duration};
use tls::{adapter::{self,Channel},sockets};
use super::gateway::{client,send,receive};
/// How long [`Runtime::heard`] waits for the agent's start: a thread and two messages of the actor, milliseconds on a free machine.
/// It only ends a test whose words will never come; a loaded CI runner starves a thread for seconds, not for a minute.
const HEARD_WAIT:Duration=Duration::from_secs(60);
pub(crate) struct Runtime {pub(crate) dir:PathBuf,pub gateway:Arc<Gateway>,actor:Option<JoinHandle<()>>,pub fakes:Arc<Mutex<Fakes>>,
    pub(crate) said:mpsc::Receiver<String>,pub sessions:Vec<u64>,pub project:String,created:BTreeMap<u64,i64>}
impl Runtime {
    pub(super) fn start(dir:PathBuf,init:bool,old:Option<(Vec<u64>,String,BTreeMap<u64,i64>)>)->Self {Self::start_with(dir,init,old,false)}
    /// `echo`: the fake agent answers from the first message on, so no session (a dispatcher woken by the setup's
    /// own task news included) is left in a turn that never ends and would queue every later Say behind it.
    pub(crate) fn start_with(dir:PathBuf,init:bool,old:Option<(Vec<u64>,String,BTreeMap<u64,i64>)>,echo:bool)->Self {
        std::fs::create_dir_all(&dir).unwrap();let mut world=World::new(dir.clone());world.fakes.lock().unwrap().echo=echo;
        let project=Project {id:"signed-project".into(),name:"Signed Fixture".into(),folders:vec![dir.to_string_lossy().into()],..Project::default()};
        let folder=dir.join("B");std::fs::create_dir_all(&folder).unwrap();
        let second=Project {id:"signed-project-B".into(),name:"Second".into(),folders:vec![folder.to_string_lossy().into()],..Project::default()};
        let folder=dir.join("X");std::fs::create_dir_all(&folder).unwrap();
        let foreign=Project {id:"signed-project-X".into(),name:"Foreign".into(),folders:vec![folder.to_string_lossy().into()],..Project::default()};
        world.hub.set_projects(Box::new(MemoryStore::with(nova_agent::projects::Catalog {projects:vec![project,second,foreign],
            ..Default::default()})));
        let (sessions,project,created)=old.unwrap_or_else(||{
            // Sessions 0, 2, 3 are tasks of project A; session 1 of project B; session 4 of project X, which the device may not see.
            let mut sessions=vec![];let mut created=BTreeMap::new();for n in 0..5 {
                let project=match n {1=>"signed-project-B",4=>"signed-project-X",_=>"signed-project"};
                let id=world.create();world.ask(Request::JoinProject {id,project:project.into()});
                created.insert(id,world.hub.phone_created(id).unwrap());sessions.push(id);
            }
            // One ordinary pending question in project A (session 2), for the signed Questions read.
            world.ask(Request::say(sessions[2],"question task"));let now=world.now;world.hub.phone_test_question(sessions[2],"Continue D1?",now);
            world.later(Duration::ZERO);
            // The dispatchers the Hub made for these projects are addressable too: their incarnations are pinned like the tasks'.
            for p in world.hub.phone_overview(&["signed-project".into(),"signed-project-B".into(),"signed-project-X".into()]) {
                for s in p.sessions {if let Some(at)=world.hub.phone_created(s.id) {created.entry(s.id).or_insert(at);}}
            }
            (sessions,"signed-project".into(),created)
        });
        let (reply,rx)=mpsc::channel();world.hub.phone_flush(reply);rx.recv().unwrap();
        let (said_tx,said)=mpsc::channel();world.fakes.lock().unwrap().said_event=Some(said_tx);
        let (actor,hub,fakes)=world.into_actor();
        let store=Arc::new(store::Store::open(dir.join("auth-store"),init,None).unwrap());let authority=Arc::new(Authority::with_store(store).unwrap());
        let device=Device {device_id:"signed-fixture-device".into(),capability:"public-fixture-only".into(),projects:vec![project.clone(),
            "signed-project-B".into()],allow_say:true,revoked:false};
        let gateway=Arc::new(Gateway::new(hub,authority,device,dir.clone(),created.clone(),init).unwrap());
        Self {dir,gateway,actor:Some(actor),fakes,said,sessions,project,created}
    }
    pub(super) fn new()->Self {Self::start(scratch(),true,None)}
    /// Wait until the fake agent hears words that are `what`, and give them. A message the Hub admitted (journal, receipt) reaches
    /// its agent later: the first one starts it, in a thread of its own, and the words go in when the actor gets that start (#2472).
    pub(crate) fn heard(&self,what:impl Fn(&str)->bool)->String {
        loop {
            let said=self.said.recv_timeout(HEARD_WAIT).unwrap_or_else(|_|panic!("the fake agent heard nothing more in {HEARD_WAIT:?}"));
            if what(&said) {return said;}
        }
    }
    pub(crate) fn echoing()->Self {Self::start_with(scratch(),true,None,true)}
    /// The dispatcher session the Hub keeps for `project`, if any.
    pub(crate) fn dispatcher(&self,project:&str)->Option<u64> {
        let (tx,rx)=mpsc::channel();let project=project.to_string();
        self.gateway.on_hub(move|hub| {let _=tx.send(hub.phone_overview(std::slice::from_ref(&project)).into_iter().flat_map(|p|p.sessions)
            .find(|s|s.dispatcher).map(|s|s.id));Ok(())}).unwrap();rx.recv().unwrap()
    }
    pub(super) fn project_of(&self,session:usize)->&str {if session==1 {"signed-project-B"}else{&self.project}}
    fn say(&self,id:u8,session:usize)->Intent {Intent::Say {target:self.gateway.target(self.sessions[session],
        self.project_of(session)),
        message:[id;16],text:format!("signed D1 text {id}")}}
    pub(super) fn exchange(&self,intent:Intent,fault:Fault)->(std::io::Result<Signed>,std::io::Result<Signed>) {exchange(self.gateway.clone(),intent,fault)}
    fn stop(&mut self) {if let Some(actor)=self.actor.take(){let (done,rx)=mpsc::channel();self.gateway.hub.send(Msg::Stop(done)).unwrap();
        rx.recv().unwrap();actor.join().unwrap();}}
    pub(super) fn restart(mut self)->Self {
        self.stop();let old=(self.sessions.clone(),self.project.clone(),self.created.clone());let dir=self.dir.clone();
        drop(self);Self::start(dir,false,Some(old))
    }
    fn delivery_count(&self,id:u8,session:usize)->usize {
        let journal=self.dir.join(format!("{}.jsonl",self.sessions[session]));
        crate::journal::read(&journal).iter().filter(|e|matches!(&e.item,Item::User {delivery:Some(d),..} if d.client_msg_id==keys::hex(&[id;16]))).count()
    }
}
impl Drop for Runtime {fn drop(&mut self){self.stop();}}
fn exchange(gateway:Arc<Gateway>,intent:Intent,fault:Fault)->(std::io::Result<Signed>,std::io::Result<Signed>) {
    let (config,server)=adapter::configs();let (a,b,relay)=sockets::relayed();let grant=gateway.grant();
    let thread=thread::spawn(move||gateway.serve(b,server,fault));
    let answer=client(Channel::client(a,config).unwrap(),intent,grant);let owner=thread.join().unwrap();relay.finish();(answer,owner)
}
fn outcome(s:&Signed)->Outcome {let Payload::Receipt {outcome,..}=s.document.payload else {panic!("not receipt")};outcome}
#[test]
fn actual_signed_tasks_say_durable_target_independent_lookup_and_restart() {
    let r=Runtime::new();let intent=Intent::Tasks {project:r.project.clone(),page:keys::page()};
    let (client,owner)=r.exchange(intent,Fault::None);assert!(matches!(client.unwrap().document.payload,Payload::Result {body:ResultBody::Tasks {..},
        ..}));assert!(owner.is_ok());
    let (answer,owner)=r.exchange(r.say(1,0),Fault::None);assert_eq!(outcome(&answer.unwrap()),Outcome::Accepted);assert!(owner.is_ok());
    assert_eq!(r.delivery_count(1,0),1);
    r.heard(|s|s=="signed D1 text 1");
    assert_eq!(r.fakes.lock().unwrap().said.iter().filter(|s|*s=="signed D1 text 1").count(),1);
    let (again,_)=r.exchange(r.say(1,0),Fault::None);assert_eq!(outcome(&again.unwrap()),Outcome::Accepted);assert_eq!(r.delivery_count(1,0),1);
    let (conflict,_)=r.exchange(r.say(1,1),Fault::None);assert_eq!(outcome(&conflict.unwrap()),Outcome::Conflict);assert_eq!(r.delivery_count(1,1),0);
    let r=r.restart();let (again,_)=r.exchange(r.say(1,0),Fault::None);assert_eq!(outcome(&again.unwrap()),Outcome::Accepted);
        assert_eq!(r.delivery_count(1,0),1);
    let (changed,_)=r.exchange(r.say(1,1),Fault::None);assert_eq!(outcome(&changed.unwrap()),Outcome::Conflict);
}
#[test]
fn lost_ack_and_uncertain_boundaries_do_not_run_a_second_consumer() {
    let r=Runtime::new();let (answer,owner)=r.exchange(r.say(2,0),Fault::LostAck);assert!(answer.is_err()&&owner.is_err());
    let (again,_)=r.exchange(r.say(2,0),Fault::None);assert_eq!(outcome(&again.unwrap()),Outcome::Accepted);assert_eq!(r.delivery_count(2,0),1);
    let (answer,_)=r.exchange(r.say(3,1),Fault::AfterIntent);assert_eq!(outcome(&answer.unwrap()),Outcome::Uncertain);assert_eq!(r.delivery_count(3,1),0);
    let (answer,_)=r.exchange(r.say(4,1),Fault::AfterHub);assert_eq!(outcome(&answer.unwrap()),Outcome::Uncertain);
    let r=r.restart();
    for id in [3,4] {let (answer,_)=r.exchange(r.say(id,1),Fault::None);assert_eq!(outcome(&answer.unwrap()),Outcome::Uncertain);}
    assert_eq!(r.delivery_count(3,1),0);assert!(r.delivery_count(4,1)<=1);
}
#[test]
fn concurrent_fresh_proofs_same_delivery_reserve_only_one_global_intent() {
    let r=Runtime::new();let mut threads=vec![];
    for _ in 0..4 {let gateway=r.gateway.clone();let intent=r.say(5,0);threads.push(thread::spawn(move||exchange(gateway,intent,Fault::None)));}
    for t in threads {let (answer,_)=t.join().unwrap();assert!(matches!(outcome(&answer.unwrap()),Outcome::Accepted|Outcome::Uncertain));}
    let (answer,_)=r.exchange(r.say(5,0),Fault::None);assert_eq!(outcome(&answer.unwrap()),Outcome::Accepted);assert_eq!(r.delivery_count(5,0),1);
}
#[test]
fn correctly_signed_foreign_binding_stale_incarnation_and_current_grant_are_denied() {
    let r=Runtime::new();let mut bad=r.say(6,0);let Intent::Say {target,..}=&mut bad else {unreachable!()};target.incarnation=keys::id(90);
    let (answer,owner)=r.exchange(bad,Fault::None);assert!(answer.is_err()&&owner.is_err());assert_eq!(r.delivery_count(6,0),0);
    // A denied preflight must not reserve that global ID and poison a later correct intent.
    let (answer,_)=r.exchange(r.say(6,0),Fault::None);assert_eq!(outcome(&answer.unwrap()),Outcome::Accepted);
    let (config,server)=adapter::configs();let (a,b,relay)=sockets::relayed();let gateway=r.gateway.clone();
    let owner=thread::spawn(move||gateway.serve(b,server,Fault::None));let mut channel=Channel::client(a,config).unwrap();channel.handshake().unwrap();
    let mut c=keys::initial(channel.exporter.unwrap());c.binding.device=keys::id(90);
    send(&mut channel,&keys::sign(Document {context:c,payload:Payload::Intent(r.say(7,0))})).unwrap();
    assert!(receive(&mut channel).is_err());drop(channel);assert!(owner.join().unwrap().is_err());relay.finish();
    assert_eq!(r.delivery_count(7,0),0);
}

pub(super) fn begin(channel:&mut Channel,intent:Intent,grant:u64)->Signed {
    channel.handshake().unwrap();let mut context=keys::initial(channel.exporter.unwrap());context.grant=grant;
    context.attempt=fresh();context.client_nonce=fresh();let request=keys::sign(Document {context,payload:Payload::Intent(intent)});
    send(channel,&request).unwrap();let challenge=receive(channel).unwrap();verify(&challenge,&keys::public(true)).unwrap();
    assert_eq!(challenge.document.payload,Payload::Challenge {intent:request.digest().unwrap()});challenge
}
pub(super) fn proof(challenge:&Signed)->Signed {keys::sign(Document {context:challenge.document.context.clone(),
    payload:Payload::Proof {challenge:challenge.digest().unwrap()}})}
#[test]
fn grant_expiry_revoke_between_challenge_and_proof_and_old_proof_reconnect_are_denied() {
    for which in ["grant","expiry","revoke"] {
        let r=Runtime::new();let (config,server)=adapter::configs();let (a,b,relay)=sockets::relayed();let gateway=r.gateway.clone();
        let owner=thread::spawn(move||gateway.serve(b,server,Fault::None));let mut channel=Channel::client(a,config).unwrap();
        let challenge=begin(&mut channel,r.say(8,0),r.gateway.grant());
        match which {"grant"=>r.gateway.advance_grant().unwrap(),"expiry"=>r.gateway.expire().unwrap(),_=>r.gateway.revoke().unwrap()}
        let _=send(&mut channel,&proof(&challenge));assert!(receive(&mut channel).is_err());drop(channel);
        assert!(owner.join().unwrap().is_err());relay.finish();assert_eq!(r.delivery_count(8,0),0);
    }
    let r=Runtime::new();let (config,server)=adapter::configs();let (a,b,relay)=sockets::relayed();let gateway=r.gateway.clone();
    let owner=thread::spawn(move||gateway.serve(b,server,Fault::None));let mut channel=Channel::client(a,config).unwrap();
    let challenge=begin(&mut channel,r.say(9,0),1);let old=proof(&challenge);send(&mut channel,&old).unwrap();
    assert_eq!(outcome(&receive(&mut channel).unwrap()),Outcome::Accepted);channel.expect_clean_end().unwrap();channel.close().unwrap();drop(channel);
    owner.join().unwrap().unwrap();relay.finish();
    let (config,server)=adapter::configs();let (a,b,relay)=sockets::relayed();let gateway=r.gateway.clone();
    let owner=thread::spawn(move||gateway.serve(b,server,Fault::None));let mut channel=Channel::client(a,config).unwrap();
    let newer=begin(&mut channel,r.say(9,0),1);assert_ne!(newer.document.context,old.document.context);
    send(&mut channel,&old).unwrap();assert!(receive(&mut channel).is_err());drop(channel);assert!(owner.join().unwrap().is_err());relay.finish();
    assert_eq!(r.delivery_count(9,0),1);
}
#[test]
fn signed_challenge_context_and_result_rewrite_fail_before_trust_transition() {
    let r=Runtime::new();
    let (answer,owner)=r.exchange(r.say(10,0),Fault::WrongChallengeExporter);assert!(answer.is_err()&&owner.is_err());assert_eq!(r.delivery_count(10,0),0);
    let (answer,_)=r.exchange(r.say(10,0),Fault::TamperAnswer);assert!(answer.is_err());assert_eq!(r.delivery_count(10,0),1);
    let (retry,_)=r.exchange(r.say(10,0),Fault::None);assert_eq!(outcome(&retry.unwrap()),Outcome::Accepted);assert_eq!(r.delivery_count(10,0),1);
}
#[test]
fn terminating_relay_rewriting_both_channels_cannot_forge_device_intent_with_transport_key() {
    for re_sign in [false,true] {
        let r=Runtime::new();let (client_config,server)=adapter::configs();let (a,front)=sockets::pair();let (back,b)=sockets::pair();
        let gateway=r.gateway.clone();let owner_config=server.clone();let owner=thread::spawn(move||gateway.serve(b,owner_config,Fault::None));
        let relay_config=client_config.clone();
        let relay=thread::spawn(move||->std::io::Result<()> {
            let mut front=Channel::owner(front,server)?;front.handshake()?;let mut back=Channel::client(back,relay_config)?;back.handshake()?;
            let f=front.exporter.unwrap();let b=back.exporter.unwrap();assert_ne!(f,b);
            let mut request=receive(&mut front)?;assert_eq!(request.document.context.channel,f);
            request.document.context.channel=b;
            if re_sign {
                // Relay knows ONLY the public transport fixture private key, NOT the request-auth P256 key.
                let cert=tls::certs::Certificates::make(tls::certs::Kind::Valid);
                let key=rustls::crypto::ring::sign::any_supported_type(&cert.private).unwrap();
                request.signature=key.choose_scheme(&[rustls::SignatureScheme::ED25519]).unwrap()
                    .sign(&preimage(&request.document,request.algorithm,request.key).unwrap()).unwrap();
            }
            send(&mut back,&request)?;
            // Rewriter would also substitute the owner's channel in any response; no signed challenge is granted to it.
            let mut challenge=receive(&mut back)?;challenge.document.context.channel=f;send(&mut front,&challenge)
        });
        assert!(client(Channel::client(a,client_config).unwrap(),r.say(11,0),1).is_err());
        assert!(relay.join().unwrap().is_err());assert!(owner.join().unwrap().is_err());assert_eq!(r.delivery_count(11,0),0);
        let (answer,_)=r.exchange(r.say(11,0),Fault::None);assert_eq!(outcome(&answer.unwrap()),Outcome::Accepted);
    }
}

#[test]
fn tasks_grant_change_before_or_after_combined_consume_projection_never_releases_stale_result() {
    for fault in [Fault::GrantBeforeList,Fault::GrantAfterList] {
        let r=Runtime::new();let intent=Intent::Tasks {project:r.project.clone(),page:keys::page()};
        let (answer,owner)=r.exchange(intent.clone(),fault);assert!(answer.is_err()&&owner.is_err());
        let (answer,owner)=r.exchange(intent,Fault::None);assert!(answer.is_ok()&&owner.is_ok());assert_eq!(r.gateway.grant(),2);
    }
}

#[test]
fn duplicate_and_uncertain_receipts_are_scope_bound_even_without_a_new_consumer() {
    for uncertain in [false,true] {
        let r=Runtime::new();let intent=r.say(12,0);
        if !uncertain {let (first,_)=r.exchange(intent.clone(),Fault::None);assert_eq!(outcome(&first.unwrap()),Outcome::Accepted);}
        let (answer,owner)=r.exchange(intent.clone(),if uncertain {Fault::MoveUncertainReceipt}else{Fault::MoveReceipt});
        assert!(answer.is_err()&&owner.is_err(),"JoinProject after auth must cut an already signed receipt before release");
        assert_eq!(r.delivery_count(12,0),usize::from(!uncertain));
        let (old,_)=r.exchange(intent,Fault::None);assert!(old.is_err(),"old scope cannot recover receipt");
        let mut changed=r.say(12,0);let Intent::Say {target,..}=&mut changed else {unreachable!()};target.project="signed-project-B".into();
        let (conflict,_)=r.exchange(changed,Fault::None);assert_eq!(outcome(&conflict.unwrap()),Outcome::Conflict);
        assert_eq!(r.delivery_count(12,0),usize::from(!uncertain));
    }
}

#[test]
#[ignore = "explicit subprocess crash helper; scripts/check-phone-d1 --backend runs it in a private process"]
fn process_crash_helper() {
    let dir=PathBuf::from(std::env::var("NOVA_D1_CRASH_ROOT").expect("explicit fixture root required"));
    let r=Runtime::start(dir.clone(),true,None);
    std::fs::write(dir.join("fixture-meta.json"),serde_json::to_vec(&(r.sessions.clone(),r.project.clone(),r.created.clone())).unwrap()).unwrap();
    std::fs::File::open(dir.join("fixture-meta.json")).unwrap().sync_all().unwrap();std::fs::File::open(&dir).unwrap().sync_all().unwrap();
    let fault=if std::env::var("NOVA_D1_CRASH_STAGE").unwrap()=="intent" {Fault::CrashAfterIntent}else{Fault::CrashAfterHub};
    let _=r.exchange(r.say(13,0),fault);panic!("fixture process must have exited at boundary");
}
#[test]
#[ignore = "explicit subprocess recovery helper; scripts/check-phone-d1 --backend invokes after each actual crash"]
fn process_recovery_helper() {
    let dir=PathBuf::from(std::env::var("NOVA_D1_CRASH_ROOT").unwrap());
    let meta=serde_json::from_slice(&std::fs::read(dir.join("fixture-meta.json")).unwrap()).unwrap();
    let r=Runtime::start(dir,false,Some(meta));let before=r.delivery_count(13,0);
    assert_eq!(before,usize::from(std::env::var("NOVA_D1_CRASH_STAGE").unwrap()=="hub"));
    let (answer,owner)=r.exchange(r.say(13,0),Fault::None);assert!(owner.is_ok());assert_eq!(outcome(&answer.unwrap()),Outcome::Uncertain);
    assert_eq!(r.delivery_count(13,0),before);assert!(!r.fakes.lock().unwrap().said.iter().any(|s|s=="signed D1 text 13"));
}
