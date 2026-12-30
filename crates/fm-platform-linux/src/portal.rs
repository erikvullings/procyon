//! The "Open with…" chooser of the OpenURI desktop portal (task 0496).

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use zbus::blocking::Connection;
use zbus::zvariant::{Fd, Value};

/// The portal withdraws its dialog when the caller leaves the bus, so one connection stays open.
fn session() -> zbus::Result<&'static Connection> {
    static SESSION: OnceLock<Connection> = OnceLock::new();
    if let Some(connection) = SESSION.get() {
        return Ok(connection);
    }
    let connection = Connection::session()?;
    Ok(SESSION.get_or_init(|| connection))
}

/// Asks the desktop which application should open the file at `path`. Returns once the dialog
/// is requested; dismissing it is not an error.
pub(crate) fn choose_application(path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    // On a thread of its own, clear of any async runtime of the caller.
    std::thread::scope(|scope| {
        scope
            .spawn(|| -> zbus::Result<()> {
                let options = HashMap::from([("ask", Value::from(true))]);
                session()?
                    .call_method(
                        Some("org.freedesktop.portal.Desktop"),
                        "/org/freedesktop/portal/desktop",
                        Some("org.freedesktop.portal.OpenURI"),
                        "OpenFile",
                        &("", Fd::from(&file), options),
                    )
                    .map(drop)
            })
            .join()
            .map_err(|_| "the D-Bus call failed".to_owned())?
            .map_err(|error| error.to_string())
    })
}
