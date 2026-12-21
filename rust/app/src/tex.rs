//! Native port of `src/core/tex.js` LaTeX math parser, HTML serializer,
//! Markdown math segment extractor, Unicode fallback, and 2D SVG equation renderer.
use std::collections::BTreeMap;

fn symbol_map() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("alpha", "α"),
        ("beta", "β"),
        ("gamma", "γ"),
        ("delta", "δ"),
        ("epsilon", "ϵ"),
        ("varepsilon", "ε"),
        ("zeta", "ζ"),
        ("eta", "η"),
        ("theta", "θ"),
        ("vartheta", "ϑ"),
        ("iota", "ι"),
        ("kappa", "κ"),
        ("lambda", "λ"),
        ("mu", "μ"),
        ("nu", "ν"),
        ("xi", "ξ"),
        ("pi", "π"),
        ("varpi", "ϖ"),
        ("rho", "ρ"),
        ("varrho", "ϱ"),
        ("sigma", "σ"),
        ("varsigma", "ς"),
        ("tau", "τ"),
        ("upsilon", "υ"),
        ("phi", "ϕ"),
        ("varphi", "φ"),
        ("chi", "χ"),
        ("psi", "ψ"),
        ("omega", "ω"),
        ("Gamma", "Γ"),
        ("Delta", "Δ"),
        ("Theta", "Θ"),
        ("Lambda", "Λ"),
        ("Xi", "Ξ"),
        ("Pi", "Π"),
        ("Sigma", "Σ"),
        ("Upsilon", "Υ"),
        ("Phi", "Φ"),
        ("Psi", "Ψ"),
        ("Omega", "Ω"),
        ("infty", "∞"),
        ("partial", "∂"),
        ("nabla", "∇"),
        ("forall", "∀"),
        ("exists", "∃"),
        ("nexists", "∄"),
        ("emptyset", "∅"),
        ("varnothing", "∅"),
        ("hbar", "ℏ"),
        ("ell", "ℓ"),
        ("Re", "ℜ"),
        ("Im", "ℑ"),
        ("aleph", "ℵ"),
        ("prime", "′"),
        ("degree", "°"),
        ("angle", "∠"),
        ("triangle", "△"),
        ("square", "□"),
        ("checkmark", "✓"),
        ("ldots", "…"),
        ("cdots", "⋯"),
        ("vdots", "⋮"),
        ("ddots", "⋱"),
        ("dots", "…"),
        ("langle", "⟨"),
        ("rangle", "⟩"),
        ("lfloor", "⌊"),
        ("rfloor", "⌋"),
        ("lceil", "⌈"),
        ("rceil", "⌉"),
        ("lvert", "|"),
        ("rvert", "|"),
        ("vert", "|"),
        ("Vert", "‖"),
        ("lbrace", "{"),
        ("rbrace", "}"),
        ("backslash", "∖"),
        ("quad", "\u{2003}"),
        ("qquad", "\u{2003}\u{2003}"),
        (",", "\u{2009}"),
        (":", "\u{2005}"),
        (";", "\u{2005}"),
        (">", "\u{2005}"),
        ("!", ""),
        (" ", " "),
        ("{", "{"),
        ("}", "}"),
        ("%", "%"),
        ("$", "$"),
        ("#", "#"),
        ("&", "&amp;"),
        ("_", "_"),
        ("|", "‖"),
    ])
}

fn is_greek(name: &str) -> bool {
    matches!(
        name,
        "alpha"
            | "beta"
            | "gamma"
            | "delta"
            | "epsilon"
            | "varepsilon"
            | "zeta"
            | "eta"
            | "theta"
            | "vartheta"
            | "iota"
            | "kappa"
            | "lambda"
            | "mu"
            | "nu"
            | "xi"
            | "pi"
            | "varpi"
            | "rho"
            | "varrho"
            | "sigma"
            | "varsigma"
            | "tau"
            | "upsilon"
            | "phi"
            | "varphi"
            | "chi"
            | "psi"
            | "omega"
    )
}

fn is_opener(name: &str) -> bool {
    matches!(name, "langle" | "lfloor" | "lceil" | "lbrace" | "{")
}

fn relation_map(name: &str) -> Option<&'static str> {
    Some(match name {
        "times" => "×",
        "cdot" => "·",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "ast" => "∗",
        "star" => "⋆",
        "circ" => "∘",
        "bullet" => "•",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ll" => "≪",
        "gg" => "≫",
        "ne" | "neq" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "cong" => "≅",
        "sim" => "∼",
        "simeq" => "≃",
        "propto" => "∝",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "longrightarrow" => "⟶",
        "longleftarrow" => "⟵",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "setminus" => "∖",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "neg" | "lnot" => "¬",
        "perp" => "⊥",
        "parallel" => "∥",
        "mid" => "∣",
        "nmid" => "∤",
        "models" => "⊨",
        "vdash" => "⊢",
        _ => return None,
    })
}

fn is_rel_symbol(sym: &str) -> bool {
    matches!(
        sym,
        "=" | "&lt;"
            | "&gt;"
            | "≤"
            | "≥"
            | "≪"
            | "≫"
            | "≠"
            | "≈"
            | "≡"
            | "≅"
            | "∼"
            | "≃"
            | "∝"
            | "→"
            | "←"
            | "↔"
            | "⇒"
            | "⇐"
            | "⇔"
            | "↦"
            | "⟶"
            | "⟵"
            | "↑"
            | "↓"
            | "∈"
            | "∉"
            | "∋"
            | "⊂"
            | "⊆"
            | "⊃"
            | "⊇"
            | "∥"
            | "∣"
            | "∤"
            | "⊨"
            | "⊢"
            | ":"
    )
}

fn big_op(name: &str) -> Option<(&'static str, bool)> {
    Some(match name {
        "sum" => ("∑", false),
        "prod" => ("∏", false),
        "coprod" => ("∐", false),
        "bigcup" => ("⋃", false),
        "bigcap" => ("⋂", false),
        "bigoplus" => ("⨁", false),
        "bigotimes" => ("⨂", false),
        "int" => ("∫", true),
        "iint" => ("∬", true),
        "iiint" => ("∭", true),
        "oint" => ("∮", true),
        _ => return None,
    })
}

