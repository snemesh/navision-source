// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Correctly signed wrong-context answers/cursors/stream chains still fail consumer validation.
use super::*;
#[test]
fn typed_answer_cursor_and_stream_replay_negative_matrix() {
    let docs=documents();let owner=public(true);let context=full();
    let Intent::Tasks {..}=intents()[1] else {unreachable!()};
    let result=sign(docs[9].clone());validate_answer(&result,&owner,&context,id(15),&intents()[1],1).unwrap();
    assert!(validate_answer(&result,&owner,&context,id(15),&intents()[2],1).is_err());
    let mut wrong=result.document.clone();wrong.context.channel=id(99);assert!(validate_answer(&sign(wrong),&owner,&context,id(15),&intents()[1],1).is_err());
    let mut cursor=docs[17].clone();let Payload::Cursor(c)=&mut cursor.payload else {unreachable!()};
    c.selection=intents()[1].selection().unwrap();let signed=sign(cursor.clone());
    assert_eq!(validate_cursor(&signed,&owner,&context,&intents()[1],1,id(11),2),Ok(1));
    for change in 0..6 {
        let mut c=context.clone();let mut i=intents()[1].clone();let mut now=1;let mut snapshot=id(11);
        match change {0=>c.binding.device=id(99),1=>c.grant+=1,2=>c.boot=id(99),3=>i=intents()[2].clone(),4=>now=60,_=>snapshot=id(99)}
        assert!(validate_cursor(&signed,&owner,&c,&i,now,snapshot,2).is_err());
    }
    let watch=Intent::Watch {target:target(),after:1,budget:512*1024};
    let mut verifier=StreamVerifier::new(context,id(15),&watch).unwrap();let ack=sign(docs[20].clone());verifier.receive(&ack,&owner).unwrap();
    assert!(verifier.receive(&ack,&owner).is_err());
    let mut event=docs[21].clone();let Payload::Stream(e)=&mut event.payload else {unreachable!()};e.previous=ack.digest().unwrap();
    let event=sign(event);verifier.receive(&event,&owner).unwrap();assert!(verifier.receive(&event,&owner).is_err());
    let mut end=docs[23].clone();let Payload::Stream(e)=&mut end.payload else {unreachable!()};
    e.sequence=2;e.previous=event.digest().unwrap();let end=sign(end);verifier.receive(&end,&owner).unwrap();
    assert!(verifier.receive(&end,&owner).is_err());
}

#[test]
fn correctly_signed_page_scope_context_and_stream_semantics_are_not_authority() {
    let owner=public(true);let context=full();let docs=documents();let intent=intents()[1].clone();
    for field in 0..10 {
        let mut d=docs[9].clone();let c=&mut d.context;
        match field {0=>c.binding.computer=id(90),1=>c.binding.device=id(90),2=>c.binding.epoch=id(90),3=>c.grant+=1,
            4=>c.channel=id(90),5=>c.attempt=id(90),6=>c.boot=id(90),7=>c.client_nonce=id(90),8=>c.server_nonce=id(90),_=>c.deadline+=1}
        assert!(validate_answer(&sign(d),&owner,&context,id(15),&intent,1).is_err());
    }
    let mut d=docs[9].clone();let Payload::Result {body:ResultBody::Tasks {tasks,..},..}=&mut d.payload else {unreachable!()};
    let mut second=tasks[0].clone();second.id+=1;second.session+=1;tasks.push(second);
    let intent=Intent::Tasks {project:target().project,page:Page {limit:1,cursor:None}};
    assert!(validate_answer(&sign(d),&owner,&context,id(15),&intent,1).is_err());
    let request=Intent::Entries {target:target(),after:1,page:page()};
    assert!(validate_answer(&sign(docs[11].clone()),&owner,&context,id(15),&request,1).is_err());
    let mut cursor=docs[17].clone();let Payload::Cursor(c)=&mut cursor.payload else {unreachable!()};
    c.selection=intents()[1].selection().unwrap();c.operation=ReadKind::Questions;
    assert!(validate_cursor(&sign(cursor),&owner,&context,&intents()[1],1,id(11),2).is_err());
    let mut cursor=docs[17].clone();let Payload::Cursor(c)=&mut cursor.payload else {unreachable!()};
    c.selection=intents()[1].selection().unwrap();c.next=2;
    assert!(validate_cursor(&sign(cursor),&owner,&context,&intents()[1],1,id(11),2).is_err());
    assert!(StreamVerifier::new(context.clone(),id(15),&intents()[1]).is_err());
    for mutation in 0..5 {
        let watch=Intent::Watch {target:target(),after:1,budget:512*1024};
        let mut v=StreamVerifier::new(context.clone(),id(15),&watch).unwrap();let ack=sign(docs[20].clone());v.receive(&ack,&owner).unwrap();
        let mut d=docs[21].clone();let Payload::Stream(s)=&mut d.payload else {unreachable!()};s.previous=ack.digest().unwrap();
        match mutation {0=>s.subscription=id(90),1=>s.sequence+=1,2=>s.previous=id(90),3=>s.cutoff+=1,_=>s.proof=id(90)}
        assert!(v.receive(&sign(d),&owner).is_err());
    }
    let watch=Intent::Watch {target:target(),after:2,budget:512*1024};let mut v=StreamVerifier::new(context.clone(),id(15),&watch).unwrap();
    let mut ack=docs[20].clone();let Payload::Stream(Stream {event:StreamEvent::Ack {last_seq,boundary},..})=&mut ack.payload else {unreachable!()};
    *last_seq=2;boundary.as_mut().unwrap().seq=2;let ack=sign(ack);v.receive(&ack,&owner).unwrap();
    let mut e=docs[21].clone();let Payload::Stream(s)=&mut e.payload else {unreachable!()};s.previous=ack.digest().unwrap();
    assert!(v.receive(&sign(e),&owner).is_err());
    let watch=Intent::Watch {target:target(),after:0,budget:1};
    assert!(StreamVerifier::new(context,id(15),&watch).unwrap().receive(&sign(docs[20].clone()),&owner).is_err());
}

#[test]
fn missing_boundary_can_only_terminate_or_resync_never_silently_continue() {
    let owner=public(true);let docs=documents();let watch=Intent::Watch {target:target(),after:90,budget:512*1024};
    for event in [StreamEvent::Gap,StreamEvent::Revoked] {
        let mut v=StreamVerifier::new(full(),id(15),&watch).unwrap();let mut initial=docs[20].clone();
        let Payload::Stream(s)=&mut initial.payload else {unreachable!()};s.event=event;
        let signed=sign(initial);v.receive(&signed,&owner).unwrap();assert!(v.receive(&signed,&owner).is_err());
        assert!(v.receive(&sign(docs[21].clone()),&owner).is_err());
    }
    let mut v=StreamVerifier::new(full(),id(15),&watch).unwrap();assert!(v.receive(&sign(docs[20].clone()),&owner).is_err());
    assert!(v.receive(&sign(docs[21].clone()),&owner).is_err());
}

#[test]
fn body_budget_is_separate_from_frame_allowance() {
    let projects=vec![nova_phone::Project {id:"p".into(),name:"p".into(),sessions:(1..=8).map(|id|nova_phone::Session {
        id,title:"x".repeat(65530),dispatcher:false,state:"idle".into()}).collect()}];
    let d=Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Overview {projects,page:info()}}};
    assert_eq!(preimage(&d,Algorithm::Ed25519,public(true).id()),Err("body budget"));
}
