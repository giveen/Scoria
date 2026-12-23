//! Native diagrams, charts, wireframes, file trees, interactive widgets, and pitch decks
//! (`src/blocks/diagram*.js`, `src/blocks/blocks*.js`).
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const SERIES_COLORS: [u32; 7] = [
    0x3b82f6, 0xf97316, 0x14b8a6, 0xa855f7, 0xeab308, 0xec4899, 0x22c55e,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockTheme {
    pub surface: u32,
    pub raised: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub light: bool,
}

impl Default for BlockTheme {
    fn default() -> Self {
        Self {
            surface: 0x181a1f,
            raised: 0x22252c,
            border: 0x323642,
            text: 0xf1f3f5,
            muted: 0x9aa0aa,
            accent: 0x3b82f6,
            light: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ChartKind {
    Bar,
    Line,
    Pie,
    Metrics,
    Candlestick,
    Scatter,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartSeries {
    pub name: String,
    pub values: Vec<f64>,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartSpec {
    pub kind: ChartKind,
    pub title: String,
    pub labels: Vec<String>,
    pub series: Vec<ChartSeries>,
    pub metrics: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: String,
    pub label: String,
    pub shape: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub dashed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowSpec {
    pub direction: String,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeqMessage {
    pub from: String,
    pub to: String,
    pub text: String,
    pub dashed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceSpec {
    pub actors: Vec<String>,
    pub messages: Vec<SeqMessage>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSection {
    pub kind: String,
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireframeSpec {
    pub title: String,
    pub sections: Vec<WireSection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesSpec {
    pub title: String,
    pub path: String,
    pub entries: Vec<FileEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlideSpec {
    pub title: String,
    pub bullets: Vec<String>,
    pub metric: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PitchSpec {
    pub title: String,
    pub slides: Vec<SlideSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorSpec {
    pub kind: String,
    pub title: String,
    pub rows: Vec<(String, String, bool)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PitchPlayer {
    pub role: String,
    pub x: f32,
    pub y: f32,
    pub home: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SportsPitchSpec {
    pub title: String,
    pub sport: String,
    pub us_formation: String,
    pub them_formation: String,
    pub players: Vec<PitchPlayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RichBlock {
    Chart(ChartSpec),
    Flowchart(FlowSpec),
    Sequence(SequenceSpec),
    Wireframe(WireframeSpec),
    FileTree(FilesSpec),
    PitchDeck(PitchSpec),
    SportsPitch(SportsPitchSpec),
    EditorCard(EditorSpec),
}

fn xml_esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn first_header_kind(language: &str, body: &str) -> String {
    let lang = language.trim().to_ascii_lowercase();
    if matches!(lang.as_str(), "mermaid" | "mmd" | "diagram" | "") {
        let first = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("%%"))
            .unwrap_or("");
        return first
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
    }
    lang
}

/// Parse a fenced code block into a `RichBlock` if it matches Scoria's diagram/block DSLs.
pub fn parse_fenced_block(language: &str, body: &str) -> Option<RichBlock> {
    let kind = first_header_kind(language, body);
    match kind.as_str() {
        "flowchart" | "graph" | "statediagram" | "statediagram-v2" | "state" | "erdiagram"
        | "classdiagram" | "mindmap" => Some(RichBlock::Flowchart(parse_flowchart(body))),
        "sequencediagram" | "sequence" => Some(RichBlock::Sequence(parse_sequence(body))),
        "pie" => Some(RichBlock::Chart(parse_pie(body))),
        "xychart" | "xychart-beta" | "chart" | "bars" | "ledger" | "scatter" | "candlestick" => {
            Some(RichBlock::Chart(parse_xy_or_bars(&kind, body)))
        }
        "metrics" => Some(RichBlock::Chart(parse_metrics(body))),
        "wireframe" | "mockup" => Some(RichBlock::Wireframe(parse_wireframe(body))),
        "files" | "folder" => Some(RichBlock::FileTree(parse_files(body))),
        "pitch" => {
            let lower = body.to_ascii_lowercase();
            if lower.contains("sport:")
                || lower.contains("formation:")
                || lower.contains("home:")
                || lower.contains("away:")
                || lower.contains("football")
                || lower.contains("hockey")
                || lower.contains("basketball")
                || lower.contains("rugby")
            {
                Some(RichBlock::SportsPitch(parse_sports_pitch(body)))
            } else {
                Some(RichBlock::PitchDeck(parse_pitch(&kind, body)))
            }
        }
        "book" | "plan" | "steps" | "gantt" | "timeline" => {
            Some(RichBlock::PitchDeck(parse_pitch(&kind, body)))
        }
        "editor" | "changes" | "checklist" | "settings" | "facts" | "widget" => {
            Some(RichBlock::EditorCard(parse_editor(&kind, body)))
        }
        _ => None,
    }
}

fn parse_flowchart(body: &str) -> FlowSpec {
    let mut direction = "TD".to_owned();
    let mut nodes: BTreeMap<String, FlowNode> = BTreeMap::new();
    let mut edges = Vec::new();
    let mut order = Vec::new();

    let mut ensure_node = |id: &str, label: Option<&str>, shape: Option<&str>| {
        let key = id.trim().to_owned();
        if key.is_empty() {
            return;
        }
        if !nodes.contains_key(&key) {
            order.push(key.clone());
            nodes.insert(
                key.clone(),
                FlowNode {
                    id: key.clone(),
                    label: label.unwrap_or(&key).to_owned(),
                    shape: shape.unwrap_or("rect").to_owned(),
                },
            );
        } else if let Some(lbl) = label
            && let Some(n) = nodes.get_mut(&key)
        {
            n.label = lbl.to_owned();
            if let Some(sh) = shape {
                n.shape = sh.to_owned();
            }
        }
    };

    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("flowchart ") || lower.starts_with("graph ") {
            if let Some(dir) = line.split_whitespace().nth(1) {
                direction = dir.to_ascii_uppercase();
            }
            continue;
        }
        if lower.starts_with("subgraph ") || lower == "end" || lower.starts_with("statediagram") {
            continue;
        }
        if let Some((lhs, rhs, dashed, edge_label)) = split_flow_edge(line) {
            let (lid, llbl, lsh) = parse_node_token(lhs);
            let (rid, rlbl, rsh) = parse_node_token(rhs);
            ensure_node(&lid, llbl.as_deref(), lsh.as_deref());
            ensure_node(&rid, rlbl.as_deref(), rsh.as_deref());
            edges.push(FlowEdge {
                from: lid,
                to: rid,
                label: edge_label,
                dashed,
            });
        } else {
            let (id, lbl, sh) = parse_node_token(line);
            ensure_node(&id, lbl.as_deref(), sh.as_deref());
        }
    }

    let ordered_nodes = order
        .into_iter()
        .filter_map(|id| nodes.remove(&id))
        .collect();
    FlowSpec {
        direction,
        nodes: ordered_nodes,
        edges,
    }
}

fn split_flow_edge(line: &str) -> Option<(&str, &str, bool, String)> {
    for (sep, dashed) in [
        ("-.->", true),
        ("==>", false),
        ("-->", false),
        ("---", false),
        ("->", false),
    ] {
        if let Some((l, r)) = line.split_once(sep) {
            let mut rhs = r.trim();
            let mut label = String::new();
            if let Some(rest) = rhs.strip_prefix('|')
                && let Some((lbl, after)) = rest.split_once('|')
            {
                label = lbl.trim().to_owned();
                rhs = after.trim();
            }
            return Some((l.trim(), rhs, dashed, label));
        }
    }
    None
}

fn parse_node_token(token: &str) -> (String, Option<String>, Option<String>) {
    let t = token.trim().trim_end_matches(';');
    for (open, close, shape) in [
        ("([", "])", "stadium"),
        ("[(", ")]", "cylinder"),
        ("((", "))", "circle"),
        ("{", "}", "diamond"),
        ("[", "]", "rect"),
        ("(", ")", "round"),
    ] {
        if let Some(start) = t.find(open)
            && let Some(end) = t.rfind(close)
            && end > start
        {
            let id = t[..start].trim().to_owned();
            let lbl = t[start + open.len()..end]
                .trim()
                .trim_matches('"')
                .to_owned();
            return (
                if id.is_empty() { lbl.clone() } else { id },
                Some(lbl),
                Some(shape.into()),
            );
        }
    }
    let id = t.split_whitespace().next().unwrap_or(t).to_owned();
    (id, None, None)
}

fn parse_sequence(body: &str) -> SequenceSpec {
    let mut actors = Vec::new();
    let mut seen = BTreeSet::new();
    let mut messages = Vec::new();
    let mut note = None;

    let mut add_actor = |name: &str| {
        let clean = name.trim().to_owned();
        if !clean.is_empty() && seen.insert(clean.clone()) {
            actors.push(clean);
        }
    };

    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("sequenceDiagram") || line == "autonumber" {
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("participant ")
            .or_else(|| line.strip_prefix("actor "))
        {
            add_actor(rest.split(" as ").next().unwrap_or(rest));
            continue;
        }
        if line.to_ascii_lowercase().starts_with("note ") {
            note = Some(line.split(':').nth(1).unwrap_or(line).trim().to_owned());
            continue;
        }
        for (sep, dashed) in [("-->>", true), ("->>", false), ("-->", true), ("->", false)] {
            if let Some((from, rest)) = line.split_once(sep) {
                let (to, text) = rest.split_once(':').unwrap_or((rest, ""));
                add_actor(from);
                add_actor(to);
                messages.push(SeqMessage {
                    from: from.trim().to_owned(),
                    to: to.trim().to_owned(),
                    text: text.trim().to_owned(),
                    dashed,
                });
                break;
            }
        }
    }
    SequenceSpec {
        actors,
        messages,
        note,
    }
}

fn parse_pie(body: &str) -> ChartSpec {
    let mut title = String::new();
    let mut labels = Vec::new();
    let mut values = Vec::new();
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("pie") {
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            title = t.trim().to_owned();
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let lbl = k.trim().trim_matches('"').to_owned();
            if let Ok(num) = v.trim().parse::<f64>() {
                labels.push(lbl);
                values.push(num.max(0.0));
            }
        }
    }
    ChartSpec {
        kind: ChartKind::Pie,
        title,
        labels,
        series: vec![ChartSeries {
            name: "Share".into(),
            values,
            kind: "pie".into(),
        }],
        metrics: Vec::new(),
    }
}

fn parse_xy_or_bars(kind: &str, body: &str) -> ChartSpec {
    let mut title = String::new();
    let mut labels = Vec::new();
    let mut series = Vec::new();
    let mut bar_vals = Vec::new();
    let chart_kind = if kind == "candlestick" {
        ChartKind::Candlestick
    } else if kind == "scatter" {
        ChartKind::Scatter
    } else {
        ChartKind::Bar
    };

    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.eq_ignore_ascii_case(kind) {
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            title = t.trim().trim_matches('"').to_owned();
            continue;
        }
        if let Some(rest) = line.strip_prefix("x-axis ") {
            let inner = rest.trim().trim_start_matches('[').trim_end_matches(']');
            labels = inner
                .split(',')
                .map(|s| s.trim().trim_matches('"').to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("bar ")
            .or_else(|| line.strip_prefix("line "))
        {
            let s_kind = if line.starts_with("line ") {
                "line"
            } else {
                "bar"
            };
            let inner = rest.trim().trim_start_matches('[').trim_end_matches(']');
            let vals: Vec<f64> = inner
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok())
                .collect();
            series.push(ChartSeries {
                name: format!("Series {}", series.len() + 1),
                values: vals,
                kind: s_kind.into(),
            });
            continue;
        }
        if line.contains('|') {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            if parts.len() >= 2
                && let Ok(v) = parts[1].parse::<f64>()
            {
                labels.push(parts[0].to_owned());
                bar_vals.push(v);
            }
        }
    }
    if series.is_empty() && !bar_vals.is_empty() {
        series.push(ChartSeries {
            name: "Value".into(),
            values: bar_vals,
            kind: "bar".into(),
        });
    }
    ChartSpec {
        kind: chart_kind,
        title,
        labels,
        series,
        metrics: Vec::new(),
    }
}

fn parse_metrics(body: &str) -> ChartSpec {
    let mut metrics = Vec::new();
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("metrics") {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        if parts.len() >= 2 {
            metrics.push((
                parts[0].to_owned(),
                parts[1].to_owned(),
                parts.get(2).copied().unwrap_or("").to_owned(),
            ));
        }
    }
    ChartSpec {
        kind: ChartKind::Metrics,
        title: String::new(),
        labels: Vec::new(),
        series: Vec::new(),
        metrics,
    }
}

fn parse_wireframe(body: &str) -> WireframeSpec {
    let mut title = "Wireframe".to_owned();
    let mut sections: Vec<WireSection> = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("wireframe")
            || trimmed.eq_ignore_ascii_case("mockup")
        {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 {
            let mut parts = trimmed.splitn(2, ' ');
            let kind = parts.next().unwrap_or("section").to_ascii_lowercase();
            let sec_title = parts.next().unwrap_or("").trim().to_owned();
            if kind == "title" {
                title = sec_title;
            } else {
                sections.push(WireSection {
                    kind,
                    title: sec_title,
                    items: Vec::new(),
                });
            }
        } else if let Some(sec) = sections.last_mut() {
            sec.items.push(trimmed.to_owned());
        }
    }
    WireframeSpec { title, sections }
}

fn parse_files(body: &str) -> FilesSpec {
    let mut title = String::new();
    let mut path = String::new();
    let mut entries = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("files")
            || trimmed.eq_ignore_ascii_case("folder")
        {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        let depth = indent / 2;
        if let Some(rest) = trimmed.strip_prefix("title:") {
            title = rest.trim().to_owned();
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("path:") {
            path = rest.trim().to_owned();
            continue;
        }
        let parts: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        let raw_name = parts.first().copied().unwrap_or("");
        let is_dir = raw_name.ends_with('/') || raw_name.ends_with('\\');
        let name = raw_name.trim_end_matches(['/', '\\']).to_owned();
        let meta = parts.get(1..).unwrap_or(&[]).join(" · ");
        entries.push(FileEntry {
            name,
            is_dir,
            depth,
            meta,
        });
    }
    FilesSpec {
        title,
        path,
        entries,
    }
}

fn parse_pitch(kind: &str, body: &str) -> PitchSpec {
    let mut title = kind.to_owned();
    let mut slides: Vec<SlideSpec> = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(kind) {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("title ") {
            title = rest.trim().to_owned();
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 && !trimmed.starts_with('-') {
            slides.push(SlideSpec {
                title: trimmed.to_owned(),
                bullets: Vec::new(),
                metric: None,
            });
        } else {
            if slides.is_empty() {
                slides.push(SlideSpec {
                    title: title.clone(),
                    bullets: Vec::new(),
                    metric: None,
                });
            }
            let bullet = trimmed
                .trim_start_matches(['-', '*', '•'])
                .trim()
                .to_owned();
            slides.last_mut().unwrap().bullets.push(bullet);
        }
    }
    if slides.is_empty() {
        slides.push(SlideSpec {
            title: title.clone(),
            bullets: Vec::new(),
            metric: None,
        });
    }
    PitchSpec { title, slides }
}

fn parse_editor(kind: &str, body: &str) -> EditorSpec {
    let mut title = kind.to_owned();
    let mut rows = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(kind) {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("title:") {
            title = rest.trim().to_owned();
            continue;
        }
        let checked = trimmed.starts_with("[x]") || trimmed.starts_with("- [x]");
        let clean = trimmed
            .trim_start_matches("- [x]")
            .trim_start_matches("- [ ]")
            .trim_start_matches("[x]")
            .trim_start_matches("[ ]")
            .trim();
        if let Some((k, v)) = clean.split_once(':').or_else(|| clean.split_once('|')) {
            rows.push((k.trim().to_owned(), v.trim().to_owned(), checked));
        } else {
            rows.push((clean.to_owned(), String::new(), checked));
        }
    }
    EditorSpec {
        kind: kind.to_owned(),
        title,
        rows,
    }
}

impl RichBlock {
    pub fn slide_count(&self) -> usize {
        match self {
            RichBlock::PitchDeck(p) => p.slides.len().max(1),
            RichBlock::SportsPitch(_) => 1,
            _ => 1,
        }
    }

    pub fn render_svg(&self, active_index: usize, theme: &BlockTheme) -> (String, f32, f32) {
        match self {
            RichBlock::Chart(c) => render_chart_svg(c, theme),
            RichBlock::Flowchart(f) => render_flow_svg(f, theme),
            RichBlock::Sequence(s) => render_sequence_svg(s, theme),
            RichBlock::Wireframe(w) => render_wireframe_svg(w, theme),
            RichBlock::FileTree(f) => render_files_svg(f, theme),
            RichBlock::PitchDeck(p) => render_pitch_svg(p, active_index, theme),
            RichBlock::SportsPitch(sp) => render_sports_pitch_svg(sp, theme),
            RichBlock::EditorCard(e) => render_editor_svg(e, theme),
        }
    }

    pub fn render_html(&self) -> String {
        let (svg, _, _) = self.render_svg(0, &BlockTheme::default());
        format!("<div class=\"scoria-rich-block\">{svg}</div>")
    }
}

fn parse_sports_pitch(body: &str) -> SportsPitchSpec {
    let mut title = "Tactics".to_owned();
    let mut sport = "football".to_owned();
    let mut us_formation = "4-3-3".to_owned();
    let mut them_formation = "4-4-2".to_owned();
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower
            .strip_prefix("title:")
            .or_else(|| line.strip_prefix("# "))
        {
            title = v.trim().to_owned();
        } else if let Some(v) = lower.strip_prefix("sport:") {
            sport = v.trim().to_owned();
        } else if let Some(v) = lower
            .strip_prefix("home:")
            .or_else(|| lower.strip_prefix("formation:"))
        {
            us_formation = v.trim().to_owned();
        } else if let Some(v) = lower.strip_prefix("away:") {
            them_formation = v.trim().to_owned();
        }
    }
    let home_slots: &[(&str, f32, f32)] = match us_formation.as_str() {
        "4-4-2" => &[
            ("GK", 5., 34.),
            ("LB", 24., 9.),
            ("LCB", 19., 26.),
            ("RCB", 19., 42.),
            ("RB", 24., 59.),
            ("LM", 45., 9.),
            ("LCM", 40., 27.),
            ("RCM", 40., 41.),
            ("RM", 45., 59.),
            ("LS", 66., 28.),
            ("RS", 66., 40.),
        ],
        _ => &[
            ("GK", 5., 34.),
            ("LB", 24., 9.),
            ("LCB", 19., 26.),
            ("RCB", 19., 42.),
            ("RB", 24., 59.),
            ("LCM", 42., 22.),
            ("CM", 36., 34.),
            ("RCM", 42., 46.),
            ("LW", 64., 10.),
            ("ST", 70., 34.),
            ("RW", 64., 58.),
        ],
    };
    let mut players = Vec::new();
    for (role, x, y) in home_slots {
        players.push(PitchPlayer {
            role: (*role).to_owned(),
            x: *x,
            y: *y,
            home: true,
        });
    }
    for (role, x, y) in home_slots {
        players.push(PitchPlayer {
            role: (*role).to_owned(),
            x: 105. - *x,
            y: 68. - *y,
            home: false,
        });
    }
    SportsPitchSpec {
        title,
        sport,
        us_formation,
        them_formation,
        players,
    }
}

fn render_sports_pitch_svg(sp: &SportsPitchSpec, t: &BlockTheme) -> (String, f32, f32) {
    let w = 620.0_f32;
    let h = 380.0_f32;
    let pad_x = 24.0_f32;
    let pad_top = 48.0_f32;
    let fw = w - pad_x * 2.0;
    let fh = h - pad_top - 24.0;
    let field_fill = match sp.sport.as_str() {
        "hockey" => "#1a2836",
        "basketball" => "#3b2c20",
        _ => "#193826",
    };
    let mut inner = format!(
        "<text x=\"{pad_x}\" y=\"30\" fill=\"#{:06x}\" font-size=\"14\" font-weight=\"600\">{} ({} vs {})</text>",
        t.text,
        xml_esc(&sp.title),
        xml_esc(&sp.us_formation),
        xml_esc(&sp.them_formation),
    );
    inner.push_str(&format!(
        "<rect x=\"{pad_x}\" y=\"{pad_top}\" width=\"{fw}\" height=\"{fh}\" rx=\"8\" fill=\"{field_fill}\" stroke=\"#{:06x}\" stroke-opacity=\"0.45\"/>",
        t.text
    ));
    let mid_x = pad_x + fw / 2.0;
    let mid_y = pad_top + fh / 2.0;
    inner.push_str(&format!(
        "<line x1=\"{mid_x}\" y1=\"{pad_top}\" x2=\"{mid_x}\" y2=\"{}\" stroke=\"#{:06x}\" stroke-opacity=\"0.35\"/>",
        pad_top + fh,
        t.text
    ));
    inner.push_str(&format!(
        "<circle cx=\"{mid_x}\" cy=\"{mid_y}\" r=\"36\" fill=\"none\" stroke=\"#{:06x}\" stroke-opacity=\"0.35\"/>",
        t.text
    ));
    for pl in &sp.players {
        let px = pad_x + (pl.x / 105.0) * fw;
        let py = pad_top + (pl.y / 68.0) * fh;
        let fill = if pl.home { t.accent } else { 0x64748b };
        inner.push_str(&format!(
            "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"10\" fill=\"#{fill:06x}\" stroke=\"#{:06x}\" stroke-width=\"1.5\"/>",
            t.surface
        ));
        inner.push_str(&format!(
            "<text x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"#ffffff\" font-size=\"7.5\" font-weight=\"700\">{}</text>",
            py + 2.5,
            xml_esc(&pl.role)
        ));
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn svg_wrap(w: f32, h: f32, theme: &BlockTheme, inner: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.0}\" height=\"{h:.0}\" viewBox=\"0 0 {w:.0} {h:.0}\"><rect x=\"0.5\" y=\"0.5\" width=\"{:.0}\" height=\"{:.0}\" rx=\"12\" fill=\"#{:06x}\" stroke=\"#{:06x}\"/>{inner}</svg>",
        w - 1.0,
        h - 1.0,
        theme.surface,
        theme.border
    )
}

fn render_chart_svg(c: &ChartSpec, t: &BlockTheme) -> (String, f32, f32) {
    if c.kind == ChartKind::Metrics {
        let cols = c.metrics.len().clamp(1, 4);
        let card_w = 160.0_f32;
        let w = cols as f32 * (card_w + 12.0) + 24.0;
        let h = 104.0;
        let mut inner = String::new();
        for (i, (label, val, delta)) in c.metrics.iter().take(4).enumerate() {
            let x = 18.0 + i as f32 * (card_w + 12.0);
            let color = SERIES_COLORS[i % SERIES_COLORS.len()];
            inner.push_str(&format!(
                "<rect x=\"{x:.1}\" y=\"16\" width=\"{card_w:.1}\" height=\"72\" rx=\"8\" fill=\"#{:06x}\" stroke=\"#{:06x}\"/>",
                t.raised, t.border
            ));
            inner.push_str(&format!(
                "<text x=\"{:.1}\" y=\"36\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{:06x}\">{}</text>",
                x + 12.0, t.muted, xml_esc(label)
            ));
            inner.push_str(&format!(
                "<text x=\"{:.1}\" y=\"62\" font-family=\"Inter, sans-serif\" font-size=\"20\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
                x + 12.0, t.text, xml_esc(val)
            ));
            if !delta.is_empty() {
                inner.push_str(&format!(
                    "<text x=\"{:.1}\" y=\"78\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{color:06x}\">{}</text>",
                    x + 12.0, xml_esc(delta)
                ));
            }
        }
        return (svg_wrap(w, h, t, &inner), w, h);
    }

    if c.kind == ChartKind::Pie {
        let w = 420.0;
        let h = (c.labels.len().max(2) as f32 * 24.0 + 56.0).max(168.0);
        let cx = 86.0_f32;
        let cy = h * 0.5 + 8.0;
        let r = 52.0_f32;
        let vals = c.series.first().map(|s| s.values.as_slice()).unwrap_or(&[]);
        let total: f64 = vals.iter().sum::<f64>().max(1e-9);
        let mut inner = String::new();
        if !c.title.is_empty() {
            inner.push_str(&format!(
                "<text x=\"18\" y=\"26\" font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
                t.text, xml_esc(&c.title)
            ));
        }
        let mut angle = -std::f64::consts::FRAC_PI_2;
        for (i, &val) in vals.iter().enumerate() {
            let sweep = (val / total) * std::f64::consts::TAU;
            let end = angle + sweep;
            let x1 = cx + r * angle.cos() as f32;
            let y1 = cy + r * angle.sin() as f32;
            let x2 = cx + r * end.cos() as f32;
            let y2 = cy + r * end.sin() as f32;
            let large = if sweep > std::f64::consts::PI { 1 } else { 0 };
            let color = SERIES_COLORS[i % SERIES_COLORS.len()];
            inner.push_str(&format!(
                "<path d=\"M {cx:.1},{cy:.1} L {x1:.1},{y1:.1} A {r:.1},{r:.1} 0 {large} 1 {x2:.1},{y2:.1} Z\" fill=\"#{color:06x}\"/>"
            ));
            let ly = 48.0 + i as f32 * 22.0;
            let lbl = c.labels.get(i).map(String::as_str).unwrap_or("");
            inner.push_str(&format!(
                "<rect x=\"164\" y=\"{:.1}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"#{color:06x}\"/>",
                ly - 9.0
            ));
            inner.push_str(&format!(
                "<text x=\"182\" y=\"{ly:.1}\" font-family=\"Inter, sans-serif\" font-size=\"12\" fill=\"#{:06x}\">{} ({val:.1})</text>",
                t.text, xml_esc(lbl)
            ));
            angle = end;
        }
        return (svg_wrap(w, h, t, &inner), w, h);
    }

    let w = 520.0;
    let h = 230.0;
    let plot_x = 46.0_f32;
    let plot_y = 38.0_f32;
    let plot_w = w - 68.0;
    let plot_h = 152.0_f32;
    let max_val = c
        .series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .fold(1.0_f64, f64::max);
    let mut inner = String::new();
    if !c.title.is_empty() {
        inner.push_str(&format!(
            "<text x=\"18\" y=\"24\" font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
            t.text, xml_esc(&c.title)
        ));
    }
    for g in 0..=4 {
        let gy = plot_y + plot_h - (g as f32 / 4.0) * plot_h;
        inner.push_str(&format!(
            "<line x1=\"{plot_x:.1}\" y1=\"{gy:.1}\" x2=\"{:.1}\" y2=\"{gy:.1}\" stroke=\"#{:06x}\" stroke-dasharray=\"2,3\"/>",
            plot_x + plot_w, t.border
        ));
    }
    let n = c
        .labels
        .len()
        .max(c.series.iter().map(|s| s.values.len()).max().unwrap_or(1))
        .max(1);
    let slot = plot_w / n as f32;
    for (si, s) in c.series.iter().enumerate() {
        let color = SERIES_COLORS[si % SERIES_COLORS.len()];
        if s.kind == "line" {
            let mut pts = Vec::new();
            for (i, &v) in s.values.iter().enumerate() {
                let px = plot_x + (i as f32 + 0.5) * slot;
                let py = plot_y + plot_h - ((v / max_val) as f32 * plot_h).clamp(0.0, plot_h);
                pts.push(format!("{px:.1},{py:.1}"));
            }
            if !pts.is_empty() {
                inner.push_str(&format!(
                    "<polyline points=\"{}\" fill=\"none\" stroke=\"#{color:06x}\" stroke-width=\"2.2\"/>",
                    pts.join(" ")
                ));
            }
        } else {
            let bw = (slot * 0.56).min(34.0);
            for (i, &v) in s.values.iter().enumerate() {
                let bh = ((v / max_val) as f32 * plot_h).clamp(2.0, plot_h);
                let bx = plot_x + (i as f32 + 0.5) * slot - bw * 0.5;
                let by = plot_y + plot_h - bh;
                inner.push_str(&format!(
                    "<rect x=\"{bx:.1}\" y=\"{by:.1}\" width=\"{bw:.1}\" height=\"{bh:.1}\" rx=\"4\" fill=\"#{color:06x}\"/>"
                ));
            }
        }
    }
    for (i, lbl) in c.labels.iter().enumerate() {
        let lx = plot_x + (i as f32 + 0.5) * slot;
        inner.push_str(&format!(
            "<text x=\"{lx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{:06x}\">{}</text>",
            plot_y + plot_h + 18.0,
            t.muted,
            xml_esc(lbl)
        ));
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_flow_svg(f: &FlowSpec, t: &BlockTheme) -> (String, f32, f32) {
    let horizontal = matches!(f.direction.as_str(), "LR" | "RL");
    let nw = 136.0_f32;
    let nh = 40.0_f32;
    let gap = 42.0_f32;
    let count = f.nodes.len().max(1);
    let (w, h) = if horizontal {
        (36.0 + count as f32 * (nw + gap) - gap, 130.0)
    } else {
        (300.0, 36.0 + count as f32 * (nh + gap) - gap)
    };
    let mut pos: BTreeMap<&str, (f32, f32)> = BTreeMap::new();
    for (i, node) in f.nodes.iter().enumerate() {
        let (x, y) = if horizontal {
            (18.0 + i as f32 * (nw + gap), (h - nh) * 0.5)
        } else {
            ((w - nw) * 0.5, 18.0 + i as f32 * (nh + gap))
        };
        pos.insert(&node.id, (x, y));
    }
    let mut inner = String::new();
    for edge in &f.edges {
        if let (Some(&(x1, y1)), Some(&(x2, y2))) =
            (pos.get(edge.from.as_str()), pos.get(edge.to.as_str()))
        {
            let (sx, sy, ex, ey) = if horizontal {
                (x1 + nw, y1 + nh * 0.5, x2, y2 + nh * 0.5)
            } else {
                (x1 + nw * 0.5, y1 + nh, x2 + nw * 0.5, y2)
            };
            let dash = if edge.dashed {
                " stroke-dasharray=\"4,4\""
            } else {
                ""
            };
            inner.push_str(&format!(
                "<line x1=\"{sx:.1}\" y1=\"{sy:.1}\" x2=\"{ex:.1}\" y2=\"{ey:.1}\" stroke=\"#{:06x}\" stroke-width=\"1.5\"{dash}/>",
                t.muted
            ));
            if !edge.label.is_empty() {
                inner.push_str(&format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"Inter, sans-serif\" font-size=\"10.5\" fill=\"#{:06x}\">{}</text>",
                    (sx + ex) * 0.5,
                    (sy + ey) * 0.5 - 4.0,
                    t.muted,
                    xml_esc(&edge.label)
                ));
            }
        }
    }
    for (i, node) in f.nodes.iter().enumerate() {
        let &(x, y) = pos.get(node.id.as_str()).unwrap();
        let rx = if node.shape == "stadium" || node.shape == "circle" {
            nh * 0.5
        } else {
            8.0
        };
        let stroke = if i == 0 { t.accent } else { t.border };
        inner.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{nw:.1}\" height=\"{nh:.1}\" rx=\"{rx:.1}\" fill=\"#{:06x}\" stroke=\"#{stroke:06x}\" stroke-width=\"1.4\"/>",
            t.raised
        ));
        inner.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"Inter, sans-serif\" font-size=\"12.5\" font-weight=\"500\" fill=\"#{:06x}\">{}</text>",
            x + nw * 0.5,
            y + nh * 0.5 + 4.5,
            t.text,
            xml_esc(&node.label)
        ));
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_sequence_svg(s: &SequenceSpec, t: &BlockTheme) -> (String, f32, f32) {
    let cols = s.actors.len().max(1);
    let col_w = 132.0_f32;
    let w = (cols as f32 * col_w + 36.0).max(260.0);
    let h = 92.0 + s.messages.len().max(1) as f32 * 38.0;
    let mut inner = String::new();
    let mut centers = BTreeMap::new();
    for (i, actor) in s.actors.iter().enumerate() {
        let cx = 24.0 + (i as f32 + 0.5) * col_w;
        centers.insert(actor.as_str(), cx);
        inner.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"16\" width=\"96\" height=\"30\" rx=\"7\" fill=\"#{:06x}\" stroke=\"#{:06x}\"/>",
            cx - 48.0, t.raised, t.border
        ));
        inner.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"35\" text-anchor=\"middle\" font-family=\"Inter, sans-serif\" font-size=\"12\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
            t.text, xml_esc(actor)
        ));
        inner.push_str(&format!(
            "<line x1=\"{cx:.1}\" y1=\"46\" x2=\"{cx:.1}\" y2=\"{:.1}\" stroke=\"#{:06x}\" stroke-dasharray=\"3,3\"/>",
            h - 18.0, t.border
        ));
    }
    for (i, msg) in s.messages.iter().enumerate() {
        let y = 74.0 + i as f32 * 38.0;
        let x1 = *centers.get(msg.from.as_str()).unwrap_or(&60.0);
        let x2 = *centers.get(msg.to.as_str()).unwrap_or(&180.0);
        let dash = if msg.dashed {
            " stroke-dasharray=\"4,3\""
        } else {
            ""
        };
        inner.push_str(&format!(
            "<line x1=\"{x1:.1}\" y1=\"{y:.1}\" x2=\"{x2:.1}\" y2=\"{y:.1}\" stroke=\"#{:06x}\" stroke-width=\"1.5\"{dash}/>",
            t.accent
        ));
        inner.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"Inter, sans-serif\" font-size=\"11.5\" fill=\"#{:06x}\">{}</text>",
            (x1 + x2) * 0.5,
            y - 6.0,
            t.text,
            xml_esc(&msg.text)
        ));
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_wireframe_svg(wspec: &WireframeSpec, t: &BlockTheme) -> (String, f32, f32) {
    let w = 440.0;
    let h = (58.0 + wspec.sections.len().max(1) as f32 * 54.0).max(160.0);
    let mut inner = format!(
        "<text x=\"18\" y=\"28\" font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
        t.text,
        xml_esc(&wspec.title)
    );
    for (i, sec) in wspec.sections.iter().enumerate() {
        let y = 44.0 + i as f32 * 54.0;
        inner.push_str(&format!(
            "<rect x=\"16\" y=\"{y:.1}\" width=\"{:.1}\" height=\"44\" rx=\"8\" fill=\"#{:06x}\" stroke=\"#{:06x}\"/>",
            w - 32.0, t.raised, t.border
        ));
        let label = if sec.title.is_empty() {
            sec.kind.clone()
        } else {
            format!("{}: {}", sec.kind, sec.title)
        };
        inner.push_str(&format!(
            "<text x=\"28\" y=\"{:.1}\" font-family=\"Inter, sans-serif\" font-size=\"12\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
            y + 20.0, t.text, xml_esc(&label)
        ));
        if !sec.items.is_empty() {
            inner.push_str(&format!(
                "<text x=\"28\" y=\"{:.1}\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{:06x}\">{}</text>",
                y + 36.0, t.muted, xml_esc(&sec.items.join(" · "))
            ));
        }
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_files_svg(fspec: &FilesSpec, t: &BlockTheme) -> (String, f32, f32) {
    let w = 420.0;
    let head = if fspec.title.is_empty() && fspec.path.is_empty() {
        16.0
    } else {
        44.0
    };
    let h = (head + fspec.entries.len().max(1) as f32 * 26.0 + 16.0).max(96.0);
    let mut inner = String::new();
    if head > 20.0 {
        let label = if fspec.title.is_empty() {
            &fspec.path
        } else {
            &fspec.title
        };
        inner.push_str(&format!(
            "<text x=\"18\" y=\"28\" font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
            t.text, xml_esc(label)
        ));
    }
    for (i, entry) in fspec.entries.iter().enumerate() {
        let y = head + i as f32 * 26.0 + 14.0;
        let x = 18.0 + entry.depth as f32 * 18.0;
        let color = if entry.is_dir { t.accent } else { t.text };
        let prefix = if entry.is_dir { "▸ " } else { "• " };
        inner.push_str(&format!(
            "<text x=\"{x:.1}\" y=\"{y:.1}\" font-family=\"Inter, sans-serif\" font-size=\"12\" fill=\"#{color:06x}\">{prefix}{}</text>",
            xml_esc(&entry.name)
        ));
        if !entry.meta.is_empty() {
            inner.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{y:.1}\" text-anchor=\"end\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{:06x}\">{}</text>",
                w - 18.0, t.muted, xml_esc(&entry.meta)
            ));
        }
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_pitch_svg(pspec: &PitchSpec, active_index: usize, t: &BlockTheme) -> (String, f32, f32) {
    let idx = active_index.min(pspec.slides.len().saturating_sub(1));
    let slide = &pspec.slides[idx];
    let w = 480.0;
    let h = (82.0 + slide.bullets.len().max(1) as f32 * 24.0).max(150.0);
    let mut inner = format!(
        "<text x=\"20\" y=\"30\" font-family=\"Inter, sans-serif\" font-size=\"14\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
        t.text,
        xml_esc(&slide.title)
    );
    inner.push_str(&format!(
        "<text x=\"{:.1}\" y=\"30\" text-anchor=\"end\" font-family=\"Inter, sans-serif\" font-size=\"11\" fill=\"#{:06x}\">{}/{}</text>",
        w - 20.0, t.muted, idx + 1, pspec.slides.len()
    ));
    for (i, bullet) in slide.bullets.iter().enumerate() {
        let y = 60.0 + i as f32 * 24.0;
        inner.push_str(&format!(
            "<text x=\"24\" y=\"{y:.1}\" font-family=\"Inter, sans-serif\" font-size=\"12.5\" fill=\"#{:06x}\">• {}</text>",
            t.text, xml_esc(bullet)
        ));
    }
    (svg_wrap(w, h, t, &inner), w, h)
}

fn render_editor_svg(espec: &EditorSpec, t: &BlockTheme) -> (String, f32, f32) {
    let w = 420.0;
    let h = (56.0 + espec.rows.len().max(1) as f32 * 26.0).max(110.0);
    let mut inner = format!(
        "<text x=\"18\" y=\"28\" font-family=\"Inter, sans-serif\" font-size=\"13\" font-weight=\"600\" fill=\"#{:06x}\">{}</text>",
        t.text,
        xml_esc(&espec.title)
    );
    for (i, (k, v, checked)) in espec.rows.iter().enumerate() {
        let y = 52.0 + i as f32 * 26.0;
        let mark = if *checked { "✓ " } else { "" };
        inner.push_str(&format!(
            "<text x=\"18\" y=\"{y:.1}\" font-family=\"Inter, sans-serif\" font-size=\"12\" fill=\"#{:06x}\">{mark}{}</text>",
            t.text, xml_esc(k)
        ));
        if !v.is_empty() {
            inner.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{y:.1}\" text-anchor=\"end\" font-family=\"Inter, sans-serif\" font-size=\"12\" fill=\"#{:06x}\">{}</text>",
                w - 18.0, t.muted, xml_esc(v)
            ));
        }
    }
    (svg_wrap(w, h, t, &inner), w, h)
}