fn is_function(name: &str) -> bool {
    matches!(
        name,
        "sin"
            | "cos"
            | "tan"
            | "cot"
            | "sec"
            | "csc"
            | "arcsin"
            | "arccos"
            | "arctan"
            | "sinh"
            | "cosh"
            | "tanh"
            | "coth"
            | "log"
            | "ln"
            | "lg"
            | "exp"
            | "lim"
            | "liminf"
            | "limsup"
            | "max"
            | "min"
            | "sup"
            | "inf"
            | "det"
            | "deg"
            | "gcd"
            | "lcm"
            | "mod"
            | "bmod"
            | "arg"
            | "argmax"
            | "argmin"
            | "dim"
            | "ker"
            | "hom"
            | "Pr"
            | "sgn"
            | "tr"
            | "rank"
    )
}

fn is_limit_fn(name: &str) -> bool {
    matches!(
        name,
        "lim" | "liminf" | "limsup" | "max" | "min" | "sup" | "inf" | "argmax" | "argmin"
    )
}

fn is_text_cmd(name: &str) -> bool {
    matches!(
        name,
        "text"
            | "textrm"
            | "textbf"
            | "textit"
            | "textsf"
            | "texttt"
            | "mathrm"
            | "mathbf"
            | "mathit"
            | "mathsf"
            | "mathtt"
            | "mathcal"
            | "mathbb"
            | "mathfrak"
            | "operatorname"
            | "mbox"
            | "hbox"
            | "boldsymbol"
            | "bm"
    )
}

fn is_silent_cmd(name: &str) -> bool {
    matches!(
        name,
        "big"
            | "Big"
            | "bigg"
            | "Bigg"
            | "bigl"
            | "bigr"
            | "Bigl"
            | "Bigr"
            | "biggl"
            | "biggr"
            | "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "limits"
            | "nolimits"
            | "middle"
            | "nonumber"
            | "notag"
    )
}

fn accent_info(name: &str) -> Option<(&'static str, Option<&'static str>)> {
    Some(match name {
        "vec" => ("\u{20d7}", Some("→")),
        "hat" | "widehat" => ("\u{0302}", Some("ˆ")),
        "bar" => ("\u{0304}", None),
        "overline" => ("\u{0305}", None),
        "dot" => ("\u{0307}", Some("˙")),
        "ddot" => ("\u{0308}", Some("¨")),
        "tilde" | "widetilde" => ("\u{0303}", Some("˜")),
        _ => return None,
    })
}

fn ascii_operator(c: char) -> Option<&'static str> {
    Some(match c {
        '=' => "=",
        '<' => "&lt;",
        '>' => "&gt;",
        '+' => "+",
        '-' => "−",
        '*' => "∗",
        '±' => "±",
        '×' => "×",
        '÷' => "÷",
        '≤' => "≤",
        '≥' => "≥",
        '≠' => "≠",
        '≈' => "≈",
        '→' => "→",
        _ => return None,
    })
}

fn double_struck(c: char) -> Option<&'static str> {
    Some(match c {
        'R' => "ℝ",
        'N' => "ℕ",
        'Z' => "ℤ",
        'Q' => "ℚ",
        'C' => "ℂ",
        'P' => "ℙ",
        'E' => "𝔼",
        _ => return None,
    })
}

fn delim_class(token: &str) -> Option<&'static str> {
    Some(match token {
        "(" => "paren-l",
        ")" => "paren-r",
        "[" => "bracket-l",
        "]" => "bracket-r",
        "\\{" | "\\lbrace" => "brace-l",
        "\\}" | "\\rbrace" => "brace-r",
        "|" | "\\vert" | "\\lvert" | "\\rvert" => "bar",
        "\\|" | "\\Vert" | "\\lVert" | "\\rVert" => "dbar",
        "\\langle" => "angle-l",
        "\\rangle" => "angle-r",
        "." => "",
        _ => return None,
    })
}

