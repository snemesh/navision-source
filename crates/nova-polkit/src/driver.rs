// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's own thread: requests from D-Bus, lines from the helper and
//! the user's answers arrive here as [`Input`]s, one at a time; each
//! request runs its [`Flow`] with a [`Transport`] and a [`Prompt`], and its
//! outcome goes back to the D-Bus call that waits for it. The thread
//! sleeps in `recv` when nothing happens.

use crate::{
    actions, asker,
    flow::{Flow, Outcome, Step},
    helper::{self, Conversation, Transport},
    prompt::{Answers, Prompt, View, Words},
    queue::{Queue, Removed},
    request::{self, Request},
    phone, root, Secret,
};
use std::sync::mpsc::{self, Receiver, Sender};

/// Where a request's outcome goes: the D-Bus call awaits it.
pub type Reply = async_channel::Sender<Outcome>;

/// What the agent's thread hears.
#[derive(Debug)]
pub enum Input {
    /// polkit's `BeginAuthentication`.
    Begin(Request, Reply),
    /// polkit's `CancelAuthentication`, by cookie.
    Cancel(String),
    /// Helper run `run` of request `request` said something.
    Helper { request: u64, run: u64, event: helper::Event },
    Answer { request: u64, secret: Secret },
    Dismiss { request: u64 },
    /// polkitd left the bus (restarted, say): its requests are void, so
    /// every one is cancelled and its dialog closes. The agent goes on.
    PolkitGone,
    /// The agent stops: everything still asked is cancelled.
    Stop,
}

/// The channel of the agent's thread.
pub fn channel() -> (Sender<Input>, Receiver<Input>) {
    mpsc::channel()
}

/// A request in the queue.
struct Job {
    id: u64,
    req: Request,
    reply: Reply,
    /// Whose password; chosen when it is shown.
    user: String,
    flow: Option<Flow>,
    conv: Option<Box<dyn Conversation>>,
}

/// Runs requests one after another.
pub struct Driver<P: Prompt, T: Transport> {
    prompt: P,
    transport: T,
    to_self: Sender<Input>,
    queue: Queue<Job>,
    next_id: u64,
}

impl<P: Prompt, T: Transport> Driver<P, T> {
    /// `to_self` is the sending end of the channel [`Self::run`] reads.
    pub fn new(prompt: P, transport: T, to_self: Sender<Input>) -> Self {
        Self { prompt, transport, to_self, queue: Queue::default(), next_id: 1 }
    }

    /// Handles inputs until [`Input::Stop`] or until every sender is gone.
    pub fn run(mut self, inputs: Receiver<Input>) {
        while let Ok(input) = inputs.recv() {
            if !self.handle(input) {
                break;
            }
        }
        self.cancel_all();
    }

    /// One input; false when the agent stops.
    pub fn handle(&mut self, input: Input) -> bool {
        match input {
            Input::Begin(mut req, reply) => {
                root::unpack(&mut req);
                phone::unpack(&mut req);
                let id = self.next_id;
                self.next_id += 1;
                // Keys only: the values (a root command line) may hold secrets.
                let details: Vec<&str> = req.details.keys().map(String::as_str).collect();
                tracing::info!(id, action = %req.action_id, ?details, "authentication asked");
                let key = req.cookie.clone();
                if self.queue.push(key, Job { id, req, reply, user: String::new(), flow: None, conv: None }) {
                    self.show_current();
                }
            }
            Input::Cancel(cookie) => match self.queue.cancel(&cookie) {
                Removed::Current => self.apply(|f| f.cancel()),
                Removed::Waiting(job) => {
                    tracing::info!(id = job.id, "authentication cancelled by polkit while waiting");
                    let _ = job.reply.send_blocking(Outcome::Cancelled);
                }
                Removed::None => {}
            },
            Input::Helper { request, run, event } if self.is_current(request) => self.apply(|f| match event {
                helper::Event::Line(line) => f.line(run, line),
                helper::Event::Gone => f.gone(run),
            }),
            Input::Answer { request, secret } if self.is_current(request) => self.apply(|f| f.answer(secret)),
            Input::Dismiss { request } if self.is_current(request) => self.apply(|f| f.cancel()),
            Input::Helper { .. } | Input::Answer { .. } | Input::Dismiss { .. } => {}
            Input::PolkitGone => {
                tracing::info!(requests = self.queue.waiting() + usize::from(self.queue.current().is_some()), "polkitd left the bus; its requests are cancelled");
                self.cancel_all();
            }
            Input::Stop => return false,
        }
        true
    }

