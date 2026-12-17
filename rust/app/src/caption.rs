//! Source Windows caption geometry and theme colors. The controls use native
//! GPUI nonclient hit areas; this module never closes a window or quits the app.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub background: u32,
    pub symbols: u32,
    pub foreground: u32,
}

pub fn colors(choice: &str, system_dark: bool) -> Colors {
    match choice {
        "light" => Colors {
            background: 0xf0f3f8,
            symbols: 0x5c5c5c,
            foreground: 0x000000,
        },
        "dark" => Colors {
            background: 0x121317,
            symbols: 0x9a9a9a,
            foreground: 0xffffff,
        },
        "system" => colors(if system_dark { "dark" } else { "light" }, system_dark),
        _ => Colors {
            background: 0x0e1114,
            symbols: 0xa7b0b8,
            foreground: 0xe9ecee,
        },
    }
}

/// Electron's native overlay rounds its 36-page-point height to screen points.
pub fn overlay_height(zoom: f32) -> f32 {
    (36. * zoom).round()
}

/// Source draws a titlebar only on ordinary desktop windows outside fullscreen.
pub fn visible(windows: bool, quick: bool, pane: bool, fullscreen: bool) -> bool {
    windows && !quick && !pane && !fullscreen
}
