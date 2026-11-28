// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Mends the agent's messages that older versions journaled torn: one
//! message as two `Text` entries with the same id around what the service
//! put into the turn.
//!
//! Until 14.11 (ec30a805, a94653d7, 41999f84) the user's words said into a
//! running turn, the words the voice cut off, a quick phrase, a checkpoint
//! or a limit's reading closed the text being streamed, and the message
//! went on as a new entry behind them: «…включены в работа» · unheard ·
//! user · 2 checkpoints · «ющей службе…». Such lines stay on disk. Read
//! back, the later piece joins the first entry and its own entry is left
//! out — what the journal holds now for such a turn ([`super::entries`]
//! keeps those items until the text ends).
//!
//! Nothing is rewritten on disk, and no seq changes: the entries between
//! keep theirs, so a checkpoint, «Вернуть сюда», a reaction or a client's
//! «after» still name the same entry. The seq left out is a gap; readers
//! only compare seqs, none counts on them being consecutive.

use super::entries::rides_text;
use nova_agent::{
    wire::{Entry, Item},
    Event,
};

/// Join every later piece of a torn message to its first entry, leaving
/// the piece's own entry out. `live`: the seq of the entry still being
/// streamed, which stays as it is — its pieces go on under that seq.
pub(super) fn mend(entries: &mut Vec<Entry>, live: Option<u64>) {
    // Where the message that may still go on is, in what is kept so far.
    let mut head: Option<usize> = None;
    let mut kept = 0;
    for i in 0..entries.len() {
        let more = head.filter(|_| live != Some(entries[i].seq)).and_then(|h| {
            let (id, piece) = message(&entries[i].item)?;
            (message(&entries[h].item)?.0 == id).then(|| piece.to_string())
        });
        if let (Some(h), Some(more)) = (head, more) {
            entries[h].item.extend(&more);
            continue;
        }
        if message(&entries[i].item).is_some() {
            head = Some(kept);
        } else if !rides_text(&entries[i].item) {
            // The agent's own step (a tool, the end of the turn) ends it.
            head = None;
        }
        entries.swap(kept, i);
        kept += 1;
    }
    entries.truncate(kept);
}

