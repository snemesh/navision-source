// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Revision 2 `Targets` read (tag 17): retained vectors in their own file (`vectors.json` and `media_vectors.json`
//! stay byte-identical), codec negatives and the answer binding.
use super::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/targets_vectors.json");
fn intent()->Intent {Intent::Targets {project:target().project}}
fn addressed()->Vec<Addressed> {
    let mut dispatcher=target();dispatcher.session=3;dispatcher.incarnation=id(24);
    vec![Addressed {target:dispatcher,dispatcher:true},Addressed {target:target(),dispatcher:false}]
}
fn result(targets:Vec<Addressed>)->Document {
    Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Targets {project:target().project,targets}}}
}
fn targets_documents()->Vec<Document> {
    vec![Document {context:initial(id(6)),payload:Payload::Intent(intent())},result(addressed()),result(vec![])]
}
fn find(hay:&[u8],needle:&[u8],nth:usize)->usize {
    hay.windows(needle.len()).enumerate().filter(|(_,w)|*w==needle).nth(nth).unwrap().0
}
fn resign(name:&str,owner:bool,mut bytes:Vec<u8>)->serde_json::Value {
    let n=bytes.len();let signature=raw_sign(owner,&bytes);bytes.extend(signature);
    json!({"name":name,"frame":hex(&bytes),"public":hex(&public(owner).public),"algorithm":if owner {1}else{2},"preimage_len":n,"crypto_valid":true})
}
#[test]
fn record_targets_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD_TARGETS").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=targets_documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let frame=|i:usize|{let f=unhex(positive[i]["frame"].as_str().unwrap());f[..f.len()-64].to_vec()};
    let project=target().project;let name=project.as_bytes();let mut negative=vec![];
    // Intent: the project name is the last field.
    let asked=frame(0);let at=find(&asked,name,0);
    let mut b=asked.clone();b[at]=b'\n';negative.push(resign("intent-project-control",false,b));
    let mut b=asked.clone();b[at-4..at].fill(0);b.truncate(at);negative.push(resign("intent-project-empty",false,b));
    // Result: occurrence 0 of the name is the answer's project, 1 the dispatcher's target, 2 the task's target.
    let answer=frame(1);let second=find(&answer,name,2);let session=second+name.len();
    let mut b=answer.clone();b[session..session+8].copy_from_slice(&3u64.to_be_bytes());negative.push(resign("duplicate-session",true,b));
    let mut b=answer.clone();b[session..session+8].copy_from_slice(&2u64.to_be_bytes());negative.push(resign("unordered-sessions",true,b));
    let mut b=answer.clone();b[session..session+8].fill(0);negative.push(resign("zero-session",true,b));
    let mut b=answer.clone();b[second+name.len()-1]=b'X';negative.push(resign("target-of-another-project",true,b));
    let mut b=answer.clone();b[session+8..session+40].fill(0);negative.push(resign("zero-incarnation",true,b));
    let mut b=answer.clone();let n=b.len();b[n-1]=2;negative.push(resign("noncanonical-dispatcher-flag",true,b));
    let mut b=answer.clone();let count=find(&answer,name,1)-4-2;b[count..count+2].copy_from_slice(&129u16.to_be_bytes());
    negative.push(resign("collection-over-budget",true,b));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,"domain":"D1 Targets (revision 2)",
        "positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_targets_vectors_decode_verify_and_reject_every_negative() {
    let retained:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["production_release"],false);
    let docs=targets_documents();let positives=retained["positive"].as_array().unwrap();assert_eq!(docs.len(),positives.len());
    for (d,v) in docs.into_iter().zip(positives) {
        let bytes=unhex(v["frame"].as_str().unwrap());let s=decode(&bytes).unwrap();assert_eq!(s.document,d);
        let key=key_of(s.document.payload.role());verify(&s,&key).unwrap();assert_eq!(encode(&s).unwrap(),bytes);
        for end in 0..bytes.len() {assert!(decode(&bytes[..end]).is_err(),"truncation {end}");}
        for at in 0..bytes.len() {let mut bad=bytes.clone();bad[at]^=1;assert!(decode(&bad).and_then(|s|verify(&s,&key)).is_err(),"mutation {at}");}
    }
    let negatives=retained["negative"].as_array().unwrap();assert_eq!(negatives.len(),9);
    for v in negatives {let bytes=unhex(v["frame"].as_str().unwrap());assert!(decode(&bytes).is_err(),"{}",v["name"]);}
}
#[test]
fn targets_is_a_new_tag_and_its_answer_is_bound_to_the_asked_project() {
    // Text and media documents keep their bytes: Targets is tag 17 on both sides.
    let purpose=MAGIC.len()+4+32+32*10+16;
    for (n,d) in targets_documents().into_iter().take(2).enumerate() {
        let bytes=encode(&sign(d)).unwrap();assert_eq!((bytes[purpose],bytes[purpose+1+n*32]),([1,4][n],17),"document {n}");
    }
    let proof=id(15);let answer=sign(result(addressed()));
    validate_answer(&answer,&public(true),&full(),proof,&intent(),0).unwrap();
    let other=Intent::Targets {project:"other-project".into()};
    assert!(validate_answer(&answer,&public(true),&full(),proof,&other,0).is_err(),"an answer about another project");
    assert!(validate_answer(&answer,&public(true),&full(),proof,&Intent::Tasks {project:target().project,page:page()},0).is_err());
    let tasks=sign(documents()[9].clone());
    assert!(validate_answer(&tasks,&public(true),&full(),proof,&intent(),0).is_err(),"a Tasks answer to Targets");
    // A signed owner error stays a valid answer (no signed-denial semantics is added here).
    let refused=sign(Document {context:full(),payload:Payload::Result {proof,body:ResultBody::Error(nova_phone::ErrorCode::Forbidden)}});
    validate_answer(&refused,&public(true),&full(),proof,&intent(),0).unwrap();
    assert!(intent().selection().is_err()&&intent().target().is_none()&&intent().message().is_none(),"not paged, no target, no delivery");
    assert_eq!(intent().scope(),Scope::Project(target().project));
}
