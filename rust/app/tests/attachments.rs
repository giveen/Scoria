use scoria::attachments::{
    AttachmentReader, AttachmentStatus, MAX_TEXT_UNITS, anthropic_content, openai_content,
};
use serde_json::json;
use std::{fs, io::Cursor, path::PathBuf, process::Command};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-attachments-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
    fn reader(&self) -> AttachmentReader {
        AttachmentReader::new(vec![self.0.join("private")])
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn actual_pdf_text_and_requested_page_rendering() {
    let f = Fixture::new();
    let stream = "BT /F1 18 Tf 40 100 Td (Native PDF fixture) Tj ET";
    let objects=["<< /Type /Catalog /Pages 2 0 R >>".to_owned(),"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),format!("<< /Length {} >>\nstream\n{stream}\nendstream",stream.len())];
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let xref = pdf.len();
    pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    let path = f.file("fixture.pdf", pdf);
    let reader = f.reader();
    let item = reader.read(&path);
    assert_eq!(item.status, AttachmentStatus::Ready, "{:?}", item.error);
    assert_eq!(item.payload.pages, 1);
    assert!(item.payload.text.contains("Native PDF fixture"));
    let pages = reader.pdf_pages(&path, &[1]).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].url.starts_with("data:image/webp;base64,"));
    assert!(reader.pdf_pages(&path, &[0]).is_err());
    assert!(reader.pdf_pages(&path, &[2]).is_err());
}

