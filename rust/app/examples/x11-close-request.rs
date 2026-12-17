//! Sends the standard window-manager close request to an owned Xvfb test window.
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask},
    };
    let id: u32 = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("Expected an owned X11 window id"))?
        .parse()?;
    let (connection, _) = x11rb::connect(None)?;
    let protocols = connection
        .intern_atom(false, b"WM_PROTOCOLS")?
        .reply()?
        .atom;
    let delete = connection
        .intern_atom(false, b"WM_DELETE_WINDOW")?
        .reply()?
        .atom;
    connection
        .send_event(
            false,
            id,
            EventMask::NO_EVENT,
            ClientMessageEvent::new(32, id, protocols, [delete, 0, 0, 0, 0]),
        )?
        .check()?;
    connection.flush()?;
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("X11 test fixture is only available on Linux");
}
