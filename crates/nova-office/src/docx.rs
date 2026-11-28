// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A DOCX's text as its paragraphs: `word/document.xml` out of the zip,
//! each `<w:p>` a paragraph of its `<w:t>` runs (tabs and breaks kept),
//! a heading when its style says Heading or Title, or when all of a short
//! paragraph is bold by hand (as many headings are). Tables come out a
//! paragraph per cell; a text box's paragraphs (a `<w:p>` inside a run of
//! another) come out before the paragraph holding it, which keeps its own
//! words; pictures and fields' codes do not.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::Read;

/// The longest paragraph taken for a heading for being bold, chars.
const BOLD_HEADING: usize = 120;
/// Most of `document.xml` read: a zip bomb stops here.
const MAX_XML: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Para {
    pub text: String,
    pub heading: bool,
}

/// The first `most` paragraphs with text of the DOCX at `path`.
pub fn paragraphs(path: &std::path::Path, most: usize) -> Option<Vec<Para>> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > crate::MAX_FILE {
        return None;
    }
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let mut xml = Vec::new();
    zip.by_name("word/document.xml").ok()?.take(MAX_XML).read_to_end(&mut xml).ok()?;
    Some(parse(&xml, most))
}

fn parse(xml: &[u8], most: usize) -> Vec<Para> {
    let mut reader = Reader::from_reader(xml);
    let mut out = Vec::new();
    // Paragraphs open now, the innermost last: a text box's paragraph is
    // read inside its outer one, which goes on after it.
    let mut paras: Vec<Open> = Vec::new();
    let mut in_text = false;
    // Bold set on the run now read.
    let mut run_bold = false;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().into_inner() {
                "p" => paras.push(Open::default()),
                "r" => run_bold = false,
                "t" => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().into_inner() {
                "tab" => push(&mut paras, "\t"),
                "br" | "cr" => push(&mut paras, "\n"),
                // ST_OnOff: "0", "false" and "off" switch it off.
                "b" => run_bold = !e.attributes().flatten().any(|a| a.key.local_name().into_inner() == "val" && matches!(&*a.value, "0" | "false" | "off")),
                "pStyle" => {
                    let style = e.attributes().flatten().find(|a| a.key.local_name().into_inner() == "val").map(|a| a.value.to_lowercase());
                    if let (Some(p), Some(s)) = (paras.last_mut(), style) {
                        p.para.heading = s.starts_with("heading") || s.starts_with("title") || s.starts_with("заголовок");
                    }
                }
                _ => {}
            },
            // Entities come apart from the text, as their own events.
            Ok(Event::Text(t)) if in_text => {
                let t = t.into_inner();
                if let Some(p) = paras.last_mut().filter(|_| !t.trim().is_empty()) {
                    (p.bold, p.plain) = (p.bold || run_bold, p.plain || !run_bold);
                }
                push(&mut paras, &t);
            }
            Ok(Event::GeneralRef(r)) if in_text => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    push(&mut paras, c.encode_utf8(&mut [0; 4]));
                } else {
                    push(&mut paras, quick_xml::escape::resolve_xml_entity(&r.into_inner()).unwrap_or(""));
                }
            }
            Ok(Event::End(e)) => match e.local_name().into_inner() {
                "t" => in_text = false,
                "p" => {
                    if let Some(Open { mut para, bold, plain }) = paras.pop().filter(|p| !p.para.text.trim().is_empty()) {
                        para.heading |= bold && !plain && para.text.chars().count() <= BOLD_HEADING;
                        out.push(para);
                        if out.len() >= most {
                            break;
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// A paragraph being read: its text so far, some of it bold, some plain.
#[derive(Default)]
struct Open {
    para: Para,
    bold: bool,
    plain: bool,
}

fn push(paras: &mut [Open], s: &str) {
    if let Some(p) = paras.last_mut() {
        p.para.text.push_str(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Отчёт</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Первый </w:t></w:r><w:r><w:t>абзац &amp; ещё</w:t><w:tab/><w:t>после табуляции</w:t></w:r></w:p>
<w:p></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Жирный вручную</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Начало жирное, </w:t></w:r><w:r><w:t>а дальше нет</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>Жирный выключен</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>ячейка</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;

    #[test]
    fn paragraphs_come_with_their_runs_and_headings() {
        let paras = parse(DOC.as_bytes(), 10);
        assert_eq!(paras, vec![
            Para { text: "Отчёт".into(), heading: true },
            Para { text: "Первый абзац & ещё\tпосле табуляции".into(), heading: false },
            Para { text: "Жирный вручную".into(), heading: true },
            Para { text: "Начало жирное, а дальше нет".into(), heading: false },
            Para { text: "Жирный выключен".into(), heading: false },
            Para { text: "ячейка".into(), heading: false },
        ]);
        assert_eq!(parse(DOC.as_bytes(), 1).len(), 1);
    }

    /// Bold switched off by any spelling of ST_OnOff is not bold.
    #[test]
    fn bold_off_is_not_bold_in_any_spelling() {
        for off in ["0", "false", "off"] {
            let xml = DOC.replace(r#"<w:b w:val="0"/>"#, &format!(r#"<w:b w:val="{off}"/>"#));
            assert!(!parse(xml.as_bytes(), 10)[4].heading, "w:val=\"{off}\" is not bold");
        }
    }

    /// Word puts a text box's paragraphs inside a run of the paragraph
    /// holding it: both keep their words.
    #[test]
    fn a_text_box_keeps_its_paragraph_and_its_own_words() {
        let xml = r#"<w:document xmlns:w="w"><w:body>
<w:p><w:r><w:t xml:space="preserve">До рамки </w:t></w:r><w:r><w:drawing><w:txbxContent><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>В рамке</w:t></w:r></w:p></w:txbxContent></w:drawing></w:r><w:r><w:t>после рамки</w:t></w:r></w:p>
<w:p><w:r><w:t>Дальше</w:t></w:r></w:p>
</w:body></w:document>"#;
        assert_eq!(parse(xml.as_bytes(), 10), vec![
            Para { text: "В рамке".into(), heading: true },
            Para { text: "До рамки после рамки".into(), heading: false },
            Para { text: "Дальше".into(), heading: false },
        ]);
    }

    #[test]
    fn a_docx_is_read_out_of_its_zip_and_anything_else_is_not() {
        let dir = std::env::temp_dir().join(format!("nova-office-docx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.docx");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(DOC.as_bytes()).unwrap();
        zip.finish().unwrap();
        assert_eq!(paragraphs(&path, 10).unwrap().len(), 6);
        std::fs::write(dir.join("b.docx"), b"not a zip").unwrap();
        assert!(paragraphs(&dir.join("b.docx"), 10).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
