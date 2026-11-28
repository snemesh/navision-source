// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Retained signing vectors plus complete byte mutation/truncation loops and signed semantic negatives.
use super::*;
use serde_json::json;
const FILE:&str=concat!(env!("CARGO_MANIFEST_DIR"),"/tests/d1_artifact/vectors.json");
#[test]
fn record_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_D1_RECORD").as_deref()!=Ok("yes") {return;}
    let positive:Vec<_>=documents().into_iter().enumerate().map(|(i,d)|{
        let s=sign(d);let key=key_of(s.document.payload.role());
        json!({"case":i,"frame":hex(&encode(&s).unwrap()),"public":hex(&key.public),"algorithm":if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2}})
    }).collect();
    let first=unhex(positive[0]["frame"].as_str().unwrap());let offset=MAGIC.len();
    let purpose=offset+4+32+32*10+16;
    let mut negative=vec![];
    for (name,at,value) in [("unknown-profile",offset,255),("unknown-role",offset+2,255),("unknown-algorithm",offset+3,255),
        ("unknown-purpose",purpose,255),("H4-operation",purpose+1,7),("page-zero",purpose+3,0),
        ("optional-tag",first.len()-65,2)] {
        let mut bytes=first[..first.len()-64].to_vec();bytes[at]=value;
        let mut signed=bytes.clone();signed.extend(raw_sign(false,&bytes));
        negative.push(json!({"name":name,"frame":hex(&signed),"public":hex(&public(false).public),"algorithm":2,"preimage_len":bytes.len(),"crypto_valid":true}));
    }
    for name in ["zero-key","zero-binding","trailing","invalid-UTF8","oversize-length"] {
        let source=if name=="invalid-UTF8" || name=="oversize-length" {1}else{0};
        let frame=unhex(positive[source]["frame"].as_str().unwrap());let mut bytes=frame[..frame.len()-64].to_vec();
        match name {
            "zero-key"=>bytes[offset+4..offset+36].fill(0),"zero-binding"=>bytes[offset+36..offset+68].fill(0),
            "trailing"=>bytes.push(0),"invalid-UTF8"=>bytes[purpose+1+1+4]=255,
            _=>bytes[purpose+2..purpose+6].copy_from_slice(&u32::MAX.to_be_bytes()),
        }
        let mut signed=bytes.clone();signed.extend(raw_sign(false,&bytes));
        negative.push(json!({"name":name,"frame":hex(&signed),"public":hex(&public(false).public),"algorithm":2,"preimage_len":bytes.len(),"crypto_valid":true}));
    }
    let mut bytes=first.clone();let n=bytes.len();bytes[n-1]^=1;
    negative.push(json!({"name":"invalid-signature","frame":hex(&bytes),"public":hex(&public(false).public),"algorithm":2,"preimage_len":first.len()-64,"crypto_valid":false}));
    let n=first.len();let mut high=first.clone();let order=unhex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
    let mut borrow=0i16;for i in (0..32).rev() {let v=i16::from(order[i])-i16::from(first[n-32+i])-borrow;
        high[n-32+i]=v.rem_euclid(256) as u8;borrow=i16::from(v<0);}
    negative.push(json!({"name":"high-S","frame":hex(&high),"public":hex(&public(false).public),"algorithm":2,
        "preimage_len":n-64,"crypto_valid":true}));
    fn integer(bytes:&[u8])->Vec<u8> {let mut x=bytes.to_vec();while x.len()>1&&x[0]==0 {x.remove(0);}
        if x[0]&128!=0 {x.insert(0,0);} [vec![2,x.len() as u8],x].concat()}
    let fields=[integer(&first[n-64..n-32]),integer(&first[n-32..])].concat();
    let der=[first[..n-64].to_vec(),vec![0x30,fields.len() as u8],fields].concat();
    negative.push(json!({"name":"DER-signature-in-raw-domain","frame":hex(&der),"public":hex(&public(false).public),"algorithm":2,
        "preimage_len":n-64,"signature_encoding":"DER","crypto_valid":true}));
    for (name,range,fill) in [("zero-r",0..32,[0;32]),("zero-s",32..64,[0;32]),
        ("r-equals-order",0..32,order.clone().try_into().unwrap()),("s-equals-order",32..64,order.clone().try_into().unwrap())] {
        let mut bytes=first.clone();bytes[n-64+range.start..n-64+range.end].copy_from_slice(&fill);
        negative.push(json!({"name":name,"frame":hex(&bytes),"public":hex(&public(false).public),"algorithm":2,
            "preimage_len":n-64,"crypto_valid":false}));
    }
    let mut twice=first[..n-64].to_vec();twice.extend(raw_sign(false,&digest(&first[..n-64])));
    negative.push(json!({"name":"double-hash","frame":hex(&twice),"public":hex(&public(false).public),"algorithm":2,
        "preimage_len":n-64,"crypto_valid":false}));
    std::fs::write(FILE,serde_json::to_string_pretty(&json!({"not_canonical":true,"production_release":false,
        "positive":positive,"negative":negative})).unwrap()+"\n").unwrap();
}
#[test]
fn retained_vectors_every_byte_truncation_and_signature_domains() {
    let retained:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["production_release"],false);
    let docs=documents();let positives=retained["positive"].as_array().unwrap();assert_eq!(docs.len(),positives.len());
    for (index,(d,v)) in docs.into_iter().zip(positives).enumerate() {
        let bytes=unhex(v["frame"].as_str().unwrap());let s=decode(&bytes).unwrap();assert_eq!(s.document,d);
        let key=key_of(s.document.payload.role());
        assert_eq!(v["case"],index);assert_eq!(v["public"],hex(&key.public));
        assert_eq!(v["algorithm"],if algorithm_of(&key)==Algorithm::Ed25519 {1}else{2});verify(&s,&key).unwrap();assert_eq!(encode(&s).unwrap(),bytes);
        let fresh=sign(d);verify(&fresh,&key).unwrap();assert_eq!(fresh.digest().unwrap(),s.digest().unwrap());
        for end in 0..bytes.len() {assert!(decode(&bytes[..end]).is_err(),"truncation {end}");}
        for at in 0..bytes.len() {
            let mut bad=bytes.clone();bad[at]^=1;
            assert!(decode(&bad).and_then(|s|verify(&s,&key)).is_err(),"mutation {at}");
        }
        let mut trailing=bytes.clone();trailing.push(0);assert!(decode(&trailing).is_err());
        let mut wrong=key.clone();wrong.role=if key.role==Role::Owner {Role::Device}else{Role::Owner};assert!(verify(&s,&wrong).is_err());
        let mut other=s.clone();other.key=id(90);assert!(verify(&other,&key).is_err());
        wrong=key.clone();wrong.public[0]^=1;assert!(verify(&s,&wrong).is_err());
    }
    for v in retained["negative"].as_array().unwrap() {
        let bytes=unhex(v["frame"].as_str().unwrap());assert!(decode(&bytes).and_then(|s|verify(&s,&public(false))).is_err(),"{}",v["name"]);
    }
    assert!(decode(&vec![0;MAX_FRAME+65]).is_err());
}
#[test]
fn semantic_negative_matrix_and_target_independent_delivery_namespace() {
    let intents=intents();let say=intents.last().unwrap();let key=say.delivery_key(&binding()).unwrap();let value=say.delivery_digest(&binding()).unwrap();
    for change in 0..5 {
        let mut other=say.clone();let Intent::Say {target,message,text}=&mut other else {unreachable!()};
        match change {0=>target.project="other".into(),1=>target.session+=1,2=>target.incarnation=id(99),3=>text.push('!'),_=>message[0]^=1}
        assert_ne!(value,other.delivery_digest(&binding()).unwrap());if change<4 {assert_eq!(key,other.delivery_key(&binding()).unwrap());}
    }
    for mut d in documents() {
        let owner=!matches!(d.payload,Payload::Intent(_)|Payload::Proof {..});let key=public(owner);
        d.context.binding.epoch=[0;32];assert!(preimage(&d,algorithm_of(&key),key.id()).is_err());
    }
    for limit in [0,129] {
        let mut d=documents()[0].clone();let Payload::Intent(Intent::Overview {page})=&mut d.payload else {unreachable!()};
        page.limit=limit;assert!(preimage(&d,Algorithm::P256,public(false).id()).is_err());
    }
    let mut d=documents()[5].clone();let Payload::Intent(Intent::Say {text,..})=&mut d.payload else {unreachable!()};
    *text="é".into();let a=sign(d.clone()).digest().unwrap();
    let Payload::Intent(Intent::Say {text,..})=&mut d.payload else {unreachable!()};*text="e\u{301}".into();assert_ne!(a,sign(d).digest().unwrap());
}
