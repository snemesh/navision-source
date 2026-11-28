// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_keep::typing::SPEEDS;

const NORMAL: Typing = SPEEDS[1];

/// Run the pacer from `t0` until nothing waits: what came out when.
fn run(p: &mut Pacer, t0: Instant) -> Vec<(Duration, Vec<u8>)> {
    let mut shown = Vec::new();
    let mut guard = 0;
    while let Some(at) = p.due() {
        let mut out = Vec::new();
        p.beat(at, &mut out);
        shown.push((at - t0, out));
        guard += 1;
        assert!(guard < 100_000, "beats for ever");
    }
    shown
}

fn letters(b: &[u8]) -> usize {
    String::from_utf8_lossy(b).chars().filter(|c| !c.is_control()).count()
}

#[test]
fn off_passes_everything_on_at_once() {
    let mut p = Pacer::new(None);
    let mut out = Vec::new();
    p.push(b"hello\r\n", Instant::now(), &mut out);
    assert_eq!(out, b"hello\r\n");
    assert_eq!(p.due(), None);
}

#[test]
fn a_line_is_typed_a_letter_at_a_time_at_the_speed() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    let line = b"total 96 drwxr-xr-x  12 developer\r\n";
    p.push(line, t0, &mut out);
    assert_eq!(out, b"t", "the first letter at once");
    let shown = run(&mut p, t0);
    let all: Vec<u8> = out.iter().chain(shown.iter().flat_map(|s| s.1.iter())).copied().collect();
    assert_eq!(all, line, "every byte, in order");
    assert!(shown.iter().all(|(_, b)| letters(b) <= 2), "a letter or two a beat: {shown:?}");
    let took = shown.last().unwrap().0.as_secs_f64();
    let expected = (letters(line) - 1) as f64 / NORMAL.cps;
    assert!((took - expected).abs() < 0.02, "{took} s for {} letters at {} a second", letters(line), NORMAL.cps);
    assert!(shown.last().unwrap().1.ends_with(b"r\r\n"), "the newline goes with the last letter");
}

#[test]
fn long_output_is_typed_faster_and_never_later_than_the_lag() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    let text = "строка вывода программы, довольно длинная\r\n".repeat(150);
    p.push(text.as_bytes(), t0, &mut out);
    assert!(text.len() < FLOOD);
    let shown = run(&mut p, t0);
    let end = shown.last().unwrap().0;
    assert!(end <= NORMAL.lag + TICK, "all shown by the lag: {end:?}");
    assert!(end >= NORMAL.lag - Duration::from_millis(100), "but typed, not dumped: {end:?}");
    let beats = shown.len() as f64;
    assert!(beats <= NORMAL.lag.as_secs_f64() / TICK.as_secs_f64() + 2.0, "no more often than a frame: {beats}");
}

#[test]
fn a_flood_goes_at_once() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    let flood = "   Compiling nova-comp v0.1.0\r\n".repeat(1000);
    p.push(flood.as_bytes(), t0, &mut out);
    assert_eq!(out, flood.as_bytes());
    assert_eq!(p.due(), None, "nothing left to beat for");
}

#[test]
fn drawing_the_screen_goes_at_once_and_takes_what_waits_with_it() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"typing this", t0, &mut out);
    assert_eq!(out, b"t");
    p.push(b"\x1b[2K\x1b[1Aredraw", t0 + Duration::from_millis(5), &mut out);
    assert_eq!(out, b"typing this\x1b[2K\x1b[1Aredraw", "in order, nothing held back");
    assert_eq!(p.due(), None);
    // The rest of a redraw, read apart from its start, goes at once too.
    let mut out = Vec::new();
    p.push(b" more text of the frame", t0 + Duration::from_millis(40), &mut out);
    assert_eq!(out, b" more text of the frame");
    // Later text is typed again.
    let mut out = Vec::new();
    p.push(b"hello", t0 + Duration::from_millis(400), &mut out);
    assert_eq!(out, b"h");
}