/// The id and text of a piece of the agent's message.
fn message(item: &Item) -> Option<(&str, &str)> {
    match item {
        Item::Agent { event: Event::Text { id, delta } } => Some((id, delta)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{tests::scratch, Store};

    const MSG: &str = "msg_demo0048";

    /// Session 195, seq 10389–10396, as its journal holds them (14.11).
    fn torn() -> String {
        let text = |seq: u64, id: &str, delta: &str| {
            format!(r#"{{"seq":{seq},"at":{seq},"item":{{"type":"agent","event":{{"type":"text","data":{{"id":"{id}","delta":"{delta}"}}}}}}}}"#)
        };
        let checkpoint = |seq: u64| {
            let id = "git:27ee3dae7e80e0be113e2f89d0cc8da1ba3f1892";
            format!(r#"{{"seq":{seq},"at":{seq},"item":{{"type":"agent","event":{{"type":"checkpoint","data":{{"id":"{id}"}}}}}}}}"#)
        };
        [
            r#"{"seq":10389,"at":10389,"item":{"type":"agent","event":{"type":"tool_finished","data":{"id":"exec-e66a93b1","ok":true,"output":"A round comes."}}}}"#.to_string(),
            text(10390, MSG, "Оба исправления уже включены в работа"),
            r#"{"seq":10391,"at":10391,"item":{"type":"unheard","text":"Оба исправления уже включены в работа","noted":true}}"#.to_string(),
            r#"{"seq":10392,"at":10392,"item":{"type":"user","text":"Ну вот сейчас мы с тобой общаемся и проверим как раз."}}"#.to_string(),
            checkpoint(10393),
            checkpoint(10394),
            text(10395, MSG, "ющей службе. Следующий обход провер"),
            text(10396, "msg_demo0049", "Оба исправления уже включены."),
        ]
        .join("\n")
            + "\n"
    }

    fn text(id: &str, delta: &str) -> Item {
        Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } }
    }
    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: seq as i64, item }
    }
    fn tool(id: &str) -> Item {
        Item::Agent { event: Event::ToolFinished { id: id.into(), ok: true, output: String::new() } }
    }
    fn seqs(entries: &[Entry]) -> Vec<u64> {
        entries.iter().map(|e| e.seq).collect()
    }

    #[test]
    fn a_torn_message_reads_back_whole_and_the_entries_between_keep_their_seq() {
        let store = Store::new_for_test(scratch());
        let path = store.journal_path(195);
        std::fs::write(&path, torn()).unwrap();
        let before = std::fs::read(&path).unwrap();

        let read = crate::journal::read(&path);
        assert_eq!(seqs(&read), [10389, 10390, 10391, 10392, 10393, 10394, 10396], "only the later piece's entry is left out");
        assert_eq!(read[1].item, text(MSG, "Оба исправления уже включены в работающей службе. Следующий обход провер"));
        assert!(matches!(read[2].item, Item::Unheard { .. }) && matches!(read[3].item, Item::User { .. }));
        assert!(matches!(read[4].item, Item::Agent { event: Event::Checkpoint { .. } }), "the checkpoint is where a link to seq 10393 looks for it");
        assert!(matches!(&read[6].item, Item::Agent { event: Event::Text { delta, .. } } if delta == "Оба исправления уже включены."));

        // The journal a window opens: the same, and new entries go on after
        // the last seq on disk.
        let mut journal = store.reload(195);
        assert_eq!(journal.entries(), &read[..]);
        assert_eq!(journal.last_seq(), 10396);
        assert_eq!(journal.push(Item::user("дальше"), 1)[0].seq, 10397);
        store.sync();
        assert!(std::fs::read(&path).unwrap().starts_with(&before), "the lines on disk are as they were");
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_piece_left_out_as_the_journals_last_line_does_not_bring_its_seq_back() {
        let store = Store::new_for_test(scratch());
        let lines: Vec<String> = torn().lines().take(7).map(str::to_string).collect();
        std::fs::write(store.journal_path(1), lines.join("\n") + "\n").unwrap();
        let mut journal = store.reload(1);
        assert_eq!(seqs(journal.entries()), [10389, 10390, 10391, 10392, 10393, 10394]);
        assert_eq!(journal.push(Item::user("дальше"), 1)[0].seq, 10396, "seq 10395 is on disk: not given again");
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn only_the_same_message_with_nothing_of_the_agents_between_is_joined() {
        let mut entries = vec![
            entry(1, text("a", "раз ")),
            entry(2, text("a", "два ")),
            entry(3, Item::user("слова")),
            entry(4, text("a", "три")),
            entry(5, tool("t")),
            entry(6, text("a", "после инструмента")),
            entry(7, Item::user("слова")),
            entry(8, text("b", "другое сообщение")),
            entry(9, Item::Agent { event: Event::Thinking { id: "b".into(), delta: "мысль".into() } }),
            entry(10, Item::Agent { event: Event::Thinking { id: "b".into(), delta: "ещё".into() } }),
        ];
        mend(&mut entries, None);
        assert_eq!(seqs(&entries), [1, 3, 5, 6, 7, 8, 9, 10]);
        assert_eq!(entries[0], entry(1, text("a", "раз два три")), "pieces with and without entries between; the first one's time stays");
        assert_eq!(entries[3].item, text("a", "после инструмента"), "a tool ended the message");
        assert_eq!(entries[5].item, text("b", "другое сообщение"));
    }

    #[test]
    fn the_entry_still_streaming_is_left_alone() {
        // Unloaded while the agent wrote: the message goes on in a new entry
        // that is open in memory when the journal is read back.
        let store = Store::new_for_test(scratch());
        let mut journal = store.journal(1);
        journal.push(text("m", "нача"), 1);
        journal.unload();
        let piece = journal.push(text("m", "ло и "), 2).remove(0);
        assert_eq!(piece.seq, 2);
        store.sync();
        journal.merge(crate::journal::read_lines(&journal.path()));
        assert_eq!(journal.entries(), [entry(1, text("m", "нача")), entry(2, text("m", "ло и "))]);
        let piece = journal.push(text("m", "конец"), 3).remove(0);
        assert_eq!((piece.seq, journal.entries().len()), (2, 2), "its pieces still have their entry");
        assert_eq!(journal.entries()[1].item, text("m", "ло и конец"));
        // Once closed and read again it is one message.
        journal.flush();
        let journal = store.reload(1);
        assert_eq!(journal.entries(), [entry(1, text("m", "начало и конец"))]);
        let _ = std::fs::remove_dir_all(store.dir());
    }
}
