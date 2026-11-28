// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One authenticated test connection; Watch uses the existing journal subscription.
use super::{Door, projection};
use crate::{actor::Msg, server::Client};
use nova_agent::wire::{Message as AgentMessage, Request as AgentRequest};
use nova_phone::{Body, ErrorCode, Message, Operation, Request};
use std::{io::{BufReader, Write}, net::Shutdown, os::unix::net::UnixStream,
    sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}, mpsc}};

static NEXT: AtomicU64 = AtomicU64::new(1 << 63);

fn send(out: &mut UnixStream, permit: Option<&super::authority::Permit>, id: &str, body: Body) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(&Message { request_id: id.into(), body })?;
    bytes.push(b'\n');
    match permit { Some(permit) => permit.write(&bytes), None => out.write_all(&bytes) }
}

fn scope(door: &Door, project: &str, session: u64) -> Result<(), ErrorCode> {
    let (reply, rx) = mpsc::channel();
    door.hub.send(Msg::PhoneCheck { project: project.into(), session, reply }).map_err(|_| ErrorCode::Unavailable)?;
    if rx.recv().map_err(|_| ErrorCode::Unavailable)? { Ok(()) } else { Err(ErrorCode::Forbidden) }
}

pub fn serve(stream: UnixStream, door: Arc<Door>) {
    let Ok(mut out) = stream.try_clone() else { return };
    let Ok(socket) = stream.try_clone() else { return };
    let (tx, rx) = mpsc::sync_channel(crate::server::QUEUE);
    let mut me = Client::new(NEXT.fetch_add(1, Ordering::Relaxed), tx, Some(Arc::new(socket)));
    me.snapshots = true;
    let (mut hello, mut auth) = (false, None::<(String, String)>);
    let mut events = Some(rx);
    let stopped = Arc::new(AtomicBool::new(false));
    let mut watching = false;
    for line in nova_child::read::lines(BufReader::new(stream), nova_agent::wire::MAX_LINE) {
        if watching { break; } // A Watch owns its connection. Any further input cancels it.
        let nova_child::read::Line::Text(line) = line else { break };
        let request = match serde_json::from_str::<Request>(&line) {
            Ok(r) => r,
            Err(_) => { let _ = send(&mut out, me.phone.as_ref(), "", Body::Error { code: ErrorCode::InvalidRequest }); continue; }
        };
        let id = request.request_id;
        let list_questions = matches!(request.operation, Operation::Questions { .. });
        let watch = matches!(request.operation, Operation::Watch { .. });
        let result = (|| -> Result<Body, ErrorCode> {
            match request.operation {
                Operation::Hello { protocol } => {
                    if protocol != nova_phone::VERSION || hello { return Err(ErrorCode::Protocol); }
                    hello = true;
                    return Ok(Body::Welcome { protocol });
                }
                Operation::Auth { device_id, capability } if hello => {
                    if auth.is_some() { return Err(ErrorCode::Protocol); }
                    let device = door.device(&device_id, &capability)?;
                    me.phone = Some(door.authority.register(device, me.id, Arc::new(out.try_clone()
                        .map_err(|_| ErrorCode::Unavailable)?)).map_err(|_| ErrorCode::Unauthorized)?);
                    auth = Some((device_id, capability));
                    return Ok(Body::Authenticated);
                }
                _ => {}
            }
            if !hello { return Err(ErrorCode::Protocol); }
            let (device_id, capability) = auth.as_ref().ok_or(ErrorCode::Unauthorized)?;
            let device = door.device(device_id, capability)?;
            if matches!(request.operation, Operation::Say { .. }) && !me.phone.as_ref().is_some_and(|p| p.say_allowed()) {
                return Err(ErrorCode::Forbidden);
            }
            match request.operation {
                Operation::Overview => {
                    let (reply, rx) = mpsc::channel();
                    door.hub.send(Msg::PhoneOverview { permit: me.phone.clone().ok_or(ErrorCode::Unauthorized)?, reply }).map_err(|_| ErrorCode::Unavailable)?;
                    Ok(Body::Overview { projects: rx.recv().map_err(|_| ErrorCode::Unavailable)? })
                }
                Operation::Tasks { project } | Operation::Questions { project } => {
                    if !device.projects.contains(&project) { return Err(ErrorCode::Forbidden); }
                    let (reply, rx) = mpsc::channel();
                    let request = if list_questions { AgentRequest::Decisions } else { AgentRequest::List };
                    door.hub.send(Msg::PhoneList { permit: me.phone.clone().ok_or(ErrorCode::Unauthorized)?,
                        client: me.clone(), project, request, reply }).map_err(|_| ErrorCode::Unavailable)?;
                    rx.recv().map_err(|_| ErrorCode::Unavailable)?
                }
                Operation::Say { project, session, text, client_msg_id } => {
                    if !device.projects.contains(&project) { return Err(ErrorCode::Forbidden); }
                    scope(&door, &project, session)?;
                    door.say_once(&me, (device_id, capability), &project, session, &text, &client_msg_id)?;
                    Ok(Body::Accepted { project, session, client_msg_id })
                }
                Operation::Entries { project, session, after } | Operation::Watch { project, session, after } => {
                    if !device.projects.contains(&project) { return Err(ErrorCode::Forbidden); }
                    let answer = door.ask(&me, &project, AgentRequest::Attach { id: session, after })?;
                    let AgentMessage::Attached { last_seq, .. } = answer else { return Err(ErrorCode::Unavailable) };
                    if !watch {
                        door.ask(&me, &project, AgentRequest::Detach { id: session })?;
                        let entries = events.as_ref().ok_or(ErrorCode::Unavailable)?.try_iter().inspect(|line| me.consumed(line))
                            .flat_map(|s| s.lines().map(String::from).collect::<Vec<_>>())
                            .filter_map(|s| match serde_json::from_str::<AgentMessage>(&s).ok()? {
                                AgentMessage::Entry { entry, .. } => Some(projection::entry(entry)), _ => None,
                            }).collect();
                        return Ok(Body::Entries { project, session, entries, last_seq });
                    }
                    let rx = events.take().ok_or(ErrorCode::Protocol)?;
                    let mut writer = out.try_clone().map_err(|_| ErrorCode::Unavailable)?;
                    let (door, me, stopped, id) = (door.clone(), me.clone(), stopped.clone(), id.clone());
                    let credentials = (device_id.clone(), capability.clone());
                    let event_project = project.clone();
                    // The acknowledgement is written before the worker can send replay.
                    send(&mut writer, me.phone.as_ref(), &id, Body::Watching { project: project.clone(), session, last_seq })
                        .map_err(|_| ErrorCode::Unavailable)?;
                    std::thread::Builder::new().name("nova-phone-watch".into()).spawn(move || {
                        for lines in rx {
                            me.consumed(&lines);
                            if stopped.load(Ordering::Acquire) { break; }
                            for line in lines.lines() {
                                let allowed = door.device(&credentials.0, &credentials.1)
                                    .is_ok_and(|d| d.projects.contains(&event_project));
                                if !allowed || scope(&door, &event_project, session).is_err() {
                                    let _ = send(&mut writer, me.phone.as_ref(), &id, Body::Error { code: ErrorCode::Unauthorized });
                                    let _ = writer.shutdown(Shutdown::Both);
                                    return;
                                }
                                if let Ok(AgentMessage::Entry { entry, .. }) = serde_json::from_str(line) {
                                    let body = Body::Entry { project: event_project.clone(), session, entry: projection::entry(entry) };
                                    if send(&mut writer, me.phone.as_ref(), &id, body).is_err() {
                                        let _ = writer.shutdown(Shutdown::Both);
                                        return;
                                    }
                                }
                            }
                        }
                        let _ = door.hub.send(Msg::PhoneGone { authority: door.authority.clone(), client: me.id });
                    }).map_err(|_| ErrorCode::Unavailable)?;
                    watching = true;
                    // Already acknowledged; the outer loop must not send a second body.
                    Ok(Body::Watching { project, session, last_seq })
                }
                _ => Err(ErrorCode::Unsupported),
            }
        })();
        if !watching && send(&mut out, me.phone.as_ref(), &id, result.unwrap_or_else(|code| Body::Error { code })).is_err() { break; }
    }
    stopped.store(true, Ordering::Release);
    // Wake a dormant subscriber on cancellation, without a timer or polling.
    me.send(serde_json::to_string(&AgentMessage::Ok).unwrap_or_default());
    let _ = door.hub.send(Msg::PhoneGone { authority: door.authority.clone(), client: me.id });
    let _ = out.shutdown(Shutdown::Both);
}
