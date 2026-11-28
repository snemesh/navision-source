// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What fake_agentd is asked for on its command line: its socket, how fast an answer comes in pieces, and which
//! canned scenes the world holds besides the usual ones (each flag is one, named in `main.rs`'s comment).

use super::*;

/// The command line, read.
pub(crate) struct Args {
    pub socket: PathBuf,
    pub piece: Duration,
    dispatcher: bool,
    scene: bool,
    busy: bool,
    forge_dir: Option<String>,
    term: bool,
    repeating: bool,
    links_dir: Option<String>,
    review_dir: Option<String>,
    on_hosts: bool,
    /// The sidebar's marks: their chats also stop later, while a window looks.
    pub marks: bool,
    subs: bool,
    limited: bool,
    queued: bool,
    handing: bool,
    asking: bool,
    questioning: bool,
    rounds: bool,
    shots_dir: Option<String>,
    rhythm_file: Option<String>,
}

impl Args {
    pub(crate) fn parse() -> Args {
        let mut args = std::env::args().skip(1);
        let mut socket: Option<PathBuf> = None;
        let mut piece = Duration::from_millis(120);
        let mut dispatcher = false;
        let mut scene = false;
        let mut busy = false;
        let mut forge_dir: Option<String> = None;
        let mut term = false;
        let mut repeating = false;
        let mut links_dir: Option<String> = None;
        let mut review_dir: Option<String> = None;
        let mut on_hosts = false;
        let mut marks = false;
        let mut subs = false;
        let mut limited = false;
        let mut queued = false;
        let mut handing = false;
        let mut asking = false;
        let mut questioning = false;
        let mut rounds = false;
        let mut shots_dir: Option<String> = None;
        let mut rhythm_file: Option<String> = None;
        while let Some(a) = args.next() {
            match a.as_str() {
                "--dispatcher" => dispatcher = true,
                "--mockup" => scene = true,
                "--work" => busy = true,
                "--forge" => forge_dir = Some(args.next().expect("--forge DIR")),
                "--terminal" => term = true,
                "--repeat" => repeating = true,
                "--links" => links_dir = Some(args.next().expect("--links DIR")),
                "--review" => review_dir = Some(args.next().expect("--review DIR")),
                "--remote" => on_hosts = true,
                "--states" => marks = true,
                "--subtasks" => subs = true,
                "--limit" => limited = true,
                "--queue" => queued = true,
                "--switch" => handing = true,
                "--asks" => asking = true,
                "--question" => questioning = true,
                "--rounds" => rounds = true,
                "--shots" => shots_dir = Some(args.next().expect("--shots DIR")),
                "--rhythm" => rhythm_file = Some(args.next().expect("--rhythm FILE")),
                "--piece-ms" => {
                    piece = Duration::from_millis(
                        args.next()
                            .and_then(|v| v.parse().ok())
                            .expect("--piece-ms N"),
                    )
                }
                path => socket = Some(path.into()),
            }
        }
        let usage = concat!(
            "[--dispatcher] [--mockup] [--work] [--forge DIR] [--terminal] [--repeat] [--links DIR] [--review DIR]",
            " [--remote] [--states] [--queue] [--limit] [--switch] [--subtasks] [--asks] [--shots DIR] [--rhythm FILE]"
        );
        let socket = socket.unwrap_or_else(|| panic!("usage: fake_agentd SOCKET [--piece-ms N] {usage}"));
        Args {
            socket, piece, dispatcher, scene, busy, forge_dir, term, repeating, links_dir, review_dir, on_hosts, marks, subs, limited,
            queued, handing, asking, questioning, rounds, shots_dir, rhythm_file,
        }
    }

    /// The scenes asked for, put in the world.
    pub(crate) fn fill(&self, w: &mut World) {
        if let Some(path) = &self.rhythm_file {
            w.rhythm = rhythm::read(path);
        }
        if self.dispatcher {
            with_dispatcher(w);
        }
        if self.scene {
            mockup::with_mockup(w);
        }
        if self.busy {
            work::with_work(w);
        }
        if let Some(dir) = &self.forge_dir {
            forge::with_forge(w, dir);
        }
        if self.term {
            terminal::with_terminal(w);
        }
        if self.repeating {
            repeat::with_repeat(w);
            repeat::with_events(w);
        }
        if let Some(dir) = &self.links_dir {
            links::with_links(w, dir);
        }
        if let Some(dir) = &self.shots_dir {
            shots::with_shots(w, dir);
        }
        if let Some(dir) = &self.review_dir {
            review::with_review(w, dir);
        }
        if self.on_hosts {
            remote::with_remote(w);
        }
        if self.marks {
            states::with_states(w);
        }
        if self.subs {
            subtasks::with_subtasks(w);
        }
        if self.limited {
            limit::with_limit(w);
        }
        if self.queued {
            queue::with_queue(w);
        }
        if self.handing {
            switch::with_switch(w);
        }
        if self.asking {
            asks::with_asks(w);
        }
        if self.questioning {
            question::with_question(w);
        }
        if self.rounds && self.dispatcher {
            with_rounds(w);
        }
    }
}