#[test]
fn full_screen_programs_are_never_typed() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"\x1b[?1049h", t0, &mut out);
    let later = t0 + Duration::from_secs(5);
    p.push(b"plain text in vim, long after", later, &mut out);
    assert!(out.ends_with(b"plain text in vim, long after"));
    p.push(b"\x1b[?1049l", later, &mut out);
    let mut out = Vec::new();
    p.push(b"$ back", later + Duration::from_secs(1), &mut out);
    assert_eq!(out, b"$", "the shell's own text is typed again");
}

#[test]
fn colours_titles_and_mode_switches_ride_along_and_are_not_drawing() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    // What bash says before a command's output, and a coloured prompt.
    p.push(b"\x1b[?2004l\r\x1b]0;ls\x07\x1b[32mok\x1b[0m\r\n", t0, &mut out);
    assert_eq!(out, b"\x1b[?2004l\r\x1b]0;ls\x07\x1b[32mo", "up to the first letter");
    let shown = run(&mut p, t0);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1, b"k\x1b[0m\r\n");
}

#[test]
fn a_letter_cut_between_two_reads_is_whole_on_screen() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let text = "жёлтый".as_bytes();
    let (a, b) = text.split_at(3);
    let mut out = Vec::new();
    p.push(a, t0, &mut out);
    p.push(b, t0 + Duration::from_millis(1), &mut out);
    for (_, bytes) in run(&mut p, t0) {
        out.extend(bytes);
    }
    assert_eq!(out, text);
    assert_eq!(p.due(), None);
}

#[test]
fn turned_off_while_typing_shows_the_rest() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(SPEEDS[0]));
    let mut out = Vec::new();
    p.push(b"slowly typed", t0, &mut out);
    p.set(None, &mut out);
    assert_eq!(out, b"slowly typed");
    assert_eq!(p.due(), None);
}

#[test]
fn output_while_typing_queues_behind_and_keeps_its_own_lag() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(SPEEDS[0]));
    let mut out = Vec::new();
    p.push(b"first line of it\r\n", t0, &mut out);
    let mid = t0 + Duration::from_millis(100);
    let mut beat = Vec::new();
    p.beat(mid, &mut beat);
    out.extend(beat);
    p.push(b"second\r\n", mid, &mut out);
    let shown = run(&mut p, t0);
    for (_, b) in &shown {
        out.extend(b);
    }
    assert_eq!(out, b"first line of it\r\nsecond\r\n");
    assert!(shown.last().unwrap().0 <= Duration::from_millis(100) + SPEEDS[0].lag + TICK);
}

#[test]
fn the_shell_redrawing_its_line_on_enter_does_not_stop_the_typing() {
    // bash with Enter bound to a command (session/bashrc): readline erases
    // the line, writes it again, and the command's output follows at once.
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"\r\x1b[K\r\x1b[A\x1b[K\r", t0, &mut out);
    assert_eq!(out, b"\r\x1b[K\r\x1b[A\x1b[K\r", "the erasing goes at once");
    let mut out = Vec::new();
    let t1 = t0 + Duration::from_millis(3);
    p.push(b"user@nova:~$ echo hello\r\n\x1b[?2004l\rhello\r\n", t1, &mut out);
    assert_eq!(out, b"user@nova:~$ echo hello\r\n\x1b[?2004l\rh", "the line written again at once, its output typed");
    let shown = run(&mut p, t1);
    assert_eq!(shown.len(), 4, "e, l, l, o: {shown:?}");
    // Both in one read.
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"\r\x1b[K$ ls\r\nfile", t0, &mut out);
    assert_eq!(out, b"\r\x1b[K$ ls\r\nf");
}

