// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Strict versioned encoding with typed enums and bounded, canonical decoding.
use super::{*, wire::{Wire,R,W,Token,record}};
record!(Binding {computer,device,epoch});
record!(Context {binding,declaration,grant,attempt,channel,boot,client_nonce,server_nonce,challenge,deadline});
record!(Target {project,session,incarnation}); record!(Addressed {target,dispatcher});
record!(Cursor {operation,scope,snapshot,selection,next,expires});
record!(Stream {proof,subscription,sequence,previous,cutoff,event});
record!(Document {context,payload});
record!(crate::Project {id,name,sessions}); record!(crate::Session {id,title,dispatcher,state});
record!(crate::Task {id,session,project,title,status}); record!(crate::Question {id,task,project,prompt,options,revision});
record!(crate::Entry {seq,at,content});
macro_rules! unit_enum { ($t:ty; $($tag:literal => $v:path),+) => {impl Wire for $t {
    fn put(&self,w:&mut W)->Result<()> { match self { $($v=>$tag as u8),+ }.put(w) }
    fn get(r:&mut R<'_>)->Result<Self> { match u8::get(r)? { $($tag=>Ok($v)),+, _=>Err("unknown enum") } }
}}; }
unit_enum!(ReadKind; 1=>ReadKind::Overview,2=>ReadKind::Tasks,3=>ReadKind::Questions,4=>ReadKind::Entries,5=>ReadKind::Decisions,
    6=>ReadKind::TaskList,7=>ReadKind::Activity,8=>ReadKind::DecisionsAt);
unit_enum!(Outcome;1=>Outcome::Accepted,2=>Outcome::Uncertain,3=>Outcome::Conflict);
unit_enum!(crate::TaskStatus;0=>crate::TaskStatus::Unknown,1=>crate::TaskStatus::Asleep,2=>crate::TaskStatus::Idle,
    3=>crate::TaskStatus::Working,4=>crate::TaskStatus::Waiting);
unit_enum!(crate::ErrorCode;1=>crate::ErrorCode::Protocol,2=>crate::ErrorCode::Unauthorized,3=>crate::ErrorCode::Forbidden,
    4=>crate::ErrorCode::Unsupported,5=>crate::ErrorCode::InvalidRequest,6=>crate::ErrorCode::Conflict,
    7=>crate::ErrorCode::Uncertain,8=>crate::ErrorCode::Unavailable,255=>crate::ErrorCode::Unknown);
impl Wire for Page {
    fn put(&self,w:&mut W)->Result<()> { self.limit.put(w)?; self.cursor.clone().map(Token).put(w) }
    fn get(r:&mut R<'_>)->Result<Self> { Ok(Self {limit:u16::get(r)?,cursor:Option::<Token>::get(r)?.map(|x|x.0)}) }
}
impl Wire for PageInfo {
    fn put(&self,w:&mut W)->Result<()> { self.snapshot.put(w)?;self.next.clone().map(Token).put(w)?;self.complete.put(w) }
    fn get(r:&mut R<'_>)->Result<Self> {
        Ok(Self {snapshot:Wire::get(r)?,next:Option::<Token>::get(r)?.map(|x|x.0),complete:Wire::get(r)?})
    }
}
impl Wire for Scope {
    fn put(&self,w:&mut W)->Result<()> {match self {
        Self::Projects=>1u8.put(w),Self::Project(p)=>{2u8.put(w)?;p.put(w)},Self::Session(t)=>{3u8.put(w)?;t.put(w)}
    }}
    fn get(r:&mut R<'_>)->Result<Self> {match u8::get(r)? {
        1=>Ok(Self::Projects),2=>Ok(Self::Project(Wire::get(r)?)),3=>Ok(Self::Session(Wire::get(r)?)),_=>Err("scope")
    }}
}
macro_rules! put_fields { ($w:ident,$tag:literal,$($x:ident),+) => {{ ($tag as u8).put($w)?; $($x.put($w)?;)+ Ok(()) }}; }
impl Wire for Intent {
    fn put(&self,w:&mut W)->Result<()> { match self {
        Self::Overview {page}=>put_fields!(w,1,page),Self::Tasks {project,page}=>put_fields!(w,2,project,page),
        Self::Questions {project,page}=>put_fields!(w,3,project,page),Self::Entries {target,after,page}=>put_fields!(w,4,target,after,page),
        Self::Watch {target,after,budget}=>put_fields!(w,5,target,after,budget),Self::Say {target,message,text}=>put_fields!(w,6,target,message,text),
        Self::Media(m)=>put_fields!(w,16,m),Self::Targets {project}=>put_fields!(w,17,project),
        Self::Decisions {project,page}=>put_fields!(w,18,project,page),
        Self::Decide {target,card,answer,message}=>put_fields!(w,19,target,card,answer,message),
        Self::Talk {target}=>put_fields!(w,20,target),
        Self::Mode {target}=>put_fields!(w,21,target),Self::SetMode {target,from,to,message}=>put_fields!(w,22,target,from,to,message),
        Self::TaskList {project,page}=>put_fields!(w,23,project,page),Self::Archived {project}=>put_fields!(w,24,project),
        Self::Archive {target,message,with_work}=>put_fields!(w,25,target,message,with_work),
        Self::Restore {target,message}=>put_fields!(w,26,target,message),
        Self::Snooze {target,message,until}=>put_fields!(w,27,target,message,until),
        Self::Stop {target,message}=>put_fields!(w,28,target,message),
        Self::Rename {target,message,title}=>put_fields!(w,29,target,message,title),
        Self::Activity {target,after,page}=>put_fields!(w,30,target,after,page),
        Self::WatchActivity {target,after,budget}=>put_fields!(w,31,target,after,budget),
        Self::DecisionsAt {project,page}=>put_fields!(w,32,project,page),
        Self::Companion {target}=>put_fields!(w,33,target),
        Self::Voices=>34u8.put(w),
    }}
    fn get(r:&mut R<'_>)->Result<Self> {Ok(match u8::get(r)? {
        1=>Self::Overview {page:Wire::get(r)?},2=>Self::Tasks {project:Wire::get(r)?,page:Wire::get(r)?},
        3=>Self::Questions {project:Wire::get(r)?,page:Wire::get(r)?},
        4=>Self::Entries {target:Wire::get(r)?,after:Wire::get(r)?,page:Wire::get(r)?},
        5=>Self::Watch {target:Wire::get(r)?,after:Wire::get(r)?,budget:Wire::get(r)?},
        6=>Self::Say {target:Wire::get(r)?,message:Wire::get(r)?,text:Wire::get(r)?},16=>Self::Media(Wire::get(r)?),
        17=>Self::Targets {project:Wire::get(r)?},18=>Self::Decisions {project:Wire::get(r)?,page:Wire::get(r)?},
        19=>Self::Decide {target:Wire::get(r)?,card:Wire::get(r)?,answer:Wire::get(r)?,message:Wire::get(r)?},
        20=>Self::Talk {target:Wire::get(r)?},
        21=>Self::Mode {target:Wire::get(r)?},
        22=>Self::SetMode {target:Wire::get(r)?,from:Wire::get(r)?,to:Wire::get(r)?,message:Wire::get(r)?},
        23=>Self::TaskList {project:Wire::get(r)?,page:Wire::get(r)?},24=>Self::Archived {project:Wire::get(r)?},
        25=>Self::Archive {target:Wire::get(r)?,message:Wire::get(r)?,with_work:Wire::get(r)?},
        26=>Self::Restore {target:Wire::get(r)?,message:Wire::get(r)?},
        27=>Self::Snooze {target:Wire::get(r)?,message:Wire::get(r)?,until:Wire::get(r)?},
        28=>Self::Stop {target:Wire::get(r)?,message:Wire::get(r)?},
        29=>Self::Rename {target:Wire::get(r)?,message:Wire::get(r)?,title:Wire::get(r)?},
        30=>Self::Activity {target:Wire::get(r)?,after:Wire::get(r)?,page:Wire::get(r)?},
        31=>Self::WatchActivity {target:Wire::get(r)?,after:Wire::get(r)?,budget:Wire::get(r)?},
        32=>Self::DecisionsAt {project:Wire::get(r)?,page:Wire::get(r)?},
        33=>Self::Companion {target:Wire::get(r)?},
        34=>Self::Voices,
        _=>return Err("unknown operation"),
    })}
}
impl Wire for crate::Content {
    fn put(&self,w:&mut W)->Result<()> {match self {
        Self::User {text}=>put_fields!(w,1,text),Self::Text {text}=>put_fields!(w,2,text),Self::TurnStarted=>3u8.put(w),
        Self::TurnFinished {ok}=>put_fields!(w,4,ok),Self::Withheld=>5u8.put(w),Self::Unknown=>Err("unknown content"),
        Self::Step {call,kind,text}=>put_fields!(w,6,call,kind,text),Self::StepEnded {call,ok}=>put_fields!(w,7,call,ok),
        Self::Asked {item,kind,text,open}=>put_fields!(w,8,item,kind,text,open),Self::Settled {item,how}=>put_fields!(w,9,item,how),
        Self::Note {kind,text}=>put_fields!(w,10,kind,text),Self::Stalled=>11u8.put(w),
    }}
    fn get(r:&mut R<'_>)->Result<Self> {Ok(match u8::get(r)? {
        1=>Self::User {text:Wire::get(r)?},2=>Self::Text {text:Wire::get(r)?},3=>Self::TurnStarted,
        4=>Self::TurnFinished {ok:Wire::get(r)?},5=>Self::Withheld,
        6=>Self::Step {call:Wire::get(r)?,kind:Wire::get(r)?,text:Wire::get(r)?},7=>Self::StepEnded {call:Wire::get(r)?,ok:Wire::get(r)?},
        8=>Self::Asked {item:Wire::get(r)?,kind:Wire::get(r)?,text:Wire::get(r)?,open:Wire::get(r)?},
        9=>Self::Settled {item:Wire::get(r)?,how:Wire::get(r)?},10=>Self::Note {kind:Wire::get(r)?,text:Wire::get(r)?},11=>Self::Stalled,
        _=>return Err("unknown content"),
    })}
}
impl Wire for ResultBody {
    fn put(&self,w:&mut W)->Result<()> {match self {
        Self::Overview {projects,page}=>put_fields!(w,1,projects,page),Self::Tasks {project,tasks,page}=>put_fields!(w,2,project,tasks,page),
        Self::Questions {project,questions,page}=>put_fields!(w,3,project,questions,page),
        Self::Entries {target,entries,last_seq,page}=>put_fields!(w,4,target,entries,last_seq,page),Self::Error(code)=>put_fields!(w,5,code),
        Self::Media(m)=>put_fields!(w,16,m),Self::Targets {project,targets}=>put_fields!(w,17,project,targets),
        Self::Decisions {project,cards,page}=>put_fields!(w,18,project,cards,page),
        Self::Mode {target,mode,offered}=>put_fields!(w,21,target,mode,offered),
        Self::TaskList {project,tasks,page}=>put_fields!(w,23,project,tasks,page),
        Self::Archived {project,tasks}=>put_fields!(w,24,project,tasks),
        Self::AtWork {target,going,working}=>put_fields!(w,25,target,going,working),
        Self::Activity {target,entries,last_seq,page}=>put_fields!(w,30,target,entries,last_seq,page),
        Self::DecisionsAt {project,cards,page}=>put_fields!(w,32,project,cards,page),
        Self::Companion {of,companion}=>put_fields!(w,33,of,companion),
        Self::Voices {spoken,voices,complete}=>put_fields!(w,34,spoken,voices,complete),
    }}
    fn get(r:&mut R<'_>)->Result<Self> {Ok(match u8::get(r)? {
        1=>Self::Overview {projects:Wire::get(r)?,page:Wire::get(r)?},
        2=>Self::Tasks {project:Wire::get(r)?,tasks:Wire::get(r)?,page:Wire::get(r)?},
        3=>Self::Questions {project:Wire::get(r)?,questions:Wire::get(r)?,page:Wire::get(r)?},
        4=>Self::Entries {target:Wire::get(r)?,entries:Wire::get(r)?,last_seq:Wire::get(r)?,page:Wire::get(r)?},
        5=>Self::Error(Wire::get(r)?),16=>Self::Media(Wire::get(r)?),
        17=>Self::Targets {project:Wire::get(r)?,targets:Wire::get(r)?},
        18=>Self::Decisions {project:Wire::get(r)?,cards:Wire::get(r)?,page:Wire::get(r)?},
        21=>Self::Mode {target:Wire::get(r)?,mode:Wire::get(r)?,offered:Wire::get(r)?},
        23=>Self::TaskList {project:Wire::get(r)?,tasks:Wire::get(r)?,page:Wire::get(r)?},
        24=>Self::Archived {project:Wire::get(r)?,tasks:Wire::get(r)?},
        25=>Self::AtWork {target:Wire::get(r)?,going:Wire::get(r)?,working:Wire::get(r)?},
        30=>Self::Activity {target:Wire::get(r)?,entries:Wire::get(r)?,last_seq:Wire::get(r)?,page:Wire::get(r)?},
        32=>Self::DecisionsAt {project:Wire::get(r)?,cards:Wire::get(r)?,page:Wire::get(r)?},
        33=>Self::Companion {of:Wire::get(r)?,companion:Wire::get(r)?},
        34=>Self::Voices {spoken:Wire::get(r)?,voices:Wire::get(r)?,complete:Wire::get(r)?},_=>return Err("result tag"),
    })}
}
impl Wire for StreamEvent {
    fn put(&self,w:&mut W)->Result<()> {match self {
        Self::Ack {last_seq,boundary}=>put_fields!(w,1,last_seq,boundary),Self::Entry(e)=>put_fields!(w,2,e),
        Self::Gap=>3u8.put(w),Self::Revoked=>4u8.put(w),
    }}
    fn get(r:&mut R<'_>)->Result<Self> {Ok(match u8::get(r)? {
        1=>Self::Ack {last_seq:Wire::get(r)?,boundary:Wire::get(r)?},2=>Self::Entry(Wire::get(r)?),3=>Self::Gap,4=>Self::Revoked,
        _=>return Err("stream event"),
    })}
}
impl Wire for Payload {
    fn put(&self,w:&mut W)->Result<()> {match self {
        Self::Intent(i)=>put_fields!(w,1,i),Self::Challenge {intent}=>put_fields!(w,2,intent),Self::Proof {challenge}=>put_fields!(w,3,challenge),
        Self::Result {proof,body}=>put_fields!(w,4,proof,body),Self::Receipt {proof,delivery,outcome}=>put_fields!(w,5,proof,delivery,outcome),
        Self::Cursor(c)=>put_fields!(w,6,c),Self::Stream(s)=>put_fields!(w,7,s),
        Self::DecisionProof {challenge,card,answer}=>put_fields!(w,8,challenge,card,answer),
        Self::ActionProof {challenge,action}=>put_fields!(w,9,challenge,action),
    }}
    fn get(r:&mut R<'_>)->Result<Self> {Ok(match u8::get(r)? {
        1=>Self::Intent(Wire::get(r)?),2=>Self::Challenge {intent:Wire::get(r)?},3=>Self::Proof {challenge:Wire::get(r)?},
        4=>Self::Result {proof:Wire::get(r)?,body:Wire::get(r)?},
        5=>Self::Receipt {proof:Wire::get(r)?,delivery:Wire::get(r)?,outcome:Wire::get(r)?},6=>Self::Cursor(Wire::get(r)?),
        7=>Self::Stream(Wire::get(r)?),
        8=>Self::DecisionProof {challenge:Wire::get(r)?,card:Wire::get(r)?,answer:Wire::get(r)?},
        9=>Self::ActionProof {challenge:Wire::get(r)?,action:Wire::get(r)?},_=>return Err("purpose"),
    })}
}
pub fn encode(s:&Signed)->Result<Vec<u8>> {
    let mut bytes=super::preimage(&s.document,s.algorithm,s.key)?;
    if s.signature.len()!=64 { return Err("signature width"); } bytes.extend_from_slice(&s.signature);Ok(bytes)
}
pub fn decode(bytes:&[u8])->Result<Signed> {
    if bytes.len()>MAX_FRAME+64 {return Err("frame budget");}
    let mut r=R {bytes,at:0}; if r.raw(MAGIC.len())?!=MAGIC || u16::get(&mut r)?!=PROFILE {return Err("profile/magic");}
    let role=Role::get(&mut r)?;let algorithm=Algorithm::get(&mut r)?;let key=Id::get(&mut r)?; let document=Document::get(&mut r)?;
    let signature=r.raw(64)?.to_vec();if r.at!=bytes.len() {return Err("trailing bytes");}
    if role!=document.payload.role() || algorithm!=role.algorithm() {return Err("purpose role/algorithm");}
    super::validate::document(&document)?;
    let result=Signed {algorithm,key,document,signature};
    if super::preimage(&result.document,algorithm,key)?!=bytes[..bytes.len()-64] {return Err("noncanonical");}
    Ok(result)
}
pub(super) fn document_bytes(doc:&Document)->Result<Vec<u8>> {let mut w=W(vec![]);doc.put(&mut w)?;Ok(w.0)}
pub fn intent_bytes(intent:&Intent)->Result<Vec<u8>> {let mut w=W(vec![]);intent.put(&mut w)?;Ok(w.0)}

pub(super) fn payload_bytes(p:&Payload)->Result<Vec<u8>> {let mut w=W(vec![]);p.put(&mut w)?;Ok(w.0)}
