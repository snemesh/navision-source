// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Synthetic owner registrations and a socket release gate, only for the explicit test door.
use super::Device;
use std::{collections::{BTreeMap, BTreeSet}, io, net::Shutdown, os::{fd::AsRawFd, unix::net::UnixStream}, sync::{Arc, Mutex}};

#[derive(Default)]
pub struct Authority(
    Mutex<State>,
    #[cfg(test)] Mutex<Option<std::sync::mpsc::Sender<()>>>,
    #[cfg(test)] Mutex<bool>,
    Option<Arc<super::store::Store>>,
    #[cfg(test)] std::sync::atomic::AtomicBool,
);
#[derive(Default)]
struct State {
    revoked: BTreeSet<String>,
    registrations: BTreeMap<String, Device>,
    connections: BTreeMap<u64, (String, Arc<UnixStream>)>,
}
#[derive(Clone)]
pub struct Permit {
    authority: Arc<Authority>,
    device: Device,
    client: u64,
    socket: Arc<UnixStream>,
}
impl Authority {
    pub fn with_store(store: Arc<super::store::Store>) -> io::Result<Self> {
        let (devices, revoked) = store.records()?;
        let registrations = devices.into_iter().map(|d| (d.device_id.clone(), d)).collect();
        Ok(Self(Mutex::new(State { registrations, revoked: revoked.into_iter().collect(), connections: BTreeMap::new() }),
            #[cfg(test)] Mutex::default(), #[cfg(test)] Mutex::default(), Some(store),
            #[cfg(test)] Default::default()))
    }
    fn healthy(&self) -> bool { self.store().is_none_or(|s| s.healthy()) }
    fn store(&self) -> Option<&Arc<super::store::Store>> {
        #[cfg(test)] { self.3.as_ref() }
        #[cfg(not(test))] { self.1.as_ref() }
    }
    pub fn current(&self, device: Device) -> io::Result<Device> {
        match self.store() { Some(store) => store.current(device), None => Ok(device) }
    }
    pub fn persist_revoke(&self, device: &str) -> io::Result<()> {
        let result = self.store().ok_or_else(|| io::Error::other("durable store required"))?.revoke(device);
        if !self.healthy() { self.freeze(); } result
    }
    pub fn persist_reduce(&self, device: &str, projects: Vec<String>, say: bool) -> io::Result<Device> {
        let result = self.store().ok_or_else(|| io::Error::other("durable store required"))?.reduce(device, projects, say);
        if !self.healthy() { self.freeze(); } result
    }
    fn freeze(&self) {
        if let Ok(state) = self.0.lock() { for (_, socket) in state.connections.values() { let _ = socket.shutdown(Shutdown::Both); } }
    }
    pub fn reduced(&self, device: Device) -> io::Result<Vec<u64>> {
        let clients = self.revoke(&device.device_id)?;
        let mut state = self.0.lock().map_err(|_| io::Error::other("authority poisoned"))?;
        state.revoked.remove(&device.device_id); state.registrations.insert(device.device_id.clone(), device);
        Ok(clients)
    }
    /// Test signal: a guarded writer reached kernel WouldBlock and is about to wait in poll.
    #[cfg(test)]
    pub fn on_blocked(&self, signal: std::sync::mpsc::Sender<()>) { *self.1.lock().unwrap() = Some(signal); }
    /// Test only: revoke decides without shutting sockets, so the permit write gate alone must refuse release.
    #[cfg(test)]
    pub fn keep_sockets_open(&self) { self.4.store(true, std::sync::atomic::Ordering::SeqCst); }
    #[cfg(test)]
    pub fn inject_shutdown_failure(&self) { *self.2.lock().unwrap() = true; }
    pub fn register(self: &Arc<Self>, device: Device, client: u64, socket: Arc<UnixStream>) -> io::Result<Permit> {
        let device = if let Some(store) = self.store() {
            match store.enroll(device) { Ok(device) => device, Err(e) => { if !store.healthy() { self.freeze(); } return Err(e); } }
        } else { device };
        let mut state = self.0.lock().map_err(|_| io::Error::other("authority poisoned"))?;
        if !self.healthy() || device.revoked || state.connections.contains_key(&client) || state.revoked.contains(&device.device_id) {
            return Err(io::Error::other("revoked/duplicate registration"));
        }
        if state.registrations.get(&device.device_id).is_some_and(|registered| registered != &device) {
            return Err(io::Error::other("registration changed; use fresh identity"));
        }
        state.registrations.insert(device.device_id.clone(), device.clone());
        state.connections.insert(client, (device.device_id.clone(), socket.clone()));
        Ok(Permit { authority: self.clone(), device, client, socket })
    }
    // Invoked by the Hub actor. Its caller removes subscribers AND deferred Attach waiters before ACK.
    pub fn revoke(&self, device: &str) -> io::Result<Vec<u64>> {
        let mut state = self.0.lock().map_err(|_| io::Error::other("authority poisoned"))?;
        state.revoked.insert(device.into());
        let clients: Vec<_> = state.connections.iter().filter(|(_, (d, _))| d == device).map(|(id, _)| *id).collect();
        let mut failure = None;
        for id in &clients {
            #[cfg(test)]
            if self.4.load(std::sync::atomic::Ordering::SeqCst) { continue; }
            if let Some((_, socket)) = state.connections.get(id) {
                if let Err(error) = socket.shutdown(Shutdown::Both) {
                    if error.kind() != io::ErrorKind::NotConnected { failure = Some(error); }
                }
            }
        }
        #[cfg(test)]
        if std::mem::take(&mut *self.2.lock().unwrap()) { failure = Some(io::Error::other("injected shutdown failure")); }
        // Keep IDs until all shutdowns succeed: retry must still remove deferred Hub clients before ACK.
        if let Some(error) = failure { return Err(error); }
        for id in &clients { state.connections.remove(id); }
        Ok(clients)
    }
    pub fn gone(&self, client: u64) {
        if let Ok(mut state) = self.0.lock() { state.connections.remove(&client); }
    }
}
impl Permit {
    pub fn invalidate(&self) {
        if let Ok(mut state) = self.authority.0.lock() {
            state.connections.remove(&self.client);
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
    pub fn allows(&self, project: Option<&str>) -> bool {
        self.authority.0.lock().is_ok_and(|state| {
            self.authority.healthy() && !state.revoked.contains(&self.device.device_id) && state.connections.contains_key(&self.client)
                && project.is_none_or(|p| self.device.projects.iter().any(|a| a == p))
        })
    }
    pub fn client(&self) -> u64 { self.client }
    pub fn client_is(&self, client: u64) -> bool { self.client == client }
    pub fn say_allowed(&self) -> bool { self.device.allow_say }
    pub fn projects(&self) -> &[String] { &self.device.projects }
    // Never block with authority held: each kernel send is serialized against revoke.
    pub fn write(&self, mut bytes: &[u8]) -> io::Result<()> {
        let socket = &self.socket;
        while !bytes.is_empty() {
            let count = {
                let state = self.authority.0.lock().map_err(|_| io::Error::other("authority poisoned"))?;
                if !self.authority.healthy() || state.revoked.contains(&self.device.device_id) || !state.connections.contains_key(&self.client) {
                    return Err(io::Error::other("revoked release"));
                }
                // SAFETY: valid borrowed slice and live socket; flags affect only this syscall.
                let n = unsafe { libc::send(socket.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
                if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
            };
            match count {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    #[cfg(test)]
                    if let Some(signal) = self.authority.1.lock().unwrap().take() { let _ = signal.send(()); }
                    let mut fd = libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
                    // SAFETY: one initialized pollfd. Shutdown wakes poll; no idle registry polling.
                    if unsafe { libc::poll(&mut fd, 1, -1) } < 0 {
                        let e = io::Error::last_os_error();
                        if e.kind() != io::ErrorKind::Interrupted { return Err(e); }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "authority_tests.rs"]
mod tests;
