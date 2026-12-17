#[derive(Clone, Copy)]
pub struct Palette {
    pub background: u32,
    pub surface: u32,
    pub raised: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub on_accent: u32,
}

impl Palette {
    pub fn for_choice(choice: &str, system_dark: bool) -> Self {
        match choice {
            "light" => Self::light(),
            "dark" => Self::dark(),
            "system" if !system_dark => Self::light(),
            "system" => Self::dark(),
            _ => Self {
                background: 0x0e1114,
                surface: 0x151a1f,
                raised: 0x1d242b,
                border: 0x262e36,
                text: 0xd6d9db,
                muted: 0x9ba2a7,
                accent: 0xff7a3d,
                on_accent: 0x0e1114,
            },
        }
    }
    fn dark() -> Self {
        Self {
            background: 0x121317,
            surface: 0x191919,
            raised: 0x242424,
            border: 0x2c2c2c,
            text: 0xd9d9d9,
            muted: 0x979797,
            accent: 0xfafafa,
            on_accent: 0x0f0f0f,
        }
    }
    fn light() -> Self {
        Self {
            background: 0xf0f3f8,
            surface: 0xffffff,
            raised: 0xf3f4f6,
            border: 0xe5e7eb,
            text: 0x252831,
            muted: 0x747985,
            accent: 0x20242c,
            on_accent: 0xffffff,
        }
    }
}
