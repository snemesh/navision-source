// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
#![allow(dead_code)] // Shared public-key fixture support is also imported by the actual backend integration tests.
use nova_phone::app::*;
use ring::{rand::SystemRandom,signature::{self,KeyPair}};
pub fn id(byte:u8)->Id {[byte;32]}
pub fn public(owner:bool)->PublicKey {
    let algorithm=if owner {Algorithm::Ed25519}else{Algorithm::P256};
    let public=if owner {root().public_key().as_ref().to_vec()}else{unhex(concat!(
        "046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
        "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5"))};
    let _=algorithm;PublicKey {public,role:if owner {Role::Owner}else{Role::Device}}
}
/// PUBLIC scalar-two fixture point: the decision key of the test device, never a real identity.
pub fn decision()->PublicKey {PublicKey {role:Role::Decision,public:unhex(concat!(
    "047cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978",
    "07775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1"))}}
pub fn key_of(role:Role)->PublicKey {match role {Role::Owner=>public(true),Role::Decision=>decision(),_=>public(false)}}
pub fn algorithm_of(key:&PublicKey)->Algorithm {key.role.algorithm()}
fn root()->signature::Ed25519KeyPair {
    signature::Ed25519KeyPair::from_seed_unchecked(&unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")).unwrap()
}
pub fn unhex(s:&str)->Vec<u8> {s.as_bytes().as_chunks::<2>().0.iter().map(|s|u8::from_str_radix(std::str::from_utf8(s).unwrap(),16).unwrap()).collect()}
pub fn hex(s:&[u8])->String {s.iter().map(|b|format!("{b:02x}")).collect()}
pub fn raw_sign(owner:bool,bytes:&[u8])->Vec<u8> {raw_sign_as(if owner {Role::Owner}else{Role::Device},bytes)}
pub fn raw_sign_as(role:Role,bytes:&[u8])->Vec<u8> {
    if role==Role::Owner {root().sign(bytes).as_ref().to_vec()}else {
        // PUBLIC scalar-one (request) and scalar-two (decision) fixtures, never real identities.
        let rng=SystemRandom::new();let mut scalar=[0;32];scalar[31]=if role==Role::Decision {2}else{1};
        let key=signature::EcdsaKeyPair::from_private_key_and_public_key(&signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &scalar,&key_of(role).public,&rng).unwrap();normalize_p256(key.sign(&rng,bytes).unwrap().as_ref()).unwrap()
    }
}
pub fn sign(document:Document)->Signed {
    let role=document.payload.role();let key=key_of(role);let algorithm=role.algorithm();
    let bytes=preimage(&document,algorithm,key.id()).unwrap();
    Signed {algorithm,key:key.id(),document,signature:raw_sign_as(role,&bytes)}
}
/// PUBLIC root of the test computer (RFC 8032 test 2 seed): it signs the declaration, never a per-request frame.
fn authority()->signature::Ed25519KeyPair {
    signature::Ed25519KeyPair::from_seed_unchecked(&unhex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")).unwrap()
}
pub fn authority_public()->[u8;32] {authority().public_key().as_ref().try_into().unwrap()}
/// The signed declaration of generation `generation` endorsing the test response key.
pub fn signed_declaration(generation:u64)->Vec<u8> {
    use nova_phone::trust as t;
    let key=key_id(Role::Root,&authority_public());
    let body=t::Body::Declaration(t::Declaration {computer:key,generation,application:PROFILE,transport:id(18),
        response:public(true).public.try_into().unwrap()});
    let signature=authority().sign(&t::preimage(&body,key).unwrap()).as_ref().to_vec();
    t::encode(&t::Signed {key,body,signature}).unwrap()
}
pub fn binding()->Binding {Binding {computer:key_id(Role::Root,&authority_public()),device:id(2),epoch:id(3)}}
pub fn declaration()->Id {nova_phone::trust::decode(&signed_declaration(1)).unwrap().digest().unwrap()}
/// The client's pinned trust, as pairing leaves it: the root from the offer and the declaration it accepted.
pub fn pinned(grant:u64)->client::Device {client::Device::pinned(binding(),grant,&authority_public(),&signed_declaration(1),None).unwrap().0}
pub fn initial(channel:Id)->Context {Context {binding:binding(),declaration:declaration(),grant:1,attempt:id(4),channel,boot:[0;32],client_nonce:id(5),
    server_nonce:[0;32],challenge:[0;32],deadline:0}}
pub fn full()->Context {let mut c=initial(id(6));c.boot=id(7);c.server_nonce=id(8);c.challenge=id(9);c.deadline=60;c}
pub fn target()->Target {Target {project:"fixture-project".into(),session:7,incarnation:id(10)}}
pub fn page()->Page {Page {limit:128,cursor:None}}
pub fn info()->PageInfo {PageInfo {snapshot:id(11),next:None,complete:true}}
pub fn intents()->Vec<Intent> {vec![Intent::Overview {page:page()},Intent::Tasks {project:target().project,page:page()},
    Intent::Questions {project:target().project,page:page()},Intent::Entries {target:target(),after:0,page:page()},
    Intent::Watch {target:target(),after:0,budget:512*1024},Intent::Say {target:target(),message:[12;16],text:"fixture text é\ncode".into()}]}
pub fn documents()->Vec<Document> {
    let mut out:Vec<_>=intents().into_iter().map(|i|Document {context:initial(id(6)),payload:Payload::Intent(i)}).collect();
    let bodies=vec![Payload::Challenge {intent:id(13)},Payload::Proof {challenge:id(14)},
        Payload::Result {proof:id(15),body:ResultBody::Overview {projects:vec![nova_phone::Project {id:target().project,name:"Project".into(),
            sessions:vec![nova_phone::Session {id:7,title:"Task".into(),dispatcher:false,state:"idle".into()}]}],page:info()}},
        Payload::Result {proof:id(15),body:ResultBody::Tasks {project:target().project,tasks:vec![nova_phone::Task {id:7,session:7,
            project:target().project,title:"Task".into(),status:nova_phone::TaskStatus::Idle}],page:info()}},
        Payload::Result {proof:id(15),body:ResultBody::Questions {project:target().project,questions:vec![nova_phone::Question {
            id:None,task:7,project:target().project,prompt:"Continue?".into(),options:None,revision:None}],page:info()}},
        Payload::Result {proof:id(15),body:ResultBody::Entries {target:target(),entries:vec![entry()],last_seq:1,page:info()}},
        Payload::Result {proof:id(15),body:ResultBody::Error(nova_phone::ErrorCode::Forbidden)},
        Payload::Receipt {proof:id(15),delivery:id(16),outcome:Outcome::Accepted},
        Payload::Receipt {proof:id(15),delivery:id(16),outcome:Outcome::Uncertain},
        Payload::Receipt {proof:id(15),delivery:id(16),outcome:Outcome::Conflict}];
    out.extend(bodies.into_iter().map(|payload|Document {context:full(),payload}));
    for (operation,scope) in [(ReadKind::Overview,Scope::Projects),(ReadKind::Tasks,Scope::Project(target().project)),
        (ReadKind::Questions,Scope::Project(target().project)),(ReadKind::Entries,Scope::Session(target()))] {
        let mut context=full();context.channel=[0;32];context.attempt=[0;32];context.client_nonce=[0;32];
        context.server_nonce=[0;32];context.challenge=[0;32];context.deadline=0;
        out.push(Document {context,payload:Payload::Cursor(Cursor {operation,scope,snapshot:id(11),selection:id(17),next:1,expires:60})});
    }
    for (n,event) in [StreamEvent::Ack {last_seq:1,boundary:Some(entry())},StreamEvent::Entry(entry()),StreamEvent::Gap,StreamEvent::Revoked]
        .into_iter().enumerate() {
        out.push(Document {context:full(),payload:Payload::Stream(Stream {proof:id(15),subscription:id(18),sequence:n as u64,
            previous:if n==0 {[0;32]}else{id(19)},cutoff:1,event})});
    }
    for content in [nova_phone::Content::User {text:"user".into()},nova_phone::Content::TurnStarted,
        nova_phone::Content::TurnFinished {ok:true},nova_phone::Content::TurnFinished {ok:false},nova_phone::Content::Withheld] {
        out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Entries {target:target(),
            entries:vec![nova_phone::Entry {content,..entry()}],last_seq:1,page:info()}}});
    }
    for status in [nova_phone::TaskStatus::Unknown,nova_phone::TaskStatus::Asleep,nova_phone::TaskStatus::Working,nova_phone::TaskStatus::Waiting] {
        let mut d=out[9].clone();let Payload::Result {body:ResultBody::Tasks {tasks,..},..}=&mut d.payload else {unreachable!()};
        tasks[0].status=status;out.push(d);
    }
    let mut d=out[10].clone();let Payload::Result {body:ResultBody::Questions {questions,..},..}=&mut d.payload else {unreachable!()};
    questions[0].id=Some("card".into());out.push(d);
    for n in 0..4 {
        let mut cursor=out[16+n].clone();let Payload::Cursor(c)=&mut cursor.payload else {unreachable!()};
        c.selection=intents()[n].selection().unwrap();let token=encode(&sign(cursor)).unwrap();
        let mut d=out[n].clone();let Payload::Intent(i)=&mut d.payload else {unreachable!()};
        match i {Intent::Overview {page}|Intent::Tasks {page,..}|Intent::Questions {page,..}|Intent::Entries {page,..}=>page.cursor=Some(token),_=>unreachable!()}
        out.push(d);
    }
    let mut d=out[9].clone();let mut cursor=out[17].clone();
    let Payload::Cursor(c)=&mut cursor.payload else {unreachable!()};c.selection=intents()[1].selection().unwrap();
    let token=encode(&sign(cursor)).unwrap();
    let Payload::Result {body:ResultBody::Tasks {page,..},..}=&mut d.payload else {unreachable!()};
    page.next=Some(token);page.complete=false;out.push(d);
    for code in [nova_phone::ErrorCode::Protocol,nova_phone::ErrorCode::Unauthorized,nova_phone::ErrorCode::Unsupported,
        nova_phone::ErrorCode::InvalidRequest,nova_phone::ErrorCode::Conflict,nova_phone::ErrorCode::Uncertain,nova_phone::ErrorCode::Unavailable] {
        out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Error(code)}});
    }
    for event in [StreamEvent::Gap,StreamEvent::Revoked] {
        out.push(Document {context:full(),payload:Payload::Stream(Stream {proof:id(15),subscription:id(18),sequence:0,
            previous:[0;32],cutoff:1,event})});
    }
    out
}
pub fn entry()->nova_phone::Entry {nova_phone::Entry {seq:1,at:1,content:nova_phone::Content::Text {text:"boundary".into()}}}
