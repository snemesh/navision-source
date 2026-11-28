// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! M1 media retained vectors (separate file: the text `vectors.json` stays byte-identical) and codec negatives.
use super::*;
use nova_phone::app::media::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/media_vectors.json");
const NAME:&str="photo.jpg";
fn manifest()->Manifest {Manifest {name:NAME.into(),kind:MediaKind::Image,size:4096,sha256:id(20)}}
pub fn media_intents()->Vec<MediaIntent> {
    let t=target();vec![MediaIntent::Limits {target:t.clone()},MediaIntent::Prepare {target:t.clone(),manifest:manifest()},
        MediaIntent::Append {target:t.clone(),upload:id(21),offset:1024,chunk:vec![0xAB;8]},MediaIntent::Finish {target:t.clone(),upload:id(21)},
        MediaIntent::Cancel {target:t.clone(),upload:id(21)},
        MediaIntent::SayWith {target:t.clone(),message:[13;16],text:"подпись".into(),blobs:vec![id(22),id(23)]},
        MediaIntent::Status {target:t.clone(),message:[13;16]},MediaIntent::Files {target:t.clone()},
        MediaIntent::Download {target:t,blob:id(22),offset:0,length:4096}]
}
fn media_documents()->Vec<Document> {
    let mut out:Vec<_>=media_intents().into_iter().map(|i|Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i))}).collect();
    let upload=upload_id(&binding(),&target(),&manifest()).unwrap();
    for body in [MediaBody::Limits(Limits {max_chunk:MAX_CHUNK as u32,max_blob:50<<20,max_message:200<<20,lifetime:86400}),
        MediaBody::Upload {upload,manifest:manifest(),offset:1024,state:UploadState::Open},
        MediaBody::Upload {upload,manifest:manifest(),offset:4096,state:UploadState::Complete {blob:id(22)}},
        MediaBody::Refused(MediaError::OffsetMismatch {offset:2048}),MediaBody::Status {message:[13;16],status:DeliveryStatus::Absent},
        MediaBody::Files {files:vec![FileRef {blob:id(22),manifest:manifest()}]},
        MediaBody::Chunk {blob:id(22),size:4096,sha256:id(20),offset:0,bytes:vec![0xCD;16]}] {
        out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});
    }
    out.push(Document {context:full(),payload:Payload::Receipt {proof:id(15),delivery:id(16),outcome:Outcome::Accepted}});out
}
fn find(hay:&[u8],needle:&[u8])->usize {hay.windows(needle.len()).position(|w|w==needle).unwrap()}
fn resign(name:&str,mut bytes:Vec<u8>)->serde_json::Value {
    let n=bytes.len();let signature=raw_sign(false,&bytes);bytes.extend(signature);
    json!({"name":name,"frame":hex(&bytes),"public":hex(&public(false).public),"algorithm":2,"preimage_len":n,"crypto_valid":true})
}
#[test]
fn record_media_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=media_documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let frame=|i:usize|{let f=unhex(positive[i]["frame"].as_str().unwrap());f[..f.len()-64].to_vec()};
    let purpose=MAGIC.len()+4+32+32*10+16;let mut negative=vec![];
    let prepare=frame(1);let at=find(&prepare,NAME.as_bytes());
    for (name,value) in [("name-slash","pho/o.jpg"),("name-dotdot-hidden",".hoto.jpg"),("name-NUL","pho\0o.jpg"),("name-backslash","pho\\o.jpg"),
        ("name-control","pho\no.jpg")] {
        let mut b=prepare.clone();b[at..at+NAME.len()].copy_from_slice(value.as_bytes());negative.push(resign(name,b));
    }
    let mut b=prepare.clone();b[at+NAME.len()]=9;negative.push(resign("unknown-kind",b));
    let mut b=prepare.clone();b[at+NAME.len()+1..at+NAME.len()+9].fill(0);negative.push(resign("zero-size",b));
    let mut b=prepare.clone();b[purpose+2]=200;negative.push(resign("unknown-media-operation",b));
    let append=frame(2);let at=find(&append,&[0xAB;8]);
    let mut b=append.clone();b[at-4..at].copy_from_slice(&((MAX_CHUNK+1) as u32).to_be_bytes());negative.push(resign("chunk-over-budget",b));
    let say=frame(5);let at=find(&say,&id(23));let mut b=say.clone();b[at..at+32].copy_from_slice(&id(22));negative.push(resign("duplicate-blob",b));
    let download=frame(8);let n=download.len();let mut b=download.clone();b[n-4..].fill(0);negative.push(resign("zero-length-download",b));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,"domain":"D1 media M1",
        "positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_media_vectors_decode_verify_and_reject_every_negative() {
    let retained:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["production_release"],false);
    let docs=media_documents();let positives=retained["positive"].as_array().unwrap();assert_eq!(docs.len(),positives.len());
    for (d,v) in docs.into_iter().zip(positives) {
        let bytes=unhex(v["frame"].as_str().unwrap());let s=decode(&bytes).unwrap();assert_eq!(s.document,d);
        let key=key_of(s.document.payload.role());verify(&s,&key).unwrap();assert_eq!(encode(&s).unwrap(),bytes);
        for at in (0..bytes.len()).step_by(7) {let mut bad=bytes.clone();bad[at]^=1;assert!(decode(&bad).and_then(|s|verify(&s,&key)).is_err(),"mutation {at}");}
    }
    let negatives=retained["negative"].as_array().unwrap();assert_eq!(negatives.len(),11);
    for v in negatives {let bytes=unhex(v["frame"].as_str().unwrap());assert!(decode(&bytes).is_err(),"{}",v["name"]);}
}
#[test]
fn media_is_a_new_tag_and_shares_the_text_delivery_namespace() {
    // Text documents keep their bytes: the media tag is 16, the reserved H4 tag 7 still refuses.
    let say_with=Intent::Media(media_intents()[5].clone());let text=Intent::Say {target:target(),message:[13;16],text:"подпись".into()};
    assert_eq!(say_with.delivery_key(&binding()).unwrap(),text.delivery_key(&binding()).unwrap(),"one dedup namespace for one message id");
    assert_ne!(say_with.delivery_digest(&binding()).unwrap(),text.delivery_digest(&binding()).unwrap());
    let MediaIntent::SayWith {target:t,message,text,mut blobs}=media_intents()[5].clone() else {unreachable!()};blobs.reverse();
    assert_ne!(Intent::Media(MediaIntent::SayWith {target:t,message,text,blobs}).delivery_digest(&binding()).unwrap(),
        say_with.delivery_digest(&binding()).unwrap(),"the blob list is part of the payload binding");
    for name in ["", ".", "..", "a/b", &"x".repeat(MAX_NAME+1)] {
        let mut m=manifest();m.name=name.into();
        let d=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(MediaIntent::Prepare {target:target(),manifest:m}))};
        assert!(preimage(&d,Algorithm::P256,public(false).id()).is_err(),"{name:?}");
    }
    let empty=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(MediaIntent::SayWith {target:target(),message:[1;16],
        text:String::new(),blobs:vec![]}))};assert!(preimage(&empty,Algorithm::P256,public(false).id()).is_err(),"a media message has files");
    let a=upload_id(&binding(),&target(),&manifest()).unwrap();let mut other=target();other.session+=1;
    assert_ne!(a,upload_id(&binding(),&other,&manifest()).unwrap(),"upload identity is scoped to the target");
}
