// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Capture v1 retained vectors (docs/phone/b2-media-capture.md): intent tags 12–13, body tags 9–10 and error tags 8–9
//! of the media domain, in a file of their own so `media_vectors.json` and `placement_vectors.json` keep their bytes.
use super::*;
use nova_phone::app::media::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/capture_vectors.json");
fn source(kind:SourceKind,n:u64,title:&str,app:&str,active:bool)->CaptureSource {
    CaptureSource {kind,id:n,title:title.into(),app:app.into(),active}
}
pub fn capture_intents()->Vec<MediaIntent> {
    vec![MediaIntent::Sources {target:target()},
        MediaIntent::Capture {target:target(),kind:SourceKind::Screen,id:0},
        MediaIntent::Capture {target:target(),kind:SourceKind::Window,id:0xA1A1_A1A1_A1A1_A1A1},
        MediaIntent::Capture {target:target(),kind:SourceKind::Desk,id:0}]
}
pub fn capture_bodies()->Vec<MediaBody> {
    let shot=FileRef {blob:id(31),manifest:Manifest {name:"terminal.png".into(),kind:MediaKind::Image,size:4096,sha256:id(32)}};
    vec![MediaBody::Sources {sources:vec![
            source(SourceKind::Screen,0,"screen-title","screen-app",false),
            source(SourceKind::Desk,0,"Стол агента","",false),
            source(SourceKind::Window,0xA1A1_A1A1_A1A1_A1A1,"cargo test — Терминал","nova-term",true),
            source(SourceKind::Window,0xB2B2_B2B2_B2B2_B2B2,"Файлы","nova-files",false)]},
        MediaBody::Sources {sources:vec![]},
        MediaBody::Captured {kind:SourceKind::Window,id:0xA1A1_A1A1_A1A1_A1A1,file:shot},
        MediaBody::Refused(MediaError::Locked),
        MediaBody::Refused(MediaError::Unavailable)]
}
fn documents()->Vec<Document> {
    let mut out:Vec<_>=capture_intents().into_iter().map(|i|Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i))}).collect();
    for body in capture_bodies() {out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});}
    out
}
fn find(hay:&[u8],needle:&[u8])->usize {hay.windows(needle.len()).position(|w|w==needle).unwrap()}
fn resign(name:&str,owner:bool,mut bytes:Vec<u8>)->serde_json::Value {
    let n=bytes.len();let signature=raw_sign(owner,&bytes);bytes.extend(signature);
    json!({"name":name,"frame":hex(&bytes),"public":hex(&public(owner).public),"algorithm":2,"preimage_len":n,"crypto_valid":true})
}
#[test]
fn record_capture_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let frame=|i:usize|{let f=unhex(positive[i]["frame"].as_str().unwrap());f[..f.len()-64].to_vec()};
    let mut negative=vec![];
    // An intent ends with the source's kind (one byte) and its number (eight).
    let mut b=frame(1);let n=b.len();b[n-1]=1;negative.push(resign("capture-screen-numbered",false,b));
    let mut b=frame(2);let n=b.len();b[n-8..].fill(0);negative.push(resign("capture-window-unnumbered",false,b));
    let mut b=frame(3);let n=b.len();b[n-9]=4;negative.push(resign("capture-unknown-kind",false,b));
    let sources=frame(4);
    let at=find(&sources,&[0xB2;8]);let mut b=sources.clone();b[at..at+8].fill(0xA1);negative.push(resign("sources-duplicate-window",true,b));
    let at=find(&sources,b"screen-app")+10;let mut b=sources.clone();b[at]=1;negative.push(resign("sources-active-screen",true,b));
    let at=find(&sources,b"screen-title")+3;let mut b=sources.clone();b[at]=b'\n';negative.push(resign("sources-title-control",true,b));
    let captured=frame(6);
    let at=find(&captured,b"terminal.png")+12;let mut b=captured.clone();b[at]=4;negative.push(resign("captured-not-a-picture",true,b));
    let at=find(&captured,&[0xA1;8]);let mut b=captured.clone();b[at..at+8].fill(0);negative.push(resign("captured-window-unnumbered",true,b));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,"domain":"media capture v1",
        "contract_base":"a1ae5a4ef","positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_capture_vectors_decode_verify_and_reject_every_negative() {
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
fn capture_adds_tags_and_changes_no_earlier_bytes() {
    // As placement did: the tags an earlier codec never knew; every earlier operation keeps its tag.
    let purpose=MAGIC.len()+4+32+32*10+16;
    let tag=|i:&MediaIntent|{let d=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i.clone()))};
        let f=encode(&sign(d)).unwrap();assert_eq!((f[purpose],f[purpose+1]),(1,16),"intent, media");f[purpose+2]};
    assert_eq!(capture_intents().iter().map(tag).collect::<Vec<_>>(),vec![12,13,13,13]);
    assert!(super::media_vectors::media_intents().iter().chain(&super::placement_vectors::placement_intents()).map(tag).all(|t|(1..=11).contains(&t)));
}
#[test]
fn an_answer_is_bound_to_the_source_that_was_asked() {
    let asked=Intent::Media(MediaIntent::Capture {target:target(),kind:SourceKind::Window,id:7});
    let file=FileRef {blob:id(31),manifest:Manifest {name:"w.png".into(),kind:MediaKind::Image,size:1,sha256:id(32)}};
    let answer=|body|sign(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});
    let fits=|body,intent:&Intent|validate_answer(&answer(body),&public(true),&full(),id(15),intent,0).is_ok();
    let taken=|kind,n|MediaBody::Captured {kind,id:n,file:file.clone()};
    assert!(fits(taken(SourceKind::Window,7),&asked));
    assert!(!fits(taken(SourceKind::Window,8),&asked),"another window's picture");
    assert!(!fits(taken(SourceKind::Screen,0),&asked),"the whole screen instead of the window");
    assert!(!fits(MediaBody::Sources {sources:vec![]},&asked));
    assert!(fits(MediaBody::Refused(MediaError::Locked),&asked));
    assert!(fits(MediaBody::Sources {sources:vec![]},&Intent::Media(MediaIntent::Sources {target:target()})));
}
