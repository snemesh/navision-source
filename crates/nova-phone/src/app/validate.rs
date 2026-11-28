// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Operation/domain and consumer binding rules. No transport or authority decisions.
use super::*;
fn require(ok:bool)->Result<()> {if ok {Ok(())} else {Err("typed semantics")}}
fn id(v:&Id)->Result<()> {require(*v!=[0;32])}
fn project(p:&str)->Result<()> {require(!p.is_empty()&&p.len()<=96&&!p.chars().any(char::is_control))}
pub(super) fn target(t:&Target)->Result<()> {project(&t.project)?;require(t.session>0)?;id(&t.incarnation)}
fn page(p:&Page)->Result<()> {require((1..=128).contains(&p.limit)&&p.cursor.as_ref().is_none_or(|c|!c.is_empty()&&c.len()<=MAX_TOKEN))}
fn page_info(p:&PageInfo)->Result<()> {id(&p.snapshot)?;require(p.complete==p.next.is_none()&&p.next.as_ref().is_none_or(|c|!c.is_empty()&&c.len()<=MAX_TOKEN))}
fn entry(e:&crate::Entry)->Result<()> {require(e.seq>0&&!matches!(e.content,crate::Content::Unknown))?;super::activity::validate(&e.content)}
/// Text only: what `Entries` and `Watch` carry (activity is for the phone that asked for it, docs/phone/b2-activity.md).
fn text_entry(e:&crate::Entry)->Result<()> {entry(e)?;require(!super::activity::is_activity(&e.content))}
fn ordered<T>(v:&[T],key:impl Fn(&T)->u64)->Result<()> {require(v.len()<=128&&v.windows(2).all(|p|key(&p[0])<key(&p[1])))}
pub(super) fn document(doc:&Document)->Result<()> {
    let c=&doc.context;id(&c.binding.computer)?;id(&c.binding.device)?;id(&c.binding.epoch)?;id(&c.declaration)?;require(c.grant>0)?;
    if matches!(doc.payload,Payload::Cursor(_)) {
        id(&c.boot)?;require(c.channel==[0;32]&&c.attempt==[0;32]&&c.client_nonce==[0;32]&&c.server_nonce==[0;32]
            &&c.challenge==[0;32]&&c.deadline==0)?;
    } else {
        id(&c.channel)?;id(&c.attempt)?;id(&c.client_nonce)?;
        if matches!(doc.payload,Payload::Intent(_)) {
            require(c.boot==[0;32]&&c.server_nonce==[0;32]&&c.challenge==[0;32]&&c.deadline==0)?;
        } else {id(&c.boot)?;id(&c.server_nonce)?;id(&c.challenge)?;require(c.deadline>0)?;}
    }
    match &doc.payload {
        Payload::Intent(i)=>match i {
            Intent::Overview {page:p}=>page(p),
            Intent::Tasks {project:p,page:q}|Intent::Questions {project:p,page:q}|Intent::Decisions {project:p,page:q}=>{project(p)?;page(q)},
            Intent::Decide {target:t,card,answer,message}=>{target(t)?;id(card)?;require(*message!=[0;16])?;answer.validate()},
            Intent::Entries {target:t,page:p,..}|Intent::Activity {target:t,page:p,..}=>{target(t)?;page(p)},
            Intent::Watch {target:t,budget,..}|Intent::WatchActivity {target:t,budget,..}=>{target(t)?;require((1..=512*1024).contains(budget))},
            Intent::DecisionsAt {project:p,page:q}=>{project(p)?;page(q)},
            Intent::Say {target:t,message,text}=>{target(t)?;require(*message!=[0;16]&&!text.is_empty()&&text.len()<=MAX_TEXT&&!text.contains('\0'))},
            Intent::Media(m)=>{target(m.target())?;media::validate_document(m)},
            Intent::Targets {project:p}=>project(p),
            Intent::Talk {target:t}|Intent::Mode {target:t}|Intent::Companion {target:t}=>target(t),
            Intent::Voices=>Ok(()),
            Intent::SetMode {target:t,from,to,message}=>{target(t)?;require(*message!=[0;16]&&from!=to)},
            Intent::TaskList {project:p,page:q}=>{project(p)?;page(q)},
            Intent::Archived {project:p}=>project(p),
            Intent::Archive {target:t,message,..}|Intent::Restore {target:t,message}|Intent::Stop {target:t,message}=>{target(t)?;require(*message!=[0;16])},
            Intent::Snooze {target:t,message,until}=>{target(t)?;require(*message!=[0;16]&&until.is_none_or(|u|u>0))},
            Intent::Rename {target:t,message,title}=>{target(t)?;require(*message!=[0;16])?;super::manage::title(title)},
        },
        Payload::Challenge {intent}=>id(intent),Payload::Proof {challenge}=>id(challenge),
        Payload::DecisionProof {challenge,card,answer}=>{id(challenge)?;id(card)?;id(answer)},
        Payload::ActionProof {challenge,action}=>{id(challenge)?;id(action)},
        Payload::Receipt {proof,delivery,..}=>{id(proof)?;id(delivery)},Payload::Result {proof,body}=>{id(proof)?;result(body)},
        Payload::Cursor(c)=>{id(&c.snapshot)?;id(&c.selection)?;require(c.next>0&&c.expires>0)?;match (&c.operation,&c.scope) {
            (ReadKind::Overview,Scope::Projects)=>Ok(()),
            (ReadKind::Tasks|ReadKind::Questions|ReadKind::Decisions|ReadKind::TaskList|ReadKind::DecisionsAt,Scope::Project(p))=>project(p),
            (ReadKind::Entries|ReadKind::Activity,Scope::Session(t))=>target(t),_=>Err("cursor operation scope"),
        }},
        Payload::Stream(s)=>{id(&s.proof)?;id(&s.subscription)?;require(s.cutoff>0)?;
            match &s.event {
                StreamEvent::Ack {last_seq,boundary}=>{require(s.sequence==0&&s.previous==[0;32])?;
                    if let Some(e)=boundary {entry(e)?;require(e.seq<=*last_seq)?;}Ok(())},
                StreamEvent::Entry(e)=>{require(s.sequence>0)?;id(&s.previous)?;entry(e)},
                _=>{if s.sequence==0 {require(s.previous==[0;32])} else {id(&s.previous)}},
            }
        },
    }
}
fn result(b:&ResultBody)->Result<()> {match b {
    ResultBody::Overview {projects,page}=>{page_info(page)?;require(projects.windows(2).all(|p|p[0].id<p[1].id))?;
        for p in projects {project(&p.id)?;ordered(&p.sessions,|s|s.id)?;for s in &p.sessions {
            require(s.id>0&&["asleep","idle","working","waiting","unknown"].contains(&s.state.as_str()))?;
        }}Ok(())},
    ResultBody::Tasks {project:p,tasks,page}=>{project(p)?;page_info(page)?;ordered(tasks,|t|t.id)?;
        for t in tasks {require(t.id>0&&t.session>0&&t.project==*p)?;}Ok(())},
    ResultBody::Questions {project:p,questions,page}=>{project(p)?;page_info(page)?;
        for q in questions {require(q.project==*p&&q.task>0&&q.options.is_none()&&q.revision.is_none())?;}Ok(())},
    ResultBody::Entries {target:t,entries,last_seq,page}=>{target(t)?;page_info(page)?;ordered(entries,|e|e.seq)?;
        for e in entries {text_entry(e)?;require(e.seq<=*last_seq)?;}Ok(())},
    ResultBody::Activity {target:t,entries,last_seq,page}=>{target(t)?;page_info(page)?;ordered(entries,|e|e.seq)?;
        for e in entries {entry(e)?;require(e.seq<=*last_seq)?;}Ok(())},
    ResultBody::DecisionsAt {project:p,cards,page}=>{project(p)?;page_info(page)?;super::activity::dated(p,cards)},
    ResultBody::Error(code)=>require(!matches!(code,crate::ErrorCode::Unknown)),
    ResultBody::Media(m)=>media::validate_body(m),
    ResultBody::Targets {project:p,targets}=>{project(p)?;ordered(targets,|t|t.target.session)?;
        for t in targets {target(&t.target)?;require(t.target.project==*p)?;}Ok(())},
    ResultBody::Decisions {project:p,cards,page}=>{project(p)?;page_info(page)?;
        require(cards.windows(2).all(|c|(c[0].target.session,&c[0].item)<(c[1].target.session,&c[1].item)))?;
        for c in cards {c.validate()?;require(c.target.project==*p)?;}Ok(())},
    ResultBody::Mode {target:t,offered,..}=>{target(t)?;super::manage::offered(offered)},
    ResultBody::TaskList {project:p,tasks,page}=>{project(p)?;page_info(page)?;super::manage::rows(p,tasks)},
    ResultBody::Archived {project:p,tasks}=>{project(p)?;super::manage::archived(p,tasks)},
    ResultBody::AtWork {target:t,going,working}=>{target(t)?;super::manage::at_work(*going,working)},
    // A task's voice is another session of the same project.
    ResultBody::Companion {of,companion}=>{target(of)?;target(companion)?;require(companion.project==of.project&&companion.session!=of.session)},
    ResultBody::Voices {spoken,voices,..}=>super::voices::validate(spoken,voices),
}}
pub fn validate_answer(s:&Signed,key:&PublicKey,context:&Context,proof:Id,intent:&Intent,now:u64)->Result<()> {
    verify(s,key)?;let doc=&s.document;require(doc.context==*context)?;
    match (&doc.payload,intent) {
        (Payload::Receipt {proof:p,delivery,..},_) if intent.message().is_some()=>
            require(*p==proof&&*delivery==intent.delivery_digest(&context.binding)?),
        (Payload::Result {proof:p,body},_) if *p==proof=>match (body,intent) {
            (ResultBody::Error(_),_)=>Ok(()),
            (ResultBody::Media(b),Intent::Media(m))=>media::validate_answer(b,m,&context.binding),
            (ResultBody::Targets {project:a,..},Intent::Targets {project:b})
            |(ResultBody::Archived {project:a,..},Intent::Archived {project:b})=>require(a==b),
            (ResultBody::Mode {target:a,..},Intent::Mode {target:b})
            |(ResultBody::Companion {of:a,..},Intent::Companion {target:b})=>require(a==b),
            (ResultBody::Voices {..},Intent::Voices)=>Ok(()),
            // Nothing was archived: the owner says who works, and only to an archive that did not say «with the work».
            (ResultBody::AtWork {target:a,..},Intent::Archive {target:b,with_work:false,..})=>require(a==b),
            (ResultBody::TaskList {project:a,tasks,page},Intent::TaskList {project:b,page:q})=>{
                require(a==b)?;answer_page(page,q,tasks.len(),key,context,intent,now)
            },
            (ResultBody::Overview {projects,page},Intent::Overview {page:q})=>answer_page(page,q,projects.len(),key,context,intent,now),
            (ResultBody::Tasks {project:a,tasks,page},Intent::Tasks {project:b,page:q})=>{
                require(a==b)?;answer_page(page,q,tasks.len(),key,context,intent,now)
            },
            (ResultBody::Questions {project:a,questions,page},Intent::Questions {project:b,page:q})=>{
                require(a==b)?;answer_page(page,q,questions.len(),key,context,intent,now)
            },
            (ResultBody::Decisions {project:a,cards,page},Intent::Decisions {project:b,page:q})=>{
                require(a==b)?;answer_page(page,q,cards.len(),key,context,intent,now)
            },
            (ResultBody::DecisionsAt {project:a,cards,page},Intent::DecisionsAt {project:b,page:q})=>{
                require(a==b)?;answer_page(page,q,cards.len(),key,context,intent,now)
            },
            (ResultBody::Entries {target:a,entries,last_seq,page},Intent::Entries {target:b,after,page:q})
            |(ResultBody::Activity {target:a,entries,last_seq,page},Intent::Activity {target:b,after,page:q})=>{
                require(a==b&&*last_seq>=*after&&entries.iter().all(|e|e.seq>*after))?;
                answer_page(page,q,entries.len(),key,context,intent,now)
            },_=>Err("result operation mismatch"),
        },_=>Err("answer purpose/proof mismatch"),
    }
}
fn answer_page(page:&PageInfo,request:&Page,count:usize,key:&PublicKey,ctx:&Context,intent:&Intent,now:u64)->Result<()> {
    require(count<=usize::from(request.limit))?;let mut start=0;
    if let Some(token)=&request.cursor {
        let cursor=decode(token)?;start=validate_cursor(&cursor,key,ctx,intent,now,page.snapshot,128)?;
    }
    if let Some(token)=&page.next {
        let cursor=decode(token)?;let next=validate_cursor(&cursor,key,ctx,intent,now,page.snapshot,128)?;
        require(count>0&&next==start.checked_add(count as u32).ok_or("cursor overflow")?)?;
    }Ok(())
}
pub fn validate_cursor(s:&Signed,key:&PublicKey,context:&Context,intent:&Intent,now:u64,snapshot:Id,max_items:u32)->Result<u32> {
    verify(s,key)?;let c=&s.document.context;
    require(c.binding==context.binding&&c.declaration==context.declaration&&c.grant==context.grant&&c.boot==context.boot)?;
    let Payload::Cursor(cursor)=&s.document.payload else {return Err("not cursor");};
    let operation=match intent {Intent::Overview {..}=>ReadKind::Overview,Intent::Tasks {..}=>ReadKind::Tasks,
        Intent::Questions {..}=>ReadKind::Questions,Intent::Entries {..}=>ReadKind::Entries,Intent::Decisions {..}=>ReadKind::Decisions,
        Intent::TaskList {..}=>ReadKind::TaskList,Intent::Activity {..}=>ReadKind::Activity,Intent::DecisionsAt {..}=>ReadKind::DecisionsAt,
        _=>return Err("not paged read")};
    require(cursor.operation==operation&&cursor.next<max_items&&cursor.scope==intent.scope()
        &&cursor.selection==intent.selection()?&&cursor.snapshot==snapshot&&now<cursor.expires)?;Ok(cursor.next)
}
pub struct StreamVerifier {context:Context,proof:Id,subscription:Option<Id>,sequence:u64,previous:Id,cutoff:u64,terminal:bool,after:u64,budget:usize,
    /// The stream is `WatchActivity`'s: its entries may be activity; `Watch` carries text only.
    activity:bool}
