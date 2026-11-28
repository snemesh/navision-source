// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Places v1 (docs/phone/b2-media-places.md): intent tags 16–19 and body tags 13–15 of the media domain, in a file of
//! their own so the earlier vector files keep their bytes.
use super::*;
use nova_phone::app::media::*;
fn place(entry:u64,text:&str,kind:PlaceKind)->Place {Place {entry,text:text.into(),kind}}
fn header(name:&str,value:&str)->WebHeader {WebHeader {name:name.into(),value:value.into()}}
fn fetch(method:&str,path:&str,headers:Vec<WebHeader>)->MediaIntent {
    MediaIntent::Fetch {target:target(),entry:5,text:"http://demo-fleet.localhost:58100".into(),method:method.into(),path:path.into(),headers,body:b"{}".to_vec()}
}
fn file()->FileRef {FileRef {blob:id(9),manifest:Manifest {name:"site-answer".into(),kind:MediaKind::File,size:300_000,sha256:id(10)}}}
/// One media intent signed by the device: whether the contract takes it.
fn takes(i:MediaIntent)->bool {let d=Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i))};
    let role=d.payload.role();preimage(&d,role.algorithm(),key_of(role).id()).is_ok()}
fn answer(b:MediaBody)->Document {Document {context:full(),payload:Payload::Result {proof:id(15),body:ResultBody::Media(b)}}}
fn takes_answer(b:MediaBody)->bool {let d=answer(b);let role=d.payload.role();preimage(&d,role.algorithm(),key_of(role).id()).is_ok()}

#[test]
fn places_add_tags_and_round_trip() {
    let below=vec!["frames".to_string(),"1.png".to_string()];
    let intents=vec![MediaIntent::Places {target:target()},
        MediaIntent::Listing {target:target(),entry:4,text:"/home/u/s678".into(),below:below.clone()},
        MediaIntent::OpenBelow {target:target(),entry:4,text:"/home/u/s678".into(),below},
        fetch("POST","/api/login?next=%2F",vec![header("Content-Type","application/json"),header("Cookie","sid=42")])];
    for (n,i) in intents.into_iter().enumerate() {
        let d=sign(Document {context:initial(id(6)),payload:Payload::Intent(Intent::Media(i.clone()))});
        let f=encode(&d).unwrap();
        assert_eq!(decode(&f).unwrap().document,d.document,"intent {n}");
        let at=f.windows(2).position(|w|w==[16,16+n as u8]).is_some();assert!(at,"media domain, tag {}",16+n);
    }
    let places=vec![place(4,"/home/u/s678",PlaceKind::Folder),place(4,"http://localhost:5173",PlaceKind::Site),place(3,"a.md",PlaceKind::File)];
    let bodies=vec![MediaBody::Places {places},
        MediaBody::Listing {items:vec![FolderItem {name:"frames".into(),folder:true,size:0},FolderItem {name:"1.png".into(),folder:false,size:3}]},
        MediaBody::Fetched {status:200,headers:vec![header("Content-Type","text/html")],body:WebBody::Inline(b"<html>".to_vec())},
        MediaBody::Fetched {status:302,headers:vec![header("Location","https://example.org/")],body:WebBody::Stored(file())}];
    for b in bodies { let d=sign(answer(b)); assert_eq!(decode(&encode(&d).unwrap()).unwrap().document,d.document); }
}
#[test]
fn a_place_request_stays_within_its_bounds() {
    assert!(takes(fetch("GET","/",vec![])));
    for m in WEB_METHODS { assert!(takes(fetch(m,"/x",vec![])),"{m}"); }
    assert!(!takes(fetch("CONNECT","/",vec![])),"no tunnel through the computer");
    assert!(!takes(fetch("GET","http://evil/",vec![])),"a path on the named site, never another address");
    assert!(!takes(fetch("GET","/a b",vec![])));
    assert!(!takes(fetch("GET",&format!("/{}","x".repeat(MAX_WEB_PATH)),vec![])));
    assert!(!takes(fetch("GET","/",vec![header("X\nY","1")])));
    assert!(!takes(fetch("GET","/",vec![header("X","a\r\nInjected: 1")])),"no header smuggled in a value");
    assert!(!takes(fetch("GET","/",vec![header("X",&"v".repeat(MAX_WEB_HEADERS))])));
    let listing=|below:Vec<&str>|MediaIntent::Listing {target:target(),entry:4,text:"/s".into(),below:below.into_iter().map(String::from).collect()};
    assert!(takes(listing(vec![])) && takes(listing(vec!["a","b c.png"])));
    for bad in [vec![".."],vec![".git"],vec!["a/b"],vec![""]] { assert!(!takes(listing(bad.clone())),"{bad:?}"); }
    assert!(!takes(listing(vec!["a";MAX_BELOW+1])));
}
#[test]
fn a_place_answer_stays_within_its_bounds_and_fits_only_its_own_question() {
    assert!(!takes_answer(MediaBody::Listing {items:vec![FolderItem {name:"d".into(),folder:true,size:3}]}),"a folder has no size");
    assert!(!takes_answer(MediaBody::Listing {items:vec![FolderItem {name:".env".into(),folder:false,size:3}]}));
    assert!(!takes_answer(MediaBody::Places {places:vec![place(1,"a",PlaceKind::File),place(1,"a",PlaceKind::Folder)]}),"each span once");
    assert!(!takes_answer(MediaBody::Fetched {status:99,headers:vec![],body:WebBody::Inline(vec![])}));
    let fits=|body,intent:MediaIntent|validate_answer(&sign(answer(body)),&public(true),&full(),id(15),&Intent::Media(intent),0).is_ok();
    let fetched=||MediaBody::Fetched {status:200,headers:vec![],body:WebBody::Inline(vec![])};
    assert!(fits(fetched(),fetch("GET","/",vec![])));
    assert!(fits(MediaBody::Refused(MediaError::NotFound),fetch("GET","/",vec![])));
    assert!(!fits(fetched(),MediaIntent::Places {target:target()}));
    assert!(fits(MediaBody::Opened {file:file()},MediaIntent::OpenBelow {target:target(),entry:4,text:"/s".into(),below:vec!["a".into()]}));
    assert!(!fits(MediaBody::Listing {items:vec![]},MediaIntent::OpenBelow {target:target(),entry:4,text:"/s".into(),below:vec![]}));
}
