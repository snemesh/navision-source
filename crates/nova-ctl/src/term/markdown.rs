// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's Markdown as terminal colours, while it streams: `**bold**`,
//! `` `code` ``, headings, bullets and fenced code blocks. Text arrives in
//! pieces cut anywhere, so a marker that may go on (`*`, `` ` ``, `#` at the
//! start of a line) is held until the next character decides it.

const BOLD: &str = "\x1b[1m";
const UNBOLD: &str = "\x1b[22m";
const CODE: &str = "\x1b[36m";
const UNCODE: &str = "\x1b[39m";

/// What the start of a line turned out to be.
#[derive(Debug, PartialEq)]
enum Head {
    /// More characters are needed.
    Open,
    /// ```` ``` ````: a code block starts or ends; the line is not shown.
    Fence,
    Heading,
    /// `- ` or `* `, after this indent.
    Bullet(usize),
    Text,
}

#[derive(Debug)]
pub struct Markdown {
    at_start: bool,
    /// The start of the line, held until [`Head`] is known.
    head: String,
    /// Inside a fenced code block: shown as it is.
    fence: bool,
    /// The rest of a fence line (its language) is not shown.
    skip_line: bool,
    heading: bool,
    bold: bool,
    code: bool,
    /// One `*` held: a second one makes bold.
    star: bool,
}

impl Default for Markdown {
    fn default() -> Self {
        Self { at_start: true, head: String::new(), fence: false, skip_line: false, heading: false, bold: false, code: false, star: false }
    }
}

impl Markdown {
    /// A piece of the text, as the terminal shows it.
    pub fn push(&mut self, piece: &str) -> String {
        let mut out = String::new();
        for c in piece.chars() {
            self.char(c, &mut out);
        }
        out
    }

    /// The text ended: what was held, and every colour off.
    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        self.end_line(&mut out);
        if self.fence {
            out.push_str(UNCODE);
        }
        *self = Self::default();
        out
    }

    fn char(&mut self, c: char, out: &mut String) {
        if self.skip_line {
            if c == '\n' {
                self.skip_line = false;
                self.at_start = true;
            }
            return;
        }
        if c == '\n' {
            self.end_line(out);
            out.push('\n');
            self.at_start = true;
            return;
        }
        if !self.at_start {
            return self.inline(c, out);
        }
        self.head.push(c);
        match head(&self.head, self.fence) {
            Head::Open => {}
            Head::Fence => {
                self.head.clear();
                self.at_start = false;
                self.skip_line = true;
                self.fence = !self.fence;
                out.push_str(if self.fence { CODE } else { UNCODE });
            }
            Head::Heading => {
                self.head.clear();
                self.at_start = false;
                self.heading = true;
                out.push_str(BOLD);
            }
            Head::Bullet(indent) => {
                self.head.clear();
                self.at_start = false;
                out.extend(std::iter::repeat_n(' ', indent));
                out.push_str("• ");
            }
            Head::Text => {
                self.at_start = false;
                for c in std::mem::take(&mut self.head).chars() {
                    self.inline(c, out);
                }
            }
        }
    }

    fn inline(&mut self, c: char, out: &mut String) {
        if self.fence {
            return out.push(c);
        }
        if c == '*' && !self.code {
            if std::mem::take(&mut self.star) {
                self.bold = !self.bold;
                out.push_str(if self.bold { BOLD } else { UNBOLD });
            } else {
                self.star = true;
            }
            return;
        }
        if std::mem::take(&mut self.star) {
            out.push('*');
        }
        if c == '`' {
            self.code = !self.code;
            return out.push_str(if self.code { CODE } else { UNCODE });
        }
        out.push(c);
    }

    /// A line ends: what it held, and its inline colours off.
    fn end_line(&mut self, out: &mut String) {
        if !self.head.is_empty() {
            let head = std::mem::take(&mut self.head);
            if self.fence {
                out.push_str(&head);
            } else {
                for c in head.chars() {
                    self.inline(c, out);
                }
            }
        }
        if std::mem::take(&mut self.star) {
            out.push('*');
        }
        if std::mem::take(&mut self.code) {
            out.push_str(UNCODE);
        }
        if std::mem::take(&mut self.bold) | std::mem::take(&mut self.heading) {
            out.push_str(UNBOLD);
        }
        self.at_start = false;
    }
}

fn head(line: &str, fence: bool) -> Head {
    let rest = line.trim_start_matches(' ');
    let indent = line.len() - rest.len();
    if indent > 8 {
        return Head::Text;
    }
    if rest.starts_with("```") {
        return Head::Fence;
    }
    if rest.is_empty() || "```".starts_with(rest) {
        return Head::Open;
    }
    if fence {
        return Head::Text;
    }
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && indent == 0 {
        return match &rest[hashes..] {
            "" => Head::Open,
            " " => Head::Heading,
            _ => Head::Text,
        };
    }
    match rest {
        "-" | "*" => Head::Open,
        "- " | "* " => Head::Bullet(indent),
        _ => Head::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(pieces: &[&str]) -> String {
        let mut md = Markdown::default();
        let mut out: String = pieces.iter().map(|p| md.push(p)).collect();
        out.push_str(&md.finish());
        out
    }

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(render(&["Свободно 120 ГБ из 500.\n", "Готово."]), "Свободно 120 ГБ из 500.\nГотово.");
    }

    #[test]
    fn bold_and_code_turn_into_colours_across_pieces() {
        assert_eq!(render(&["Это *", "*важно*", "* и `mk", "dir dev`."]), "Это \x1b[1mважно\x1b[22m и \x1b[36mmkdir dev\x1b[39m.");
        assert_eq!(render(&["2 * 3"]), "2 * 3", "a lone star stays");
    }

    #[test]
    fn headings_and_bullets() {
        assert_eq!(render(&["## Ди", "ск\n- один\n  * два\n"]), "\x1b[1mДиск\x1b[22m\n• один\n  • два\n");
        assert_eq!(render(&["#hashtag\n"]), "#hashtag\n");
        assert_eq!(render(&["-1 градус\n"]), "-1 градус\n");
    }

    #[test]
    fn code_blocks_are_shown_as_they_are_without_fences() {
        let out = render(&["Команда:\n``", "`bash\ndf -h **/\n", "```\nВсё."]);
        assert_eq!(out, "Команда:\n\x1b[36mdf -h **/\n\x1b[39mВсё.");
    }

    #[test]
    fn unclosed_markers_are_closed_at_the_end_of_the_line() {
        assert_eq!(render(&["**жирный\nобычный"]), "\x1b[1mжирный\x1b[22m\nобычный");
        assert_eq!(render(&["`код"]), "\x1b[36mкод\x1b[39m");
    }
}
