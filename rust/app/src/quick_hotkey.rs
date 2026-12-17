//! An owned X11 passive key grab. The UI polls events; no GPUI code runs on this reader thread.
use anyhow::{Context, Result, anyhow, bail};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use std::{
    io::Write,
    os::{fd::AsFd, unix::net::UnixStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ConnectionExt, GrabMode, KeyButMask, ModMask},
    },
    rust_connection::RustConnection,
};

pub struct GlobalShortcut {
    connection: Arc<RustConnection>,
    root: u32,
    key: u8,
    masks: Vec<ModMask>,
    stop: Arc<AtomicBool>,
    stop_signal: UnixStream,
    events: Mutex<mpsc::Receiver<()>>,
    reader: Option<JoinHandle<()>>,
}
impl GlobalShortcut {
    pub fn register(shortcut: &str) -> Result<Self> {
        Self::with_display(None, shortcut)
    }
    pub fn with_display(display: Option<&str>, shortcut: &str) -> Result<Self> {
        let (connection, screen) =
            x11rb::connect(display).context("Connect global shortcut to X11")?;
        let root = connection.setup().roots[screen].root;
        let (symbol, modifiers) = parse(shortcut)?;
        let first = connection.setup().min_keycode;
        let count = connection.setup().max_keycode - first + 1;
        let keyboard = connection.get_keyboard_mapping(first, count)?.reply()?;
        let key = keyboard
            .keysyms
            .chunks(usize::from(keyboard.keysyms_per_keycode))
            .position(|symbols| symbols.contains(&symbol))
            .and_then(|offset| u8::try_from(usize::from(first) + offset).ok())
            .context("The shortcut key is unavailable in the active keyboard layout")?;
        let mapping = connection.get_modifier_mapping()?.reply()?;
        let per_mod = mapping.keycodes.len() / 8;
        let numlock = keyboard
            .keysyms
            .chunks(usize::from(keyboard.keysyms_per_keycode))
            .enumerate()
            .filter(|(_, symbols)| symbols.contains(&0xff7f))
            .map(|(offset, _)| u8::try_from(usize::from(first) + offset).unwrap())
            .collect::<Vec<_>>();
        let num_mask = mapping
            .keycodes
            .chunks(per_mod.max(1))
            .enumerate()
            .find(|(_, codes)| codes.iter().any(|code| numlock.contains(code)))
            .map(|(at, _)| 1_u16 << at)
            .unwrap_or(0);
        let mut masks = vec![
            modifiers,
            modifiers | 2,
            modifiers | num_mask,
            modifiers | num_mask | 2,
        ];
        masks.sort_unstable();
        masks.dedup();
        let connection = Arc::new(connection);
        let mut grabbed = Vec::new();
        for bits in masks {
            let mask = ModMask::from(bits);
            if let Err(error) = connection
                .grab_key(false, root, mask, key, GrabMode::ASYNC, GrabMode::ASYNC)?
                .check()
            {
                for mask in grabbed {
                    let _ = connection.ungrab_key(key, root, mask);
                }
                let _ = connection.flush();
                return Err(anyhow!("The desktop refused shortcut {shortcut}: {error}"));
            }
            grabbed.push(mask);
        }
        connection.flush()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_reader = stop.clone();
        let read_connection = connection.clone();
        let (stop_signal, stop_read) = UnixStream::pair()?;
        let (sender, events) = mpsc::channel();
        let reader = thread::spawn(move || {
            let mut down = false;
            let mut released_at = None;
            while !stop_reader.load(Ordering::Acquire) {
                match read_connection.poll_for_event() {
                    Ok(Some(Event::KeyPress(event))) if event.detail == key => {
                        if !down
                            && released_at != Some(event.time)
                            && (u16::from(event.state)
                                & !(num_mask
                                    | 2
                                    | u16::from(
                                        KeyButMask::BUTTON1
                                            | KeyButMask::BUTTON2
                                            | KeyButMask::BUTTON3
                                            | KeyButMask::BUTTON4
                                            | KeyButMask::BUTTON5,
                                    )))
                                == modifiers
                        {
                            let _ = sender.send(());
                        }
                        down = true;
                    }
                    Ok(Some(Event::KeyRelease(event))) if event.detail == key => {
                        down = false;
                        released_at = Some(event.time);
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        let mut fds = [
                            PollFd::new(read_connection.stream().as_fd(), PollFlags::POLLIN),
                            PollFd::new(stop_read.as_fd(), PollFlags::POLLIN),
                        ];
                        match poll(&mut fds, PollTimeout::NONE) {
                            Ok(_) => {
                                if fds[1].revents().is_some_and(|flags| !flags.is_empty())
                                    || fds[0].revents().is_some_and(|flags| {
                                        flags.intersects(
                                            PollFlags::POLLERR
                                                | PollFlags::POLLHUP
                                                | PollFlags::POLLNVAL,
                                        )
                                    })
                                {
                                    break;
                                }
                            }
                            Err(nix::errno::Errno::EINTR) => {}
                            Err(_) => break,
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            connection,
            root,
            key,
            masks: grabbed,
            stop,
            stop_signal,
            events: Mutex::new(events),
            reader: Some(reader),
        })
    }
    pub fn triggered(&self) -> bool {
        let events = self.events.lock().unwrap();
        let mut any = false;
        while events.try_recv().is_ok() {
            any = true;
        }
        any
    }
    pub fn available(&self) -> bool {
        self.reader
            .as_ref()
            .is_some_and(|reader| !reader.is_finished())
    }
}
pub fn same_binding(first: &str, second: &str) -> bool {
    parse(first)
        .ok()
        .zip(parse(second).ok())
        .is_some_and(|(first, second)| first == second)
}
impl Drop for GlobalShortcut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.stop_signal.write_all(&[1]);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        for mask in &self.masks {
            let _ = self.connection.ungrab_key(self.key, self.root, *mask);
        }
        let _ = self.connection.flush();
    }
}
fn parse(shortcut: &str) -> Result<(u32, u16)> {
    if !crate::quick_config::valid_shortcut(shortcut) {
        bail!("Invalid shortcut");
    }
    let mut parts: Vec<_> = shortcut.split('+').collect();
    let key = parts.pop().unwrap();
    let mut modifiers = 0;
    for modifier in parts {
        modifiers |= match modifier {
            "Control" | "Ctrl" | "CommandOrControl" | "CmdOrCtrl" => 4,
            "Alt" | "Option" => 8,
            "Shift" => 1,
            _ => 64,
        };
    }
    let symbol = match key {
        "Space" => 0x20,
        "Tab" => 0xff09,
        "Enter" => 0xff0d,
        "Backspace" => 0xff08,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "End" => 0xff57,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "Left" => 0xff51,
        "Up" => 0xff52,
        "Right" => 0xff53,
        "Down" => 0xff54,
        _ => key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u32>().ok())
            .map(|n| 0xffbd + n)
            .unwrap_or_else(|| u32::from(key.as_bytes()[0].to_ascii_lowercase())),
    };
    Ok((symbol, modifiers))
}