    fn is_current(&self, id: u64) -> bool {
        self.queue.current().is_some_and(|j| j.id == id)
    }

    /// Opens the dialog of the current request and starts its first helper.
    fn show_current(&mut self) {
        let Some(job) = self.queue.current_mut() else { return };
        if let Some(why) = root::refusal(&job.req).or_else(|| phone::refusal(&job.req)) {
            tracing::warn!(id = job.id, details = ?job.req.details.keys().collect::<Vec<_>>(), why, "refused without a dialog");
            let job = self.queue.finish().expect("current");
            let _ = job.reply.send_blocking(Outcome::Failed(why.into()));
            return self.show_current();
        }
        let me = request::my_uid();
        let uid = request::choose(&job.req.identities, me);
        if let Some(uid) = uid.filter(|&uid| uid != me) {
            tracing::info!(id = job.id, uid, "polkit does not take this user's password; asking for another administrator's");
        }
        let user = uid.and_then(request::user_name);
        let Some(user) = user else {
            tracing::warn!(id = job.id, identities = ?job.req.identities, "no user to ask the password of");
            let job = self.queue.finish().expect("current");
            let _ = job.reply.send_blocking(Outcome::Failed("no user identity to authenticate as".into()));
            return self.show_current();
        };
        job.user = user.clone();
        let text = actions::describe(&job.req, asker::of_details(&job.req.details).as_ref());
        let view = View { id: job.id, text, words: Words::admin(&user), user, action_id: job.req.action_id.clone() };
        let answers = Answers::new(job.id, self.to_self.clone());
        let (flow, first) = Flow::begin();
        job.flow = Some(flow);
        self.prompt.open(view, answers);
        self.execute(vec![first]);
    }

    /// Runs `f` on the current request's flow, then what it asked for.
    fn apply(&mut self, f: impl FnOnce(&mut Flow) -> Vec<Step>) {
        let steps = match self.queue.current_mut().and_then(|j| j.flow.as_mut()) {
            Some(flow) => f(flow),
            None => return,
        };
        self.execute(steps);
    }

    fn execute(&mut self, steps: Vec<Step>) {
        let mut todo = std::collections::VecDeque::from(steps);
        while let Some(step) = todo.pop_front() {
            let Some(job) = self.queue.current_mut() else { return };
            match step {
                Step::Start(run) => {
                    if let Some(mut old) = job.conv.take() {
                        old.stop();
                    }
                    let (to, request) = (self.to_self.clone(), job.id);
                    let sink: helper::Sink = Box::new(move |event| drop(to.send(Input::Helper { request, run, event })));
                    match self.transport.start(&job.user, &job.req.cookie, sink) {
                        Ok(conv) => job.conv = Some(conv),
                        Err(err) => {
                            tracing::warn!(%err, "cannot start polkit-agent-helper-1");
                            let flow = job.flow.as_mut().expect("a shown job has a flow");
                            todo.extend(flow.start_failed(&err.to_string()));
                        }
                    }
                }
                Step::Send(secret) => {
                    let sent = job.conv.as_mut().map(|c| c.answer(&secret));
                    drop(secret);
                    if !matches!(sent, Some(Ok(()))) {
                        let flow = job.flow.as_mut().expect("a shown job has a flow");
                        todo.extend(flow.gone(flow.run()));
                    }
                }
                Step::Retry(message) => self.prompt.retry(job.id, &message),
                Step::Say(message) => self.prompt.say(job.id, &message),
                Step::Finish(outcome) => {
                    let mut job = self.queue.finish().expect("current");
                    if let Some(mut conv) = job.conv.take() {
                        conv.stop();
                    }
                    tracing::info!(id = job.id, ?outcome, "authentication over");
                    self.prompt.close(job.id);
                    let _ = job.reply.send_blocking(outcome);
                    self.show_current();
                    return;
                }
            }
        }
    }

