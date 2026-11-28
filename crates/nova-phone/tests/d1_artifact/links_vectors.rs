// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File links v1 retained vectors (docs/phone/b2-media-links.md): intent tags 14–15 and body tags 11–12 of the media
//! domain, in a file of their own so the earlier vector files keep their bytes.
use super::*;
use nova_phone::app::media::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/links_vectors.json");
fn link(entry:u64,text:&str)->FileLink {FileLink {entry,text:text.into()}}
pub fn links_intents()->Vec<MediaIntent> {
    vec![MediaIntent::Links {target:target()},
        MediaIntent::Open {target:target(),entry:3147,text:"docs/SPEC-OLD.md".into()},
        MediaIntent::Open {target:target(),entry:3149,text:"снимок с пробелом".into()}]
}
fn opened()->FileRef {FileRef {blob:id(33),manifest:Manifest {name:"SPEC-OLD.md".into(),kind:MediaKind::File,size:229_376,sha256:id(34)}}}
pub fn links_bodies()->Vec<MediaBody> {
    vec![MediaBody::Links {links:vec![link(3149,"docs/SPEC-OLD.md"),link(3147,"docs/SPEC-OLD.md"),link(3147,"снимок с пробелом")]},
        MediaBody::Links {links:vec![]},
        MediaBody::Opened {file:opened()}]
}
fn documents()->Vec<Document> {
    let mut out:Vec<_>=links_intents().into_iter().map(|i|Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i))}).collect();
    for body in links_bodies() {out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});}
    out
}
fn find(hay:&[u8],needle:&[u8])->usize {hay.windows(needle.len()).position(|w|w==needle).unwrap()}
fn resign(name:&str,owner:bool,mut bytes:Vec<u8>)->serde_json::Value {
    let n=bytes.len();let signature=raw_sign(owner,&bytes);bytes.extend(signature);
    json!({"name":name,"frame":hex(&bytes),"public":hex(&public(owner).public),"algorithm":2,"preimage_len":n,"crypto_valid":true})
}
#[test]
fn record_links_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let frame=|i:usize|{let f=unhex(positive[i]["frame"].as_str().unwrap());f[..f.len()-64].to_vec()};
    let mut negative=vec![];
    // An Open ends with the entry (eight bytes) and the text (its length in four, then its bytes).
    let open=frame(1);
    let at=find(&open,b"docs/SPEC-OLD.md");let mut b=open.clone();b[at-12..at-4].fill(0);negative.push(resign("open-entry-zero",false,b));
    let mut b=open.clone();b[at+4]=b'\n';negative.push(resign("open-text-control",false,b));
    let mut b=open.clone();b[at..at+16].fill(b' ');negative.push(resign("open-text-blank",false,b));
    let links=frame(3);
    // The first link's entry is 3149, the second's 3147: the same span twice.
    let at=find(&links,&3149u64.to_be_bytes());let mut b=links.clone();b[at..at+8].copy_from_slice(&3147u64.to_be_bytes());
    negative.push(resign("links-duplicate",true,b));
    let at=find(&links,"снимок".as_bytes());let mut b=links.clone();b[at-12..at-4].fill(0);negative.push(resign("links-entry-zero",true,b));
    let at=find(&links,"снимок с".as_bytes())+"снимок".len();let mut b=links.clone();b[at]=b'\t';negative.push(resign("links-text-control",true,b));
    let file=frame(5);
    let at=find(&file,b"SPEC-OLD.md");let mut b=file.clone();b[at]=b'.';negative.push(resign("opened-hidden-name",true,b));
    let at=find(&file,&id(33));let mut b=file.clone();b[at..at+32].fill(0);negative.push(resign("opened-zero-capability",true,b));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,"domain":"media file links v1",
        "contract_base":"2131f942f","positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_links_vectors_decode_verify_and_reject_every_negative() {
    let retained:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    let docs=documents();let positives=retained["positive"].as_array().unwrap();assert_eq!(docs.len(),positives.len());
    for (d,v) in docs.into_iter().zip(positives) {
        let bytes=unhex(v["frame"].as_str().unwrap());let s=decode(&bytes).unwrap();assert_eq!(s.document,d);
        let key=key_of(s.document.payload.role());verify(&s,&key).unwrap();assert_eq!(encode(&s).unwrap(),bytes);
    }
    let negatives=retained["negative"].as_array().unwrap();assert_eq!(negatives.len(),8);
    for v in negatives {let bytes=unhex(v["frame"].as_str().unwrap());assert!(decode(&bytes).is_err(),"{}",v["name"]);}
}
#[test]
fn links_add_tags_and_change_no_earlier_bytes() {
    let purpose=MAGIC.len()+4+32+32*10+16;
    let tag=|i:&MediaIntent|{let d=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i.clone()))};
        let f=encode(&sign(d)).unwrap();assert_eq!((f[purpose],f[purpose+1]),(1,16),"intent, media");f[purpose+2]};
    assert_eq!(links_intents().iter().map(tag).collect::<Vec<_>>(),vec![14,15,15]);
    let earlier=super::media_vectors::media_intents().into_iter().chain(super::placement_vectors::placement_intents())
        .chain(super::capture_vectors::capture_intents());
    assert!(earlier.map(|i|tag(&i)).all(|t|(1..=13).contains(&t)));
    // A result is the proof's id, the result's domain (16, media), then the media body's tag.
    let body=|b:&MediaBody|{let d=Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(b.clone())}};
        let f=encode(&sign(d)).unwrap();let at=f.windows(32).rposition(|w|w==id(15)).unwrap()+32;assert_eq!(f[at],16,"result, media");f[at+1]};
    assert_eq!(links_bodies().iter().map(body).collect::<Vec<_>>(),vec![11,11,12]);
}
#[test]
fn a_links_or_opened_answer_fits_only_its_own_question() {
    let open=Intent::Media(MediaIntent::Open {target:target(),entry:3147,text:"docs/SPEC-OLD.md".into()});
    let links=Intent::Media(MediaIntent::Links {target:target()});
    let answer=|body|sign(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});
    let fits=|body,intent:&Intent|validate_answer(&answer(body),&public(true),&full(),id(15),intent,0).is_ok();
    assert!(fits(MediaBody::Opened {file:opened()},&open));
    assert!(fits(MediaBody::Refused(MediaError::NotFound),&open));
    assert!(fits(MediaBody::Refused(MediaError::TooLarge),&open));
    assert!(!fits(MediaBody::Opened {file:opened()},&links),"a file is no answer to which spans are links");
    assert!(!fits(MediaBody::Captured {kind:SourceKind::Screen,id:0,file:FileRef {manifest:Manifest {kind:MediaKind::Image,..opened().manifest},..opened()}},&open));
    assert!(fits(MediaBody::Links {links:vec![link(1,"a.md")]},&links));
    assert!(!fits(MediaBody::Links {links:vec![]},&open));
    assert!(fits(MediaBody::Refused(MediaError::Storage),&links));
}
#[test]
fn an_open_names_a_span_never_beyond_its_bounds() {
    let fits=|d:Document|{let role=d.payload.role();preimage(&d,role.algorithm(),key_of(role).id()).is_ok()};
    let open=|entry,text:&str|Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(MediaIntent::Open {target:target(),entry,text:text.into()}))};
    assert!(fits(open(1,&"я".repeat(MAX_LINK_TEXT/2))));
    assert!(!fits(open(1,&"x".repeat(MAX_LINK_TEXT+1))),"a span longer than a link may be");
    assert!(!fits(open(1,"a\nb")),"one line");
    let links=|n:u64|Document {context:full(),payload:Payload::Result {proof:id(15),
        body:ResultBody::Media(MediaBody::Links {links:(1..=n).map(|n|link(n,"a.md")).collect()})}};
    assert!(fits(links(MAX_LINKS as u64)));
    assert!(!fits(links(MAX_LINKS as u64+1)));
}
