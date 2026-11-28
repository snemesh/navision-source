// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tray icon's tooltip as one line of title and one of text: SNI lets the
//! text carry simple HTML (`<b>`, `<br/>`, entities), which comes off here.

/// The title, then the description as one line, empty parts dropped.
pub fn text(title: &str, description: &str) -> String {
    let title = one_line(title);
    let body = one_line(&plain(description));
    [title, body].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Whitespace and line breaks of any kind as single spaces, trimmed.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Markup tags taken off (a line break kept as a space) and the common
/// entities decoded.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => {
                out.push(' ');
                rest = &rest[start + end + 1..];
            }
            // A lone `<` is text.
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    entities(&out)
}

fn entities(s: &str) -> String {
    const NAMED: [(&str, &str); 6] = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&nbsp;", " ")];
    let mut out = s.to_owned();
    for (from, to) in NAMED {
        out = out.replace(from, to);
    }
    // Last, so `&amp;lt;` stays `&lt;`.
    out.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_text_one_line_each() {
        assert_eq!(text("Telegram", "3 непрочитанных"), "Telegram\n3 непрочитанных");
        assert_eq!(text("  Telegram ", ""), "Telegram");
        assert_eq!(text("", "только текст"), "только текст");
        assert_eq!(text("", "  "), "");
    }

    #[test]
    fn markup_comes_off() {
        assert_eq!(text("VPN", "<b>Connected</b><br/>to  <i>office</i>\nsince 9:00"), "VPN\nConnected to office since 9:00");
        assert_eq!(text("x", "a &lt; b &amp;&amp; c &gt; d &amp;lt;"), "x\na < b && c > d &lt;");
        assert_eq!(text("x", "1 < 2"), "x\n1 < 2", "a lone bracket is text");
    }
}