    /// Ends every request as cancelled, the shown one first.
    fn cancel_all(&mut self) {
        for mut job in self.queue.drain() {
            if let Some(mut conv) = job.conv.take() {
                conv.stop();
            }
            if job.flow.is_some() {
                self.prompt.close(job.id);
            }
            let _ = job.reply.send_blocking(Outcome::Cancelled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{helper::Line, request::Identity};
    use std::sync::{Arc, Mutex};

    /// What the fakes saw, in order.
    type Log = Arc<Mutex<Vec<String>>>;

    struct FakeHelper {
        log: Log,
        sinks: Arc<Mutex<Vec<helper::Sink>>>,
    }

    struct FakeConv(Log);

    impl Conversation for FakeConv {
        fn answer(&mut self, secret: &Secret) -> std::io::Result<()> {
            self.0.lock().unwrap().push(format!("answer {}", secret.as_str()));
            Ok(())
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().push("stop".into());
        }
    }

    impl Transport for FakeHelper {
        fn start(&mut self, user: &str, cookie: &str, sink: helper::Sink) -> std::io::Result<Box<dyn Conversation>> {
            self.log.lock().unwrap().push(format!("start {user} {cookie}"));
            self.sinks.lock().unwrap().push(sink);
            Ok(Box::new(FakeConv(self.log.clone())))
        }
    }

    struct FakePrompt {
        log: Log,
        answers: Arc<Mutex<Vec<Answers>>>,
    }

    impl Prompt for FakePrompt {
        fn open(&mut self, view: View, answers: Answers) {
            self.log.lock().unwrap().push(format!("open {} {}", view.id, view.action_id));
            self.answers.lock().unwrap().push(answers);
        }
        fn retry(&mut self, id: u64, message: &str) {
            self.log.lock().unwrap().push(format!("retry {id} {message}"));
        }
        fn say(&mut self, id: u64, message: &str) {
            self.log.lock().unwrap().push(format!("say {id} {message}"));
        }
        fn close(&mut self, id: u64) {
            self.log.lock().unwrap().push(format!("close {id}"));
        }
    }

    struct Rig {
        driver: Driver<FakePrompt, FakeHelper>,
        inputs: Receiver<Input>,
        log: Log,
        sinks: Arc<Mutex<Vec<helper::Sink>>>,
        answers: Arc<Mutex<Vec<Answers>>>,
    }

    impl Rig {
        fn new() -> Self {
            let (tx, rx) = channel();
            let log = Log::default();
            let sinks = Arc::default();
            let answers = Arc::default();
            let prompt = FakePrompt { log: log.clone(), answers: Arc::clone(&answers) };
            let helper = FakeHelper { log: log.clone(), sinks: Arc::clone(&sinks) };
            Self { driver: Driver::new(prompt, helper, tx), inputs: rx, log, sinks, answers }
        }

        fn begin(&mut self, cookie: &str) -> async_channel::Receiver<Outcome> {
            let (tx, rx) = async_channel::bounded(1);
            let req = Request {
                action_id: format!("act.{cookie}"),
                cookie: cookie.into(),
                identities: vec![Identity::Group(27), Identity::User(request::my_uid())],
                ..Request::default()
            };
            self.driver.handle(Input::Begin(req, tx));
            rx
        }

        /// The latest helper says `line`; what it causes is handled.
        fn helper_says(&mut self, line: Line) {
            let sinks = self.sinks.lock().unwrap();
            (sinks.last().unwrap())(helper::Event::Line(line));
            drop(sinks);
            self.pump();
        }

        fn type_password(&mut self, pw: &str) {
            let mut s = Secret::new();
            pw.chars().for_each(|c| {
                s.insert(s.len(), c);
            });
            self.answers.lock().unwrap().last().unwrap().submit(s);
            self.pump();
        }

        fn pump(&mut self) {
            while let Ok(input) = self.inputs.try_recv() {
                self.driver.handle(input);
            }
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    fn me() -> String {
        request::user_name(request::my_uid()).unwrap()
    }

    #[test]
    fn a_right_password_allows() {
        let mut r = Rig::new();
        let outcome = r.begin("c1");
        assert_eq!(r.log(), ["open 1 act.c1".to_string(), format!("start {} c1", me())]);
        r.helper_says(Line::Secret("Password: ".into()));
        r.type_password("right");
        assert_eq!(r.log(), ["answer right"]);
        r.helper_says(Line::Success);
        assert_eq!(r.log(), ["stop", "close 1"]);
        assert_eq!(outcome.try_recv(), Ok(Outcome::Allowed));
    }

    #[test]
    fn a_wrong_password_asks_again() {
        let mut r = Rig::new();
        let outcome = r.begin("c1");
        r.helper_says(Line::Secret("Password: ".into()));
        r.type_password("wrong");
        r.log();
        r.helper_says(Line::Failure);
        assert_eq!(r.log(), ["retry 1 Неверный пароль".to_string(), "stop".into(), format!("start {} c1", me())]);
        r.helper_says(Line::Secret("Password: ".into()));
        r.type_password("right");
        r.helper_says(Line::Success);
        assert_eq!(outcome.try_recv(), Ok(Outcome::Allowed));
    }

    #[test]
    fn requests_wait_their_turn_and_polkit_may_cancel_them() {
        let mut r = Rig::new();
        let first = r.begin("c1");
        let second = r.begin("c2");
        let third = r.begin("c3");
        assert_eq!(r.log().iter().filter(|l| l.starts_with("open")).count(), 1, "one dialog at a time");
        r.driver.handle(Input::Cancel("c2".into()));
        assert_eq!(second.try_recv(), Ok(Outcome::Cancelled));
        r.driver.handle(Input::Cancel("c1".into()));
        assert_eq!(first.try_recv(), Ok(Outcome::Cancelled));
        assert_eq!(r.log(), ["stop".to_string(), "close 1".into(), "open 3 act.c3".into(), format!("start {} c3", me())]);
        r.answers.lock().unwrap().last().unwrap().cancel();
        r.pump();
        assert_eq!(third.try_recv(), Ok(Outcome::Cancelled));
    }

    #[test]
    fn answers_for_a_closed_dialog_are_ignored() {
        let mut r = Rig::new();
        let _first = r.begin("c1");
        let stale = r.answers.lock().unwrap()[0].clone();
        r.driver.handle(Input::Cancel("c1".into()));
        let _second = r.begin("c2");
        r.log();
        stale.cancel();
        r.pump();
        assert!(r.log().is_empty(), "request 2 is untouched");
    }

    #[test]
    fn stopping_cancels_everything() {
        let mut r = Rig::new();
        let first = r.begin("c1");
        let second = r.begin("c2");
        r.log();
        r.driver.cancel_all();
        assert_eq!(r.log(), ["stop", "close 1"]);
        assert_eq!((first.try_recv(), second.try_recv()), (Ok(Outcome::Cancelled), Ok(Outcome::Cancelled)));
    }

    #[test]
    fn polkitd_leaving_closes_the_dialog_and_the_agent_goes_on() {
        let mut r = Rig::new();
        let first = r.begin("c1");
        let second = r.begin("c2");
        r.helper_says(Line::Secret("Password: ".into()));
        r.log();
        assert!(r.driver.handle(Input::PolkitGone), "still running");
        assert_eq!(r.log(), ["stop", "close 1"], "the helper stops, the dialog closes");
        assert_eq!((first.try_recv(), second.try_recv()), (Ok(Outcome::Cancelled), Ok(Outcome::Cancelled)));
        let third = r.begin("c3");
        assert_eq!(r.log(), ["open 3 act.c3".to_string(), format!("start {} c3", me())], "the restarted polkitd is served");
        r.helper_says(Line::Secret("Password: ".into()));
        r.type_password("right");
        r.helper_says(Line::Success);
        assert_eq!(third.try_recv(), Ok(Outcome::Allowed));
    }

    #[test]
    fn without_a_user_to_ask_the_request_fails() {
        let mut r = Rig::new();
        let (tx, rx) = async_channel::bounded(1);
        let req = Request { cookie: "c".into(), identities: vec![Identity::Group(0)], ..Request::default() };
        r.driver.handle(Input::Begin(req, tx));
        assert!(matches!(rx.try_recv(), Ok(Outcome::Failed(_))));
        assert!(r.log().is_empty(), "no dialog");
    }

    #[test]
    fn a_root_request_without_its_command_gets_no_dialog() {
        let mut r = Rig::new();
        let (tx, rx) = async_channel::bounded(1);
        let req = Request { action_id: root::ACTION.into(), cookie: "c".into(), identities: vec![Identity::User(request::my_uid())], ..Request::default() };
        r.driver.handle(Input::Begin(req, tx));
        assert_eq!(rx.try_recv(), Ok(Outcome::Failed(root::NO_COMMAND.into())));
        assert!(r.log().is_empty(), "no dialog, no helper");
        let next = r.begin("d");
        r.pump();
        assert!(r.log().iter().any(|l| l.starts_with("open")), "the next request is shown: {:?}", r.log());
        drop(next);
    }
}