fn env_delims(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "pmatrix" => ("paren-l", "paren-r"),
        "bmatrix" => ("bracket-l", "bracket-r"),
        "Bmatrix" => ("brace-l", "brace-r"),
        "vmatrix" => ("bar", "bar"),
        "Vmatrix" => ("dbar", "dbar"),
        "cases" => ("brace-l", ""),
        _ => return None,
    })
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_ascii_letter(b: u8) -> bool {
    b.is_ascii_alphabetic()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prev {
    Start,
    Op,
    Open,
    Ord,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    display: bool,
    prev: Prev,
    symbols: BTreeMap<&'static str, &'static str>,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, display: bool) -> Self {
        Self {
            s: source.as_bytes(),
            i: 0,
            display,
            prev: Prev::Start,
            symbols: symbol_map(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn next_char(&mut self) -> Option<char> {
        if self.i >= self.s.len() {
            return None;
        }
        let rest = std::str::from_utf8(&self.s[self.i..]).ok()?;
        let ch = rest.chars().next()?;
        self.i += ch.len_utf8();
        Some(ch)
    }

    fn at_word(&self, word: &str) -> bool {
        let rest = &self.s[self.i..];
        if !rest.starts_with(word.as_bytes()) {
            return false;
        }
        !rest.get(word.len()).copied().is_some_and(is_ascii_letter)
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(b' ') {
            self.i += 1;
        }
    }

    fn operator(&mut self, sym: &str) -> String {
        let unary = matches!(sym, "+" | "−" | "±" | "∓")
            && matches!(self.prev, Prev::Start | Prev::Op | Prev::Open);
        self.prev = Prev::Op;
        let cls = if unary {
            " is-unary"
        } else if is_rel_symbol(sym) {
            " is-rel"
        } else {
            ""
        };
        format!("<span class=\"mo{cls}\">{sym}</span>")
    }

    fn delimiter_html(&self, token: &str) -> String {
        if let Some(kind) = delim_class(token) {
            if kind.is_empty() {
                return String::new();
            }
            return format!("<span class=\"mdl is-{kind}\"></span>");
        }
        let name = token.strip_prefix('\\').unwrap_or(token);
        let body = if token.starts_with('\\') {
            self.symbols
                .get(name)
                .copied()
                .map(str::to_owned)
                .unwrap_or_else(|| escape_html(name))
        } else {
            escape_html(token)
        };
        format!("<span class=\"mdg\">{body}</span>")
    }

    fn fence(&self, open: &str, inner: &str, close: &str) -> String {
        let l = if open.is_empty() {
            String::new()
        } else {
            format!("<span class=\"mdl is-{open}\"></span>")
        };
        let r = if close.is_empty() {
            String::new()
        } else {
            format!("<span class=\"mdl is-{close}\"></span>")
        };
        format!("<span class=\"mdel\">{l}<span class=\"mdel-in\">{inner}</span>{r}</span>")
    }

    fn read_delimiter(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some(b'\\') {
            return self
                .next_char()
                .map(|c| c.to_string())
                .unwrap_or_else(|| ".".into());
        }
        let start = self.i;
        let mut j = self.i + 1;
        if self.s.get(j).copied().is_some_and(is_ascii_letter) {
            while self.s.get(j).copied().is_some_and(is_ascii_letter) {
                j += 1;
            }
        } else if j < self.s.len() {
            j += 1;
        }
        self.i = j;
        String::from_utf8_lossy(&self.s[start..j]).into_owned()
    }

    fn raw(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some(b'{') {
            return self.next_char().map(|c| c.to_string()).unwrap_or_default();
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 0usize;
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 {
                        let out = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
                        self.i += 1;
                        return out;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..]).into_owned()
    }

    fn arg(&mut self) -> String {
        self.skip_spaces();
        if self.i >= self.s.len() {
            return String::new();
        }
        if self.peek() == Some(b'{') {
            self.i += 1;
            return self.seq(Some(b'}'), None);
        }
        self.atom()
    }

    fn scripts(&mut self, base: String) -> String {
        let mut sup: Option<String> = None;
        let mut sub: Option<String> = None;
        while matches!(self.peek(), Some(b'^' | b'_')) {
            let up = self.peek() == Some(b'^');
            if (up && sup.is_some()) || (!up && sub.is_some()) {
                break;
            }
            self.i += 1;
            self.prev = Prev::Start;
            let body = self.arg();
            if up {
                sup = Some(body);
            } else {
                sub = Some(body);
            }
            self.skip_spaces();
        }
        self.prev = Prev::Ord;
        if self.display
            && (base.starts_with("<span class=\"mop")
                || base.starts_with("<span class=\"mn is-lim"))
            && !base.contains("is-int")
        {
            let slot = |cls: &str, body: Option<&str>, twin: Option<&str>| -> String {
                if let Some(b) = body {
                    format!("<span class=\"{cls}\">{b}</span>")
                } else {
                    let t = twin.unwrap_or("");
                    format!(
                        "<span class=\"{cls}\" style=\"visibility:hidden\" aria-hidden=\"true\">{t}</span>"
                    )
                }
            };
            return format!(
                "<span class=\"mlim\">{}<span class=\"mlim-o\">{base}</span>{}</span>",
                slot("mlim-t", sup.as_deref(), sub.as_deref()),
                slot("mlim-b", sub.as_deref(), sup.as_deref())
            );
        }
        match (sup, sub) {
            (Some(s), Some(b)) => format!(
                "{base}<span class=\"mss{}\"><span>{s}</span><span>{b}</span></span>",
                if base.contains("is-int") {
                    " is-int"
                } else {
                    ""
                }
            ),
            (Some(s), None) => format!("{base}<sup>{s}</sup>"),
            (None, Some(b)) => format!("{base}<sub>{b}</sub>"),
            (None, None) => base,
        }
    }

    fn seq(&mut self, stop: Option<u8>, halt: Option<&dyn Fn(&Self) -> bool>) -> String {
        let mut out = String::new();
        let mut base = String::new();
        self.prev = Prev::Start;
        while self.i < self.s.len() {
            if stop.is_some_and(|b| self.peek() == Some(b)) {
                self.i += 1;
                break;
            }
            if halt.is_some_and(|f| f(self)) {
                break;
            }
            if matches!(self.peek(), Some(b'^' | b'_')) {
                base = self.scripts(base);
                continue;
            }
            let next = self.atom();
            if next.is_empty() {
                continue;
            }
            out.push_str(&base);
            base = next;
        }
        self.prev = Prev::Ord;
        out.push_str(&base);
        out
    }

    fn environment(&mut self, name: &str) -> String {
        if name == "array" || name == "alignedat" {
            let _ = self.raw();
        }
        let mut rows: Vec<Vec<String>> = vec![Vec::new()];
        let halt = |q: &Self| {
            q.peek() == Some(b'&') || q.s[q.i..].starts_with(b"\\\\") || q.at_word("\\end")
        };
        while self.i < self.s.len() {
            let cell = self.seq(None, Some(&halt));
            rows.last_mut().unwrap().push(cell);
            if self.peek() == Some(b'&') {
                self.i += 1;
                continue;
            }
            if self.s[self.i..].starts_with(b"\\\\") {
                self.i += 2;
                rows.push(Vec::new());
                continue;
            }
            if self.at_word("\\end") {
                self.i += 4;
                let _ = self.raw();
            }
            break;
        }
        while rows.len() > 1 && rows.last().unwrap().iter().all(|c| c.is_empty()) {
            rows.pop();
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        let kind = if name.starts_with("align") || name == "split" || name == "eqnarray" {
            " is-align"
        } else if name == "cases" {
            " is-cases"
        } else {
            ""
        };
        let mut cells_html = String::new();
        for row in &rows {
            for k in 0..cols {
                let c = row.get(k).map(String::as_str).unwrap_or("");
                if kind == " is-align" {
                    let align = if k % 2 == 1 { "is-l" } else { "is-r" };
                    cells_html.push_str(&format!("<span class=\"{align}\">{c}</span>"));
                } else {
                    cells_html.push_str(&format!("<span>{c}</span>"));
                }
            }
        }
        let grid = format!("<span class=\"mgrid{kind}\" style=\"--c:{cols}\">{cells_html}</span>");
        self.prev = Prev::Ord;
        if let Some((open, close)) = env_delims(name) {
            self.fence(open, &grid, close)
        } else {
            grid
        }
    }

    fn command(&mut self) -> String {
        self.i += 1;
        let start = self.i;
        let mut j = start;
        if self.s.get(j).copied().is_some_and(is_ascii_letter) {
            while self.s.get(j).copied().is_some_and(is_ascii_letter) {
                j += 1;
            }
        } else if j < self.s.len() {
            j += 1;
        }
        self.i = j;
        let name = String::from_utf8_lossy(&self.s[start..j]).into_owned();
        let name = name.as_str();

        if matches!(name, "frac" | "dfrac" | "tfrac" | "cfrac") {
            let top = self.arg();
            let bottom = self.arg();
            self.prev = Prev::Ord;
            return format!("<span class=\"mf\"><span>{top}</span><span>{bottom}</span></span>");
        }
        if name == "binom" {
            let top = self.arg();
            let bottom = self.arg();
            self.prev = Prev::Ord;
            return self.fence(
                "paren-l",
                &format!(
                    "<span class=\"mf is-bare\"><span>{top}</span><span>{bottom}</span></span>"
                ),
                "paren-r",
            );
        }
        if name == "sqrt" {
            let mut index = String::new();
            if self.peek() == Some(b'[') {
                let rest = &self.s[self.i + 1..];
                if let Some(pos) = rest.iter().position(|&b| b == b']') {
                    let sub = String::from_utf8_lossy(&rest[..pos]).into_owned();
                    index = render_html(&sub, false);
                    self.i += 1 + pos + 1;
                } else {
                    let sub = String::from_utf8_lossy(rest).into_owned();
                    index = render_html(&sub, false);
                    self.i = self.s.len();
                }
            }
            let body = self.arg();
            self.prev = Prev::Ord;
            let idx_html = if index.is_empty() {
                String::new()
            } else {
                format!("<sup class=\"mx\">{index}</sup>")
            };
            return format!(
                "{idx_html}<span class=\"ms\"><span class=\"ms-in\">{body}</span></span>"
            );
        }
        if name == "left" {
            let open = self.read_delimiter();
            let halt = |q: &Self| q.at_word("\\right");
            let inner = self.seq(None, Some(&halt));
            let close = if self.at_word("\\right") {
                self.i += 6;
                self.read_delimiter()
            } else {
                ".".into()
            };
            self.prev = Prev::Ord;
            return format!(
                "<span class=\"mdel\">{}<span class=\"mdel-in\">{inner}</span>{}</span>",
                self.delimiter_html(&open),
                self.delimiter_html(&close)
            );
        }
        if name == "right" {
            let _ = self.read_delimiter();
            return String::new();
        }
        if is_text_cmd(name) {
            let body = self.raw();
            self.prev = Prev::Ord;
            if name == "mathbb" {
                return body
                    .chars()
                    .map(|c| {
                        double_struck(c)
                            .map(str::to_owned)
                            .unwrap_or_else(|| escape_html(&c.to_string()))
                    })
                    .collect();
            }
            let html = if name.starts_with("text") || name == "mbox" || name == "hbox" {
                escape_html(&body)
            } else {
                render_html(&body, false)
            };
            let bold = if name.contains("bf") || name.contains("bold") || name == "bm" {
                " is-bold"
            } else {
                ""
            };
            return format!("<span class=\"mt{bold}\">{html}</span>");
        }
        if name == "begin" {
            let env = self.raw();
            return self.environment(&env);
        }
        if name == "end" {
            let _ = self.raw();
            return String::new();
        }
        if matches!(name, "\\" | "newline" | "cr") {
            self.prev = Prev::Start;
            return "<br>".into();
        }
        if is_silent_cmd(name) {
            if self.peek() == Some(b'.') {
                self.i += 1;
            }
            return String::new();
        }
        if let Some((comb, spacing)) = accent_info(name) {
            let body = self.arg();
            self.prev = Prev::Ord;
            if name != "vec" && !name.starts_with("wide") && name != "overline" {
                let inner_chars: Vec<char> = body.chars().collect();
                if inner_chars.len() == 1 && !matches!(inner_chars[0], '<' | '&') {
                    return format!("{}{comb}", inner_chars[0]);
                }
                if body.starts_with("<i>") && body.ends_with("</i>") {
                    let mid = &body[3..body.len() - 4];
                    if mid.chars().count() == 1 && !mid.contains('<') {
                        return format!("<i>{mid}{comb}</i>");
                    }
                }
            }
            if matches!(name, "bar" | "overline") {
                return format!("<span class=\"ma is-bar\">{body}</span>");
            }
            let vec_cls = if name == "vec" { " is-vec" } else { "" };
            let attr = spacing.unwrap_or("");
            return format!("<span class=\"ma{vec_cls}\" data-a=\"{attr}\">{body}</span>");
        }
        if let Some((glyph, is_int)) = big_op(name) {
            self.prev = Prev::Op;
            let disp = if self.display { " is-display" } else { "" };
            let int_cls = if is_int { " is-int" } else { "" };
            return format!("<span class=\"mop{disp}{int_cls}\">{glyph}</span>");
        }
        if let Some(rel) = relation_map(name) {
            return self.operator(rel);
        }
        if let Some(&sym) = self.symbols.get(name) {
            if sym.chars().all(|c| c.is_whitespace()) {
                return sym.to_owned();
            }
            self.prev = if is_opener(name) {
                Prev::Open
            } else {
                Prev::Ord
            };
            return if is_greek(name) {
                format!("<i>{sym}</i>")
            } else {
                sym.to_owned()
            };
        }
        if is_function(name) {
            self.prev = Prev::Op;
            let lim = if is_limit_fn(name) { " is-lim" } else { "" };
            return format!("<span class=\"mn{lim}\">{name}</span>");
        }
        self.prev = Prev::Ord;
        escape_html(name)
    }

    fn atom(&mut self) -> String {
        let Some(b) = self.peek() else {
            return String::new();
        };
        if b == b'\\' {
            return self.command();
        }
        if b == b'{' {
            self.i += 1;
            return self.seq(Some(b'}'), None);
        }
        if b == b'}' {
            self.i += 1;
            return String::new();
        }
        if b == b'^' || b == b'_' {
            return self.scripts(String::new());
        }
        if b == b'&' {
            self.i += 1;
            self.prev = Prev::Start;
            return "<span class=\"mg\"></span>".into();
        }
        if matches!(b, b' ' | b'\n' | b'\t' | b'~') {
            self.i += 1;
            return if b == b'~' { " ".into() } else { String::new() };
        }
        let ch = self.next_char().unwrap_or(' ');
        if let Some(op) = ascii_operator(ch) {
            return self.operator(op);
        }
        if ch.is_ascii_alphabetic() {
            self.prev = Prev::Ord;
            return format!("<i>{ch}</i>");
        }
        if ch == '\'' {
            self.prev = Prev::Ord;
            return "′".into();
        }
        self.prev = match ch {
            '(' | '[' | ',' => Prev::Open,
            ';' => Prev::Op,
            _ => Prev::Ord,
        };
        escape_html(&ch.to_string())
    }
}

/// Exact port of `window.Tex.render(source, { display })`.
pub fn render_html(source: &str, display: bool) -> String {
    let mut parser = Parser::new(source, display);
    parser.seq(None, None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathSegment {
    Text(String),
    Inline(String),
    Display(String),
}

/// Extract inline (`$...$`, `\(...\)`) and display (`$$...$$`, `\[...\]`) math segments,
/// preserving code spans `` `...` ``, escaped `\$`, and currency like `$100 and $200`.
pub fn extract_math_segments(text: &str) -> Vec<MathSegment> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut i = 0usize;

    let flush_text = |buf: &mut String, out: &mut Vec<MathSegment>| {
        if !buf.is_empty() {
            out.push(MathSegment::Text(std::mem::take(buf)));
        }
    };

    while i < bytes.len() {
        // Inline code span `...`
        if bytes[i] == b'`' {
            let mut ticks = 0usize;
            while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            if let Some(rel_end) = text[i + ticks..].find(&"`".repeat(ticks)) {
                let end = i + ticks + rel_end + ticks;
                buf.push_str(&text[i..end]);
                i = end;
                continue;
            }
            buf.push_str(&text[i..i + ticks]);
            i += ticks;
            continue;
        }
        // Escaped character \$ etc.
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'('
                && let Some(rel) = text[i + 2..].find("\\)")
            {
                let expr = text[i + 2..i + 2 + rel].trim();
                if !expr.is_empty() {
                    flush_text(&mut buf, &mut out);
                    out.push(MathSegment::Inline(expr.to_owned()));
                    i = i + 2 + rel + 2;
                    continue;
                }
            }
            if next == b'['
                && let Some(rel) = text[i + 2..].find("\\]")
            {
                let expr = text[i + 2..i + 2 + rel].trim();
                if !expr.is_empty() {
                    flush_text(&mut buf, &mut out);
                    out.push(MathSegment::Display(expr.to_owned()));
                    i = i + 2 + rel + 2;
                    continue;
                }
            }
            let ch = text[i + 1..].chars().next().unwrap();
            buf.push('\\');
            buf.push(ch);
            i += 1 + ch.len_utf8();
            continue;
        }
        // Display math $$...$$
        if bytes[i..].starts_with(b"$$")
            && let Some(rel) = text[i + 2..].find("$$")
        {
            let expr = text[i + 2..i + 2 + rel].trim();
            if !expr.is_empty() {
                flush_text(&mut buf, &mut out);
                out.push(MathSegment::Display(expr.to_owned()));
                i = i + 2 + rel + 2;
                continue;
            }
        }
        // Inline math $...$ with currency guard
        if bytes[i] == b'$' && !bytes[i..].starts_with(b"$$") {
            let after_open = bytes.get(i + 1).copied();
            let open_ok = after_open.is_some_and(|b| !b.is_ascii_whitespace());
            if open_ok && let Some(close) = find_inline_dollar_close(text, i + 1) {
                let inner = &text[i + 1..close];
                let looks_currency = inner.chars().next().is_some_and(|c| c.is_ascii_digit())
                    && !inner.contains('\\')
                    && !inner.contains('^')
                    && !inner.contains('_')
                    && !inner.contains('=')
                    && inner.chars().any(|c| c.is_whitespace());
                if !looks_currency && !inner.trim().is_empty() {
                    flush_text(&mut buf, &mut out);
                    out.push(MathSegment::Inline(inner.to_owned()));
                    i = close + 1;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush_text(&mut buf, &mut out);
    out
}

fn find_inline_dollar_close(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            return None;
        }
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'$' {
            let prev = bytes[i - 1];
            let next = bytes.get(i + 1).copied();
            if !prev.is_ascii_whitespace() && next != Some(b'$') {
                return Some(i);
            }
            return None;
        }
        i += 1;
    }
    None
}

/// Readable Unicode text fallback for inline/accessibility rendering.
pub fn render_unicode(source: &str) -> String {
    let html = render_html(source, false);
    strip_tags_to_unicode(&html)
}

fn strip_tags_to_unicode(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            if tag_buf == "br" {
                out.push('\n');
            }
            continue;
        }
        if in_tag {
            tag_buf.push(ch);
        } else {
            out.push(ch);
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
}

/// Self-contained 2D SVG equation renderer for GPUI (`cx.svg_renderer().render_single_frame`).
pub fn render_svg(source: &str, display: bool, fg_rgb: u32, font_px: f32) -> (String, f32, f32) {
    let mut svg_parser = SvgParser::new(source, font_px);
    let node = svg_parser.parse_seq(None);
    let box_node = node.layout(font_px, display);
    let pad_x = if display { 12.0 } else { 4.0 };
    let pad_y = if display { 8.0 } else { 2.0 };
    let w = (box_node.w + pad_x * 2.0).max(12.0);
    let h = (box_node.h + pad_y * 2.0).max(font_px * 1.4);
    let mut body = String::new();
    box_node.draw(pad_x, pad_y + box_node.ascent, fg_rgb, &mut body);
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.1}\" height=\"{h:.1}\" viewBox=\"0 0 {w:.1} {h:.1}\">{body}</svg>"
    );
    (svg, w, h)
}

#[derive(Clone, Debug)]
enum MathNode {
    Row(Vec<MathNode>),
    Text {
        text: String,
        italic: bool,
        scale: f32,
    },
    Frac {
        num: Box<MathNode>,
        den: Box<MathNode>,
    },
    Sqrt {
        index: Option<Box<MathNode>>,
        body: Box<MathNode>,
    },
    Script {
        base: Box<MathNode>,
        sup: Option<Box<MathNode>>,
        sub: Option<Box<MathNode>>,
    },
    Fence {
        open: String,
        inner: Box<MathNode>,
        close: String,
    },
    Grid {
        rows: Vec<Vec<MathNode>>,
    },
}

type DrawFn = Box<dyn Fn(f32, f32, u32, &mut String)>;

struct LayoutBox {
    w: f32,
    h: f32,
    ascent: f32,
    draw_fn: DrawFn,
}

impl LayoutBox {
    fn draw(&self, x: f32, baseline: f32, fg: u32, out: &mut String) {
        (self.draw_fn)(x, baseline, fg, out);
    }
}

impl MathNode {
    fn layout(self, font_px: f32, _display: bool) -> LayoutBox {
        match self {
            MathNode::Text {
                text,
                italic,
                scale,
            } => {
                let sz = font_px * scale;
                let char_w = sz * 0.56;
                let w = (text.chars().count() as f32 * char_w).max(sz * 0.3);
                let ascent = sz * 0.82;
                let h = sz * 1.2;
                let escaped = escape_html(&text);
                let style = if italic { " font-style=\"italic\"" } else { "" };
                LayoutBox {
                    w,
                    h,
                    ascent,
                    draw_fn: Box::new(move |x, base, fg, out| {
                        out.push_str(&format!(
                            "<text x=\"{x:.1}\" y=\"{base:.1}\" font-family=\"Noto Serif, Georgia, serif\" font-size=\"{sz:.1}\"{style} fill=\"#{fg:06x}\">{escaped}</text>"
                        ));
                    }),
                }
            }
            MathNode::Row(items) => {
                let boxes: Vec<LayoutBox> = items
                    .into_iter()
                    .map(|n| n.layout(font_px, false))
                    .collect();
                let w: f32 = boxes.iter().map(|b| b.w).sum::<f32>()
                    + (boxes.len().saturating_sub(1) as f32) * 1.5;
                let max_asc = boxes.iter().map(|b| b.ascent).fold(font_px * 0.8, f32::max);
                let max_desc = boxes
                    .iter()
                    .map(|b| (b.h - b.ascent).max(0.0))
                    .fold(font_px * 0.25, f32::max);
                let h = max_asc + max_desc;
                LayoutBox {
                    w,
                    h,
                    ascent: max_asc,
                    draw_fn: Box::new(move |x, base, fg, out| {
                        let mut cx = x;
                        for b in &boxes {
                            b.draw(cx, base, fg, out);
                            cx += b.w + 1.5;
                        }
                    }),
                }
            }
            MathNode::Frac { num, den } => {
                let top = num.layout(font_px * 0.82, false);
                let bot = den.layout(font_px * 0.82, false);
                let w = top.w.max(bot.w) + 6.0;
                let gap = 3.0;
                let mid_offset = font_px * 0.32;
                let ascent = top.h + gap + mid_offset;
                let h = top.h + gap * 2.0 + bot.h + 2.0;
                LayoutBox {
                    w,
                    h,
                    ascent,
                    draw_fn: Box::new(move |x, base, fg, out| {
                        let bar_y = base - mid_offset;
                        out.push_str(&format!(
                            "<line x1=\"{x:.1}\" y1=\"{bar_y:.1}\" x2=\"{:.1}\" y2=\"{bar_y:.1}\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
                            x + w
                        ));
                        let tx = x + (w - top.w) * 0.5;
                        let ty = bar_y - gap - (top.h - top.ascent);
                        top.draw(tx, ty, fg, out);
                        let bx = x + (w - bot.w) * 0.5;
                        let by = bar_y + gap + bot.ascent;
                        bot.draw(bx, by, fg, out);
                    }),
                }
            }
            MathNode::Sqrt { index, body } => {
                let idx_box = index.map(|i| i.layout(font_px * 0.62, false));
                let body_box = body.layout(font_px, false);
                let idx_w = idx_box.as_ref().map(|b| b.w).unwrap_or(0.0);
                let rad_w = 10.0;
                let w = idx_w + rad_w + body_box.w + 4.0;
                let ascent = body_box.ascent + 4.0;
                let h = body_box.h + 6.0;
                LayoutBox {
                    w,
                    h,
                    ascent,
                    draw_fn: Box::new(move |x, base, fg, out| {
                        let top_y = base - body_box.ascent - 2.0;
                        let bot_y = base + (body_box.h - body_box.ascent);
                        let rx = x + idx_w;
                        if let Some(ib) = &idx_box {
                            ib.draw(x, top_y + ib.ascent + 1.0, fg, out);
                        }
                        out.push_str(&format!(
                            "<polyline points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
                            rx + 1.0,
                            (top_y + bot_y) * 0.55,
                            rx + rad_w * 0.45,
                            bot_y,
                            rx + rad_w,
                            top_y,
                            x + w,
                            top_y
                        ));
                        body_box.draw(rx + rad_w + 2.0, base, fg, out);
                    }),
                }
            }
            MathNode::Script { base, sup, sub } => {
                let b_box = base.layout(font_px, false);
                let sup_box = sup.map(|s| s.layout(font_px * 0.68, false));
                let sub_box = sub.map(|s| s.layout(font_px * 0.68, false));
                let sw = sup_box
                    .as_ref()
                    .map(|b| b.w)
                    .unwrap_or(0.0)
                    .max(sub_box.as_ref().map(|b| b.w).unwrap_or(0.0));
                let w = b_box.w + sw;
                let sup_lift = font_px * 0.42;
                let sub_drop = font_px * 0.28;
                let ascent = b_box
                    .ascent
                    .max(sup_box.as_ref().map(|s| sup_lift + s.ascent).unwrap_or(0.0));
                let descent = (b_box.h - b_box.ascent).max(
                    sub_box
                        .as_ref()
                        .map(|s| sub_drop + (s.h - s.ascent))
                        .unwrap_or(0.0),
                );
                LayoutBox {
                    w,
                    h: ascent + descent,
                    ascent,
                    draw_fn: Box::new(move |x, base_y, fg, out| {
                        b_box.draw(x, base_y, fg, out);
                        let sx = x + b_box.w;
                        if let Some(sb) = &sup_box {
                            sb.draw(sx, base_y - sup_lift, fg, out);
                        }
                        if let Some(sb) = &sub_box {
                            sb.draw(sx, base_y + sub_drop, fg, out);
                        }
                    }),
                }
            }
            MathNode::Fence { open, inner, close } => {
                let in_box = inner.layout(font_px, false);
                let lw = if open.is_empty() { 0.0 } else { 8.0 };
                let rw = if close.is_empty() { 0.0 } else { 8.0 };
                let w = lw + in_box.w + rw;
                let h = in_box.h;
                let ascent = in_box.ascent;
                LayoutBox {
                    w,
                    h,
                    ascent,
                    draw_fn: Box::new(move |x, base_y, fg, out| {
                        let top = base_y - ascent;
                        let bot = top + h;
                        if !open.is_empty() {
                            draw_fence_svg(&open, x, top, bot, lw, fg, out);
                        }
                        in_box.draw(x + lw, base_y, fg, out);
                        if !close.is_empty() {
                            draw_fence_svg(&close, x + lw + in_box.w, top, bot, rw, fg, out);
                        }
                    }),
                }
            }
            MathNode::Grid { rows } => {
                let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                let mut laid: Vec<Vec<LayoutBox>> = Vec::with_capacity(rows.len());
                let mut col_w = vec![0.0_f32; cols];
                let mut row_h = Vec::with_capacity(rows.len());
                for r in rows {
                    let mut lr = Vec::with_capacity(r.len());
                    let mut mh = font_px * 1.1;
                    for (ci, cell) in r.into_iter().enumerate() {
                        let b = cell.layout(font_px * 0.9, false);
                        col_w[ci] = col_w[ci].max(b.w);
                        mh = mh.max(b.h);
                        lr.push(b);
                    }
                    row_h.push(mh);
                    laid.push(lr);
                }
                let gap_x = 10.0;
                let gap_y = 4.0;
                let w: f32 = col_w.iter().sum::<f32>() + (cols.saturating_sub(1) as f32) * gap_x;
                let h: f32 =
                    row_h.iter().sum::<f32>() + (row_h.len().saturating_sub(1) as f32) * gap_y;
                let ascent = h * 0.5 + font_px * 0.35;
                LayoutBox {
                    w,
                    h,
                    ascent,
                    draw_fn: Box::new(move |x, base_y, fg, out| {
                        let mut cy = base_y - ascent;
                        for (ri, row) in laid.iter().enumerate() {
                            let rh = row_h[ri];
                            let mut cx = x;
                            for (ci, b) in row.iter().enumerate() {
                                let cw = col_w[ci];
                                b.draw(cx + (cw - b.w) * 0.5, cy + b.ascent, fg, out);
                                cx += cw + gap_x;
                            }
                            cy += rh + gap_y;
                        }
                    }),
                }
            }
        }
    }
}

fn draw_fence_svg(kind: &str, x: f32, top: f32, bot: f32, w: f32, fg: u32, out: &mut String) {
    let mid = (top + bot) * 0.5;
    match kind {
        "[" | "bracket-l" => out.push_str(&format!(
            "<path d=\"M {:.1},{top:.1} L {:.1},{top:.1} L {:.1},{bot:.1} L {:.1},{bot:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + w - 1.5, x + 2.0, x + 2.0, x + w - 1.5
        )),
        "]" | "bracket-r" => out.push_str(&format!(
            "<path d=\"M {:.1},{top:.1} L {:.1},{top:.1} L {:.1},{bot:.1} L {:.1},{bot:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + 1.5, x + w - 2.0, x + w - 2.0, x + 1.5
        )),
        "|" | "bar" => out.push_str(&format!(
            "<line x1=\"{:.1}\" y1=\"{top:.1}\" x2=\"{:.1}\" y2=\"{bot:.1}\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + w * 0.5, x + w * 0.5
        )),
        "(" | "paren-l" => out.push_str(&format!(
            "<path d=\"M {:.1},{top:.1} Q {:.1},{mid:.1} {:.1},{bot:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + w - 1.5, x + 0.5, x + w - 1.5
        )),
        ")" | "paren-r" => out.push_str(&format!(
            "<path d=\"M {:.1},{top:.1} Q {:.1},{mid:.1} {:.1},{bot:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + 1.5, x + w - 0.5, x + 1.5
        )),
        _ => out.push_str(&format!(
            "<path d=\"M {:.1},{top:.1} Q {:.1},{mid:.1} {:.1},{bot:.1}\" fill=\"none\" stroke=\"#{fg:06x}\" stroke-width=\"1.2\"/>",
            x + w * 0.6, x + w * 0.2, x + w * 0.6
        )),
    }
}

struct SvgParser<'a> {
    p: Parser<'a>,
    _font_px: f32,
}

impl<'a> SvgParser<'a> {
    fn new(source: &'a str, font_px: f32) -> Self {
        Self {
            p: Parser::new(source, false),
            _font_px: font_px,
        }
    }

    fn parse_seq(&mut self, stop: Option<u8>) -> MathNode {
        let mut items = Vec::new();
        while self.p.i < self.p.s.len() {
            if stop.is_some_and(|b| self.p.peek() == Some(b)) {
                self.p.i += 1;
                break;
            }
            if matches!(self.p.peek(), Some(b'^' | b'_')) {
                let base = items.pop().unwrap_or(MathNode::Text {
                    text: String::new(),
                    italic: false,
                    scale: 1.0,
                });
                items.push(self.parse_scripts(base));
                continue;
            }
            if let Some(node) = self.parse_atom() {
                items.push(node);
            }
        }
        MathNode::Row(items)
    }

    fn parse_arg(&mut self) -> MathNode {
        self.p.skip_spaces();
        if self.p.peek() == Some(b'{') {
            self.p.i += 1;
            return self.parse_seq(Some(b'}'));
        }
        self.parse_atom().unwrap_or(MathNode::Text {
            text: String::new(),
            italic: false,
            scale: 1.0,
        })
    }

    fn parse_scripts(&mut self, base: MathNode) -> MathNode {
        let mut sup = None;
        let mut sub = None;
        while matches!(self.p.peek(), Some(b'^' | b'_')) {
            let up = self.p.peek() == Some(b'^');
            if (up && sup.is_some()) || (!up && sub.is_some()) {
                break;
            }
            self.p.i += 1;
            let body = Box::new(self.parse_arg());
            if up {
                sup = Some(body);
            } else {
                sub = Some(body);
            }
            self.p.skip_spaces();
        }
        MathNode::Script {
            base: Box::new(base),
            sup,
            sub,
        }
    }

    fn parse_atom(&mut self) -> Option<MathNode> {
        let b = self.p.peek()?;
        if b == b'\\' {
            self.p.i += 1;
            let start = self.p.i;
            let mut j = start;
            if self.p.s.get(j).copied().is_some_and(is_ascii_letter) {
                while self.p.s.get(j).copied().is_some_and(is_ascii_letter) {
                    j += 1;
                }
            } else if j < self.p.s.len() {
                j += 1;
            }
            self.p.i = j;
            let name = String::from_utf8_lossy(&self.p.s[start..j]).into_owned();
            return match name.as_str() {
                "frac" | "dfrac" | "tfrac" | "cfrac" => {
                    let num = Box::new(self.parse_arg());
                    let den = Box::new(self.parse_arg());
                    Some(MathNode::Frac { num, den })
                }
                "sqrt" => {
                    let index = if self.p.peek() == Some(b'[') {
                        self.p.i += 1;
                        Some(Box::new(self.parse_seq(Some(b']'))))
                    } else {
                        None
                    };
                    let body = Box::new(self.parse_arg());
                    Some(MathNode::Sqrt { index, body })
                }
                "left" => {
                    let open = self.p.read_delimiter();
                    let mut inner = Vec::new();
                    while self.p.i < self.p.s.len() && !self.p.at_word("\\right") {
                        if let Some(n) = self.parse_atom() {
                            inner.push(n);
                        }
                    }
                    let close = if self.p.at_word("\\right") {
                        self.p.i += 6;
                        self.p.read_delimiter()
                    } else {
                        ".".into()
                    };
                    Some(MathNode::Fence {
                        open: delim_class(&open).unwrap_or(&open).to_owned(),
                        inner: Box::new(MathNode::Row(inner)),
                        close: delim_class(&close).unwrap_or(&close).to_owned(),
                    })
                }
                "begin" => {
                    let env = self.p.raw();
                    let mut rows = vec![Vec::new()];
                    while self.p.i < self.p.s.len() {
                        let mut cell_items = Vec::new();
                        while self.p.i < self.p.s.len()
                            && self.p.peek() != Some(b'&')
                            && !self.p.s[self.p.i..].starts_with(b"\\\\")
                            && !self.p.at_word("\\end")
                        {
                            if let Some(n) = self.parse_atom() {
                                cell_items.push(n);
                            }
                        }
                        rows.last_mut().unwrap().push(MathNode::Row(cell_items));
                        if self.p.peek() == Some(b'&') {
                            self.p.i += 1;
                            continue;
                        }
                        if self.p.s[self.p.i..].starts_with(b"\\\\") {
                            self.p.i += 2;
                            rows.push(Vec::new());
                            continue;
                        }
                        if self.p.at_word("\\end") {
                            self.p.i += 4;
                            let _ = self.p.raw();
                        }
                        break;
                    }
                    let grid = MathNode::Grid { rows };
                    if let Some((o, c)) = env_delims(&env) {
                        Some(MathNode::Fence {
                            open: o.into(),
                            inner: Box::new(grid),
                            close: c.into(),
                        })
                    } else {
                        Some(grid)
                    }
                }
                other => {
                    if let Some((g, _)) = big_op(other) {
                        return Some(MathNode::Text {
                            text: g.into(),
                            italic: false,
                            scale: 1.35,
                        });
                    }
                    if let Some(r) = relation_map(other) {
                        return Some(MathNode::Text {
                            text: format!(" {r} "),
                            italic: false,
                            scale: 1.0,
                        });
                    }
                    if let Some(&s) = self.p.symbols.get(other) {
                        return Some(MathNode::Text {
                            text: s.into(),
                            italic: is_greek(other),
                            scale: 1.0,
                        });
                    }
                    if is_text_cmd(other) {
                        let raw = self.p.raw();
                        let text = if other == "mathbb" {
                            raw.chars()
                                .map(|c| {
                                    double_struck(c)
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| c.to_string())
                                })
                                .collect()
                        } else {
                            raw
                        };
                        return Some(MathNode::Text {
                            text,
                            italic: false,
                            scale: 1.0,
                        });
                    }
                    Some(MathNode::Text {
                        text: other.into(),
                        italic: false,
                        scale: 1.0,
                    })
                }
            };
        }
        if b == b'{' {
            self.p.i += 1;
            return Some(self.parse_seq(Some(b'}')));
        }
        if b == b'}' {
            self.p.i += 1;
            return None;
        }
        if matches!(b, b' ' | b'\n' | b'\t') {
            self.p.i += 1;
            return None;
        }
        let ch = self.p.next_char()?;
        let (text, italic) = match ch {
            '-' => (" − ".into(), false),
            '+' | '=' => (format!(" {ch} "), false),
            _ => (ch.to_string(), ch.is_ascii_alphabetic()),
        };
        Some(MathNode::Text {
            text,
            italic,
            scale: 1.0,
        })
    }
}