#[test]
fn actual_video_poster_and_bounded_frame_sampling() {
    let f = Fixture::new();
    let path = f.0.join("fixture.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x100:rate=5:duration=1",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
                "-y"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let reader = f.reader();
    let item = reader.read(&path);
    assert_eq!(item.status, AttachmentStatus::Ready, "{:?}", item.warnings);
    assert!(item.video);
    assert_eq!(item.payload.width, 160);
    assert!(!item.payload.poster.is_empty());
    let frames = reader
        .video_frames(
            &path,
            &scoria::attachments::FrameOptions {
                count: 2,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(frames.frames.len(), 2);
    assert!(
        frames
            .frames
            .iter()
            .all(|frame| frame.url.starts_with("data:image/webp;base64,"))
    );
}

#[test]
fn unicode_bom_text_and_binary_status_preserve_file_identity() {
    let f = Fixture::new();
    let reader = f.reader();
    let mut bytes = vec![0xff, 0xfe];
    for unit in "火山 🦆\r\nsecond".encode_utf16() {
        bytes.extend(unit.to_le_bytes());
    }
    let text = reader.read(&f.file("unicode.txt", bytes));
    assert_eq!(text.status, AttachmentStatus::Ready);
    assert_eq!(text.payload.text, "火山 🦆\nsecond");
    let binary = reader.read(&f.file("unknown.bin", [0, 1, 2, 255]));
    assert_eq!(binary.status, AttachmentStatus::Unsupported);
    assert!(binary.error.is_some());
    assert!(binary.path.ends_with("unknown.bin"));
    let missing = reader.read(&f.0.join("missing.txt"));
    assert_eq!(missing.status, AttachmentStatus::Error);
}

#[test]
fn truncation_is_bounded_in_utf16_without_splitting_emoji() {
    let f = Fixture::new();
    let text = "🦆".repeat(MAX_TEXT_UNITS / 2 + 1);
    let item = f.reader().read(&f.file("large.txt", text));
    assert_eq!(item.status, AttachmentStatus::Partial);
    assert!(item.payload.truncated);
    assert_eq!(item.payload.text.encode_utf16().count(), MAX_TEXT_UNITS);
}

#[test]
fn image_sniffing_resizing_and_both_provider_payloads() {
    let f = Fixture::new();
    let image = image::DynamicImage::new_rgb8(3000, 40);
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let item = f
        .reader()
        .read(&f.file("disguised.txt", bytes.into_inner()));
    assert_eq!(item.status, AttachmentStatus::Ready);
    assert!(item.image);
    assert_eq!(item.width, 3000);
    assert!(item.payload.url.starts_with("data:image/webp;base64,"));
    let openai = openai_content("Describe", std::slice::from_ref(&item), false);
    assert_eq!(openai[1]["type"], "image_url");
    assert_eq!(openai[2]["text"], "Describe");
    let anthropic = anthropic_content("Describe", &[item], false);
    assert_eq!(anthropic[1]["type"], "image");
    assert_eq!(anthropic[1]["source"]["media_type"], "image/webp");
}

#[test]
fn private_roots_and_symlink_aliases_cannot_be_attached() {
    let f = Fixture::new();
    fs::create_dir_all(f.0.join("private")).unwrap();
    let secret = f.file("private/key.txt", "private credential");
    assert_eq!(f.reader().read(&secret).status, AttachmentStatus::Error);
    #[cfg(unix)]
    {
        let alias = f.0.join("alias.txt");
        std::os::unix::fs::symlink(secret, &alias).unwrap();
        assert_eq!(f.reader().read(&alias).status, AttachmentStatus::Error);
    }
    let clip = f
        .reader()
        .read_bytes("../../pasted.txt", b"clipboard fixture");
    assert_eq!(clip.name, "pasted.txt");
    assert!(clip.path.is_empty());
    assert!(clip.payload.path.is_empty());
    assert_eq!(clip.payload.text, "clipboard fixture");
}

// Stored ZIP fixture: no archive-writing dependency or external fixture generator.
fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, text) in entries {
        let offset = out.len() as u32;
        let mut crc = !0u32;
        for byte in text.bytes() {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320u32.wrapping_mul(crc & 1));
            }
        }
        crc = !crc;
        out.extend(0x04034b50u32.to_le_bytes());
        for n in [20u16, 0, 0, 0, 0] {
            out.extend(n.to_le_bytes());
        }
        for n in [crc, text.len() as u32, text.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(text.as_bytes());
        directory.extend(0x02014b50u32.to_le_bytes());
        for n in [20u16, 20, 0, 0, 0, 0] {
            directory.extend(n.to_le_bytes());
        }
        for n in [crc, text.len() as u32, text.len() as u32] {
            directory.extend(n.to_le_bytes());
        }
        for n in [name.len() as u16, 0, 0, 0, 0] {
            directory.extend(n.to_le_bytes());
        }
        directory.extend(0u32.to_le_bytes());
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let offset = out.len() as u32;
    let length = directory.len() as u32;
    out.extend(directory);
    out.extend(0x06054b50u32.to_le_bytes());
    for n in [0u16, 0, entries.len() as u16, entries.len() as u16] {
        out.extend(n.to_le_bytes());
    }
    out.extend(length.to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn actual_office_converter_reads_word_and_spreadsheet_cells() {
    let f = Fixture::new();
    let doc = zip(&[(
        "word/document.xml",
        r#"<w:document xmlns:w="urn:word"><w:body><w:p><w:r><w:t>Document &amp; 火山</w:t></w:r></w:p></w:body></w:document>"#,
    )]);
    let item = f.reader().read(&f.file("fixture.docx", doc));
    assert_eq!(item.status, AttachmentStatus::Ready, "{:?}", item.error);
    assert!(item.payload.text.contains("Document & 火山"));
    let sheet = zip(&[
        ("xl/sharedStrings.xml", r#"<sst><si><t>火山</t></si></sst>"#),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1"><v>42</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    let item = f.reader().read(&f.file("fixture.xlsx", sheet));
    assert_eq!(item.status, AttachmentStatus::Ready, "{:?}", item.error);
    assert!(item.payload.text.contains("火山\t\t42"));
    let malicious = zip(&[(
        "word/document.xml",
        r#"<!DOCTYPE x [<!ENTITY file SYSTEM "file:///etc/passwd">]><w:document><w:t>&file;</w:t></w:document>"#,
    )]);
    let item = f.reader().read(&f.file("malicious.docx", malicious));
    assert_eq!(item.status, AttachmentStatus::Error);
    assert!(!item.payload.text.contains("root:"));
}

#[test]
fn real_audio_metadata_and_original_partial_attachment_shape() {
    let f = Fixture::new();
    let path = f.0.join("tone.wav");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.1",
            "-y",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let item = f.reader().read(&path);
    assert_eq!(item.status, AttachmentStatus::Ready, "{:?}", item.error);
    assert_eq!(item.payload.kind, "audio");
    assert!(item.payload.duration > 0.);
    assert_eq!(item.payload.sample_rate, Some(44100));
    let text = openai_content("Summarize", &[item], false);
    assert!(text.as_str().unwrap().contains("no speech transcript"));
    let original: scoria::attachments::Attachment = serde_json::from_value(
        json!({"name":"old.txt","payload":{"type":"text","text":"Original text"}}),
    )
    .unwrap();
    assert!(
        openai_content("", &[original], false)
            .as_str()
            .unwrap()
            .contains("Original text")
    );
}