#[test]
fn a_progress_bar_redrawn_in_place_goes_at_once() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"\r[==   ] 2/5\x1b[K", t0, &mut out);
    assert_eq!(out, b"\r[==   ] 2/5\x1b[K", "a step ends erasing the line: it goes at once");
    let mut out = Vec::new();
    p.push(b"\r[===  ] 3/5\x1b[K", t0 + Duration::from_millis(50), &mut out);
    assert_eq!(out, b"\r[===  ] 3/5\x1b[K", "and the next");
    assert_eq!(p.due(), None);
    // An erase long before is forgotten: later text is typed.
    let mut out = Vec::new();
    p.push(b"done", t0 + Duration::from_secs(1), &mut out);
    assert_eq!(out, b"d");
}

#[test]
fn the_prompt_is_shown_whole_once_the_output_before_it_is_typed() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    let prompt = "\x1b]133;D;0\x07\x1b]133;A\x07~/projects ❯ \x1b]133;B\x07";
    p.push(format!("hello\r\n{prompt}").as_bytes(), t0, &mut out);
    assert_eq!(out, b"h");
    let shown = run(&mut p, t0);
    assert_eq!(shown.len(), 4, "e, l, l, o — and the prompt with the last: {shown:?}");
    assert_eq!(shown[3].1, format!("o\r\n{prompt}").as_bytes());
    // A prompt that comes alone goes at once; what is typed after it is echoed.
    let mut out = Vec::new();
    let later = t0 + Duration::from_secs(2);
    p.push(prompt.as_bytes(), later, &mut out);
    assert_eq!(out, prompt.as_bytes());
    assert_eq!(p.due(), None);
    let mut out = Vec::new();
    p.push(b"l", later + Duration::from_millis(300), &mut out);
    assert_eq!(out, b"l");
}

#[test]
fn a_prompt_read_in_two_parts_is_still_whole() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"ok\r\n\x1b]133;A\x07~/pro", t0, &mut out);
    p.push(b"jects \x1b]133;B\x07", t0 + Duration::from_millis(1), &mut out);
    let shown = run(&mut p, t0);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].1, b"k\r\n\x1b]133;A\x07~/projects \x1b]133;B\x07");
}

#[test]
fn a_progress_bar_of_carriage_returns_alone_goes_at_once_after_its_first_step() {
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"\x1b[?2004l\r 10% [=>   ]", t0, &mut out);
    assert_eq!(out, b"\x1b[?2004l\r ", "a carriage return at the start of a line is no bar: typed");
    let mut out = Vec::new();
    p.push(b"\r 20% [==>  ]", t0 + Duration::from_millis(200), &mut out);
    assert!(out.ends_with(b"\r 20% [==>  ]"), "written over: at once, with what waited: {out:?}");
    assert_eq!(p.due(), None);
    let mut out = Vec::new();
    p.push(b"\r100% [=====]\r\nsaved\r\n", t0 + Duration::from_millis(400), &mut out);
    assert_eq!(out, b"\r100% [=====]\r\ns", "the last step at once, the text after it typed");
    // Lines ending \r\n are no bars.
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    p.push(b"one\r\ntwo\r\n", t0, &mut out);
    assert_eq!(out, b"o");
}

#[test]
fn the_prompt_written_twice_is_no_progress_bar() {
    // After a command, readline writes the prompt again after a carriage
    // return (Enter bound to a command in session/bashrc); the output
    // before it is still typed.
    let t0 = Instant::now();
    let mut p = Pacer::new(Some(NORMAL));
    let mut out = Vec::new();
    let prompt = "\x1b]133;A\x07\x1b[38;2;142;162;255m~\x1b[0m ❯ \x1b]133;B\x07";
    p.push(format!("\x1b]133;C\x07hello world\r\n\x1b]133;D;0\x07{prompt}\r{prompt}").as_bytes(), t0, &mut out);
    assert_eq!(out, b"\x1b]133;C\x07h", "{:?}", String::from_utf8_lossy(&out));
    let shown = run(&mut p, t0);
    assert!(shown.len() >= 8, "typed to its end, not dumped: {shown:?}");
    assert!(shown.last().unwrap().1.ends_with(format!("\r{prompt}").as_bytes()));
}
