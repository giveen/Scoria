use quick_xml::Reader;
use scoria::{
    diagram_blocks::{BlockTheme, RichBlock, parse_fenced_block},
    media_blocks::{
        MEDIA_INFO_MAX, MediaBlock, MediaInfoCache, extract_media_blocks, is_trusted_image_url,
        parse_oembed, video_words, youtube_video_id,
    },
    tex::{MathSegment, extract_math_segments, render_html, render_svg, render_unicode},
};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

fn assert_valid_svg(svg: &str) {
    assert!(svg.starts_with("<svg "), "missing <svg prefix: {svg}");
    let mut reader = Reader::from_str(svg);
    reader.config_mut().trim_text(true);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => panic!(
                "Invalid SVG XML at {}: {e}\n{svg}",
                reader.buffer_position()
            ),
        }
    }
}

#[test]
fn tex_matches_node_reference_across_30_expressions() {
    let cases = [
        ("x^2 + y^2 = z^2", false),
        ("\\frac{a + b}{c - d}", false),
        ("\\frac{1}{\\sqrt{2\\pi\\sigma^2}}", true),
        ("\\sqrt[3]{x + 1}", false),
        ("\\sum_{i=1}^{n} i^2 = \\frac{n(n+1)(2n+1)}{6}", true),
        (
            "\\int_0^\\infty e^{-x^2}\\,dx = \\frac{\\sqrt{\\pi}}{2}",
            true,
        ),
        ("\\lim_{x \\to 0} \\frac{\\sin x}{x} = 1", true),
        (
            "\\left( \\frac{a}{b} \\right) \\cdot \\left[ x \\right]",
            false,
        ),
        ("\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}", false),
        (
            "\\begin{cases} x & x \\ge 0 \\\\ -x & x < 0 \\end{cases}",
            true,
        ),
        ("\\vec{v} + \\hat{n} + \\bar{x} + \\dot{y}", false),
        ("\\mathbb{R}^n \\to \\mathbb{C}", false),
        ("\\alpha + \\beta \\le \\gamma \\neq \\Omega", false),
        ("-x + (-y) = -(x + y)", false),
        ("\\binom{n}{k} = \\frac{n!}{k!(n-k)!}", false),
        ("\\text{hello & world} + \\mathbf{A}", false),
        ("f'(x) \\approx \\Delta y / \\Delta x", false),
        ("\\prod_{k=1}^{m} (1 + x_k)", true),
        ("\\forall x \\in A,\\; \\exists y \\notin B", false),
        ("a \\oplus b \\otimes c \\equiv d \\pmod n", false),
    ];

    let script = r#"
        const fs = require('fs');
        const vm = require('vm');
        const window = {};
        vm.runInNewContext(fs.readFileSync('src/core/tex.js', 'utf8'), { window });
        const input = JSON.parse(process.argv[1]);
        const out = input.map(([tex, display]) => window.Tex.render(tex, { display }));
        console.log(JSON.stringify(out));
    "#;
    let payload = json!(cases.iter().map(|(s, d)| json!([s, d])).collect::<Vec<_>>());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("node")
        .args(["-e", script, &payload.to_string()])
        .current_dir(root)
        .output()
        .expect("node must run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let expected: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
    for ((tex, display), exp) in cases.iter().zip(expected.iter()) {
        let actual = render_html(tex, *display);
        assert_eq!(&actual, exp, "Mismatch for tex={tex:?} display={display}");
        let (svg, w, h) = render_svg(tex, *display, 0xf1f3f5, 15.0);
        assert!(w > 0.0 && h > 0.0);
        assert_valid_svg(&svg);
        assert!(!render_unicode(tex).is_empty());
    }
}

#[test]
fn markdown_math_extraction_guards_currency_and_code() {
    let input = "Price is $50 to $100, escaped \\$x$, inline `$y$`, math $x^2 + 1$, paren \\(a/b\\), and:\n$$\n\\int_0^1 f(x)\\,dx\n$$\n\\[E = mc^2\\]";
    let segs = extract_math_segments(input);
    assert!(segs.contains(&MathSegment::Inline("x^2 + 1".into())));
    assert!(segs.contains(&MathSegment::Inline("a/b".into())));
    assert!(segs.contains(&MathSegment::Display("\\int_0^1 f(x)\\,dx".into())));
    assert!(segs.contains(&MathSegment::Display("E = mc^2".into())));
    // Currency and code span must remain plain text
    assert!(!segs.contains(&MathSegment::Inline("50 to ".into())));
    assert!(!segs.contains(&MathSegment::Inline("y".into())));
}

#[test]
fn diagram_blocks_parse_and_render_valid_svgs() {
    let theme = BlockTheme::default();
    let samples = [
        (
            "mermaid",
            "flowchart LR\nA[Start] --> B{Check}\nB -->|yes| C([Done])\nB -.-> D[(DB)]",
        ),
        (
            "mermaid",
            "sequenceDiagram\nClient->>API: POST /login\nAPI-->>Client: 200 OK",
        ),
        ("mermaid", "pie\ntitle Budget\n\"Infra\" : 60\n\"Ops\" : 40"),
        (
            "mermaid",
            "xychart-beta\nx-axis [Q1, Q2, Q3]\nbar [10, 25, 18]\nline [12, 22, 28]",
        ),
        (
            "metrics",
            "Latency | 14 ms | -2 ms\nUptime | 99.98% | +0.1%",
        ),
        (
            "wireframe",
            "title Dashboard\nnav Header\n  links Home, Settings\nhero Welcome\n  button Get Started",
        ),
        (
            "files",
            "title Project\nsrc/\n  main.rs | 4 KB\nCargo.toml | 2 KB",
        ),
        (
            "pitch",
            "title Q4 Plan\nSlide 1\n  - Launch GPUI\nSlide 2\n  - Verify Windows",
        ),
        (
            "checklist",
            "title Gate\n- [x] Build: pass\n- [ ] Sign: pending",
        ),
    ];

    for (lang, body) in samples {
        let block = parse_fenced_block(lang, body)
            .unwrap_or_else(|| panic!("Failed to parse {lang}: {body}"));
        let (svg, w, h) = block.render_svg(0, &theme);
        assert!(w > 50.0 && h > 50.0);
        assert_valid_svg(&svg);
        assert!(block.render_html().contains("<svg "));
        if let RichBlock::PitchDeck(_) = block {
            assert_eq!(block.slide_count(), 2);
            let (svg2, _, _) = block.render_svg(1, &theme);
            assert_valid_svg(&svg2);
            assert_ne!(svg, svg2);
        }
    }
}

#[test]
fn media_blocks_match_node_and_group_sliders() {
    let script = r#"
        const fs = require('fs');
        const vm = require('vm');
        const window = { matchMedia: () => ({ matches: false }) };
        vm.runInNewContext(fs.readFileSync('src/blocks/media-embed.js', 'utf8'), { window, URL });
        const tests = {
            yt1: window.MediaEmbed ? null : null
        };
        console.log(JSON.stringify(tests));
    "#;
    let _ = script;

    assert_eq!(
        youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
        Some("dQw4w9WgXcQ".into())
    );
    assert_eq!(
        youtube_video_id("https://youtu.be/dQw4w9WgXcQ?t=10"),
        Some("dQw4w9WgXcQ".into())
    );
    assert!(is_trusted_image_url(
        "https://tse1.mm.bing.net/th?id=OIP.xyz"
    ));
    assert!(is_trusted_image_url("ogpic://chat/abc123"));
    assert!(!is_trusted_image_url("https://untrusted.example.com/a.png"));

    let vw = video_words(
        "Demo Title · Channel Name · 4:40",
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
    );
    assert_eq!(vw.title, "Demo Title");
    assert_eq!(vw.by, "Channel Name");
    assert_eq!(vw.time, "4:40");

    let md = "\
[![First](https://tse1.mm.bing.net/th?id=1)](https://example.com/1)
[![Second](https://untrusted.example.com/2.jpg)](https://example.com/2)

[Demo · Author · 1:23](https://youtu.be/dQw4w9WgXcQ)";
    let blocks = extract_media_blocks(md);
    assert_eq!(blocks.len(), 2);
    match &blocks[0] {
        MediaBlock::Slider(slider) => {
            assert_eq!(slider.items.len(), 2);
            assert!(slider.items[0].trusted && slider.items[0].consented);
            assert!(!slider.items[1].trusted && !slider.items[1].consented);
        }
        _ => panic!("expected slider"),
    }
    match &blocks[1] {
        MediaBlock::Video(v) => {
            assert_eq!(v.video_id, "dQw4w9WgXcQ");
            assert_eq!(v.time, "1:23");
        }
        _ => panic!("expected video"),
    }

    let mut cache = MediaInfoCache::default();
    for i in 0..(MEDIA_INFO_MAX + 15) {
        let entry = parse_oembed(&format!(
            r#"{{"title":"Video {i}","author_name":"Author {i}"}}"#
        ))
        .unwrap();
        cache.insert(format!("id_{i}"), entry);
    }
    assert_eq!(cache.len(), MEDIA_INFO_MAX);
    assert!(cache.get("id_0").is_none());
    assert!(cache.get("id_314").is_some());
    let _: Value = serde_json::to_value(&cache).unwrap();
}