impl StreamVerifier {
    pub fn new(context:Context,proof:Id,intent:&Intent)->Result<Self> {
        let (after,budget,activity)=match intent {
            Intent::Watch {after,budget,..}=>(after,budget,false),Intent::WatchActivity {after,budget,..}=>(after,budget,true),
            _=>return Err("stream requires Watch intent"),
        };
        Ok(Self {context,proof,subscription:None,sequence:0,previous:[0;32],cutoff:0,terminal:false,after:*after,budget:*budget as usize,activity})
    }
    pub fn receive(&mut self,s:&Signed,key:&PublicKey)->Result<()> {
        if self.terminal {return Err("terminal stream");}require(encode(s)?.len()<=self.budget)?;verify(s,key)?;require(s.document.context==self.context)?;
        let Payload::Stream(frame)=&s.document.payload else {return Err("not stream");};require(frame.proof==self.proof)?;
        let terminal=matches!(frame.event,StreamEvent::Gap|StreamEvent::Revoked);
        let text=|e:&crate::Entry| self.activity||!super::activity::is_activity(&e.content);
        match &frame.event {
            StreamEvent::Entry(e)=>require(e.seq>=self.after&&text(e))?,
            StreamEvent::Ack {boundary:Some(e),..}=>require(text(e))?,
            _=>{},
        }
        match self.subscription {
            None=>{require(frame.sequence==0&&frame.previous==[0;32])?;
                match &frame.event {
                    StreamEvent::Ack {boundary,last_seq}=>require(self.after==0||boundary.as_ref().is_some_and(|e|e.seq==self.after&&*last_seq>=self.after))?,
                    StreamEvent::Gap|StreamEvent::Revoked=>{},_=>return Err("missing ack/initial terminal"),
                }
            }
            Some(id)=>{require(frame.subscription==id&&frame.sequence==self.sequence.checked_add(1).ok_or("stream exhausted")?
                &&frame.previous==self.previous&&if terminal {frame.cutoff>=self.cutoff}else{frame.cutoff==self.cutoff})?;}
        }
        self.subscription=Some(frame.subscription);self.sequence=frame.sequence;self.previous=s.digest()?;self.cutoff=frame.cutoff;self.terminal=terminal;Ok(())
    }
}
