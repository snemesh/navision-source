// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Placement v1 retained vectors (docs/phone/b2-media-placement.md): intent tags 10–11 and body tags 7–8 of the media
//! domain, in a file of their own so `media_vectors.json` keeps its bytes. What an owner or phone of TestFlight 0.1.0 (3)
//! (contract 65475cb55) makes of these frames is checked by `scripts/check-phone-media-compat` with that codec itself.
use super::*;
use nova_phone::app::media::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/placement_vectors.json");
/// A real 2×1 PNG's bytes: the picture a preview carries.
const PNG:&str="89504e470d0a1a0a0000000d4948445200000002000000010806000000f4227f8a0000000e49444154789c63f8cfc00042ff010ff903fd851199760000000049454e44ae426082";
fn manifest(name:&str,kind:MediaKind)->Manifest {Manifest {name:name.into(),kind,size:4096,sha256:id(20)}}
pub fn placement_intents()->Vec<MediaIntent> {
    vec![MediaIntent::Placed {target:target()},MediaIntent::Preview {target:target(),blob:id(22),edge:256}]
}
pub fn placement_bodies()->Vec<MediaBody> {
    let png=unhex(PNG);let sha256=nova_phone::app::digest(&png);
    vec![MediaBody::Placed {files:vec![
            Placement {entry:41,file:FileRef {blob:id(23),manifest:manifest("screen.png",MediaKind::Image)},message:None},
            Placement {entry:12,file:FileRef {blob:id(22),manifest:manifest("photo.jpg",MediaKind::Image)},message:Some([13;16])}]},
        MediaBody::Placed {files:vec![]},
        MediaBody::Preview {blob:id(22),picture:Some(Picture {width:2,height:1,sha256,png})},
        MediaBody::Preview {blob:id(24),picture:None}]
}
fn documents()->Vec<Document> {
    let mut out:Vec<_>=placement_intents().into_iter().map(|i|Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i))}).collect();
    for body in placement_bodies() {out.push(Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(body)}});}
    out
}
fn find(hay:&[u8],needle:&[u8])->usize {hay.windows(needle.len()).position(|w|w==needle).unwrap()}
fn resign(name:&str,owner:bool,mut bytes:Vec<u8>)->serde_json::Value {
    let n=bytes.len();let signature=raw_sign(owner,&bytes);bytes.extend(signature);
    json!({"name":name,"frame":hex(&bytes),"public":hex(&public(owner).public),"algorithm":2,"preimage_len":n,"crypto_valid":true})
}
#[test]
fn record_placement_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let frame=|i:usize|{let f=unhex(positive[i]["frame"].as_str().unwrap());f[..f.len()-64].to_vec()};
    let mut negative=vec![];
    let preview=frame(1);let n=preview.len();
    for (name,edge) in [("preview-edge-under",PREVIEW_EDGE_MIN-1),("preview-edge-over",PREVIEW_EDGE_MAX+1)] {
        let mut b=preview.clone();b[n-2..].copy_from_slice(&edge.to_be_bytes());negative.push(resign(name,false,b));
    }
    let placed=frame(2);let at=find(&placed,&id(22));let mut b=placed.clone();b[at..at+32].copy_from_slice(&id(23));
    negative.push(resign("placed-duplicate-blob",true,b));
    let at=find(&placed,&[13;16]);let mut b=placed.clone();b[at..at+16].fill(0);negative.push(resign("placed-zero-message",true,b));
    let picture=frame(4);let at=find(&picture,&id(22))+32+1;let mut b=picture.clone();
    b[at..at+2].copy_from_slice(&(PREVIEW_EDGE_MAX+1).to_be_bytes());negative.push(resign("preview-picture-over-edge",true,b));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,"domain":"media placement v1",
        "contract_base":"65475cb559d8a6827d8d340352bd12a7c3cea479","positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_placement_vectors_decode_verify_and_reject_every_negative() {
    let retained:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    let docs=documents();let positives=retained["positive"].as_array().unwrap();assert_eq!(docs.len(),positives.len());
    for (d,v) in docs.into_iter().zip(positives) {
        let bytes=unhex(v["frame"].as_str().unwrap());let s=decode(&bytes).unwrap();assert_eq!(s.document,d);
        let key=key_of(s.document.payload.role());verify(&s,&key).unwrap();assert_eq!(encode(&s).unwrap(),bytes);
    }
    let negatives=retained["negative"].as_array().unwrap();assert_eq!(negatives.len(),5);
    for v in negatives {let bytes=unhex(v["frame"].as_str().unwrap());assert!(decode(&bytes).is_err(),"{}",v["name"]);}
}
#[test]
fn placement_adds_tags_and_changes_no_earlier_bytes() {
    // The tags an earlier codec never knew; every earlier operation keeps its tag (media_vectors.json holds their bytes).
    // The media operation's byte in a frame: after the header and the initial context, the purpose and media tags.
    let purpose=MAGIC.len()+4+32+32*10+16;
    let tag=|i:&MediaIntent|{let d=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i.clone()))};
        let f=encode(&sign(d)).unwrap();assert_eq!((f[purpose],f[purpose+1]),(1,16),"intent, media");f[purpose+2]};
    assert_eq!(placement_intents().iter().map(tag).collect::<Vec<_>>(),vec![10,11]);
    assert!(super::media_vectors::media_intents().iter().map(tag).all(|t|(1..=9).contains(&t)));
    let png=unhex(PNG);
    let (w,h)=(u32::from_be_bytes(png[16..20].try_into().unwrap()),u32::from_be_bytes(png[20..24].try_into().unwrap()));
    assert_eq!((w,h),(2,1),"the vector's picture is the size it says");
}
