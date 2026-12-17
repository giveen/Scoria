//! Native desktop delivery; all blocking platform calls run away from the GPUI thread.
use super::Notification;
use anyhow::{Context, Result};
use std::{
    io::Write,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
};

#[derive(Clone, Debug)]
pub enum Event {
    Open(String),
    Error(String),
}
pub struct Native {
    sender: mpsc::Sender<Event>,
    receiver: Mutex<mpsc::Receiver<Event>>,
    sound: Arc<Sound>,
}
impl Default for Native {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver: Mutex::new(receiver),
            sound: Arc::new(Sound::new("ffplay".into())),
        }
    }
}
impl Native {
    pub fn drain(&self) -> Vec<Event> {
        self.receiver
            .lock()
            .map(|receiver| receiver.try_iter().collect())
            .unwrap_or_default()
    }
    pub fn play(&self) -> Result<()> {
        let sound = self.sound.clone();
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("notification-sound".into())
            .spawn(move || {
                if let Err(error) = sound.play() {
                    let _ = sender.send(Event::Error(error.to_string()));
                }
            })?;
        Ok(())
    }
    pub fn show(&self, note: Notification) -> Result<()> {
        if note.sound
            && let Err(error) = self.play()
        {
            let _ = self.sender.send(Event::Error(error.to_string()));
        }
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("notification-delivery".into())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                {
                    let body = quick_xml::escape::escape(&note.body).into_owned();
                    let result = notify_rust::Notification::new()
                        .appname("Scoria")
                        .summary(&note.title)
                        .body(&body)
                        .icon("scoria")
                        .hint(notify_rust::Hint::SuppressSound(true))
                        .action("default", "Open")
                        .show();
                    match result {
                        Ok(handle) => handle.wait_for_action(|action| {
                            if action == "default" {
                                let _ = sender.send(Event::Open(note.key.clone()));
                            }
                        }),
                        Err(error) => {
                            let _ = sender.send(Event::Error(format!(
                                "Could not show notification: {error}"
                            )));
                        }
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = sender.send(Event::Error(
                        "Native notification delivery is not implemented on this platform yet"
                            .into(),
                    ));
                }
            })?;
        Ok(())
    }
    pub fn badge(&self, count: u64) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            std::thread::Builder::new()
                .name("notification-badge".into())
                .spawn(move || {
                    let _ = (|| -> anyhow::Result<()> {
                        let connection = zbus::blocking::connection::Builder::session()?
                            .method_timeout(std::time::Duration::from_secs(5))
                            .build()?;
                        let values = std::collections::BTreeMap::from([
                            (
                                "count",
                                zbus::zvariant::OwnedValue::from(count.min(i64::MAX as u64) as i64),
                            ),
                            ("count-visible", zbus::zvariant::OwnedValue::from(count > 0)),
                        ]);
                        connection.emit_signal(
                            None::<&str>,
                            "/com/scoria/app",
                            "com.canonical.Unity.LauncherEntry",
                            "Update",
                            &("application://scoria.desktop", values),
                        )?;
                        Ok(())
                    })();
                })?;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = count;
        Ok(())
    }
}
pub struct Sound {
    executable: PathBuf,
    child: Mutex<Option<Child>>,
}
impl Sound {
    pub fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            child: Mutex::new(None),
        }
    }
    pub fn play(&self) -> Result<()> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification sound unavailable"))?;
        if let Some(mut previous) = child.take() {
            let _ = previous.kill();
            let _ = previous.wait();
        }
        let mut next = Command::new(&self.executable)
            .args([
                "-nodisp",
                "-autoexit",
                "-loglevel",
                "quiet",
                "-volume",
                "70",
                "-i",
                "pipe:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Start notification sound player (ffplay)")?;
        let written = next
            .stdin
            .take()
            .context("Notification sound pipe unavailable")?
            .write_all(include_bytes!("../../../../sounds/reply.mp3"));
        if let Err(error) = written {
            let _ = next.kill();
            let _ = next.wait();
            return Err(error).context("Play notification sound");
        }
        *child = Some(next);
        Ok(())
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        if let Ok(child) = self.child.get_mut()
            && let Some(mut child) = child.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
