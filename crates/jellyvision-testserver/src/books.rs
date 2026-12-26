//! Books of the kinds the app reads: one of text, one of pictures, and one of pages.

use crate::paint;
use std::io::{Cursor, Write};

const PARAGRAPHS: [&str; 6] = [
    "The lamp had burned for eleven nights when the boat came in without its captain. Nobody on the quay spoke. The \
     harbour master wrote down the hour, and then, because it was what he always did, the weather.",
    "She kept the log in <i>two</i> hands: a quick one for the tides, and a <b>careful</b> one for everything the tides \
     brought. The second book was the thicker.",
    "\u{201C}You can\u{2019}t map a thing that moves,\u{201D} said the surveyor. \u{201C}You can,\u{201D} she said. \u{201C}You only have to be quick, \
     and to come back.\u{201D}",
    "In the morning the water stood so still that the gulls walked up to it and looked, one after the other, as if it \
     were a window.",
    "There were four stairs she never counted. The first creaked, the second had a nail in it, the third was where her \
     father had sat, and the fourth was not there any more.",
    "By noon the fog had come up to the second window. She lit the lamp again, although it was day, and waited for \
     somebody to tell her that she needn\u{2019}t have.",
];

pub const CHAPTERS: [&str; 5] = ["The Boat", "Two Hands", "The Surveyor", "Still Water", "Four Stairs"];

fn archive(files: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        let plain = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file(name, plain).expect("written to memory");
        zip.write_all(&data).expect("written to memory");
    }
    zip.finish().expect("written to memory").into_inner()
}

fn epub(title: &str) -> Vec<u8> {
    let page = |n: usize, name: &str| {
        let text: String = (0..14).map(|p| format!("<p>{}</p>", PARAGRAPHS[(n * 3 + p) % 6])).collect();
        let extra = match n {
            0 => "<img src=\"../images/harbour.png\" alt=\"\"/>",
            1 => {
                "<blockquote><p>Tide out at four, back at ten.</p></blockquote><ol><li>Wind the clock.</li><li>Fill \
                 the lamp.</li><li>Count the boats.</li></ol><hr/>"
            }
            _ => "",
        };
        format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{name}</title></head><body><h1>{name}</h1>\
             {extra}{text}</body></html>"
        )
    };
    let mut files = vec![
        ("mimetype".to_owned(), b"application/epub+zip".to_vec()),
        (
            "META-INF/container.xml".into(),
            b"<container><rootfiles><rootfile full-path=\"OEBPS/book.opf\"/></rootfiles></container>".to_vec(),
        ),
    ];
    let (mut items, mut spine, mut contents) = (String::new(), String::new(), String::new());
    for (n, name) in CHAPTERS.iter().enumerate() {
        files.push((format!("OEBPS/text/{n}.xhtml"), page(n, name).into_bytes()));
        items += &format!("<item id=\"c{n}\" href=\"text/{n}.xhtml\" media-type=\"application/xhtml+xml\"/>");
        spine += &format!("<itemref idref=\"c{n}\"/>");
        contents += &format!("<li><a href=\"text/{n}.xhtml\">{name}</a></li>");
    }
    let package = format!(
        "<package><metadata><dc:title>{title}</dc:title></metadata><manifest>{items}<item id=\"nav\" \
         href=\"nav.xhtml\" properties=\"nav\" media-type=\"application/xhtml+xml\"/><item id=\"p\" \
         href=\"images/harbour.png\" media-type=\"image/png\"/></manifest><spine>{spine}</spine></package>"
    );
    files.push(("OEBPS/book.opf".into(), package.into_bytes()));
    let nav = format!("<html><body><nav epub:type=\"toc\"><ol>{contents}</ol></nav></body></html>");
    files.push(("OEBPS/nav.xhtml".into(), nav.into_bytes()));
    files.push(("OEBPS/images/harbour.png".into(), paint::picture("harbour", "Thumb", 480)));
    archive(files)
}

fn comic(id: &str) -> Vec<u8> {
    let page = |n: usize| (format!("page {n}.png"), paint::picture(&format!("{id}-{n}"), "Primary", 300));
    archive((1..=24).map(page).collect())
}

/// Three pages with a line and a bar on each, longer from page to page.
fn pdf() -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R 8 0 R] /Count 3 >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    for n in 1..=3 {
        let draw = format!(
            "BT /F1 40 Tf 60 720 Td (Tide table {n}) Tj ET 0.1 0.4 0.4 rg 60 640 {} 24 re f 0.7 g 60 80 475 520 re f",
            n * 150
        );
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            n * 2 + 3
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()));
    }
    let mut out = "%PDF-1.4\n".to_owned();
    let mut places = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        places.push(out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let start = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for place in places {
        out += &format!("{place:010} 00000 n \n");
    }
    out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1);
    out.into_bytes()
}

/// The file of a book, by its item's path.
pub fn file(id: &str, path: &str) -> Vec<u8> {
    match path.rsplit('.').next() {
        Some("epub") => epub("The Keeper's Log"),
        Some("cbz") => comic(id),
        Some("pdf") => pdf(),
        // The mark such files have, sixty bytes in.
        _ => [&[0; 60], &b"BOOKMOBI"[..], &[0; 200]].concat(),
    }
}
