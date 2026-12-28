//! Ouverture des bases SQLite d'autres logiciels, toujours en lecture seule.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::{LibError, Result};
use crate::paths::percent_encode_path;

/// Le logiciel d'origine peut être ouvert en même temps : on n'écrit rien, pas même un journal.
pub(crate) fn open(p: &Path) -> Result<Connection> {
    if !p.is_file() {
        return Err(LibError::NotFound(p.display().to_string()));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    let s = p.to_string_lossy().replace('\\', "/");
    let s = if s.starts_with('/') { s } else { format!("/{s}") };
    let uri = format!("file://{}", percent_encode_path(&s));
    let ready = |c: &Connection| c.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok();
    // Une base en mode WAL sur un support protégé en écriture ne s'ouvre qu'en la déclarant figée.
    for u in [uri.clone(), format!("{uri}?immutable=1")] {
        if let Ok(c) = Connection::open_with_flags(&u, flags)
            && ready(&c)
        {
            c.busy_timeout(std::time::Duration::from_secs(5))?;
            return Ok(c);
        }
    }
    Err(LibError::Format("base illisible ou chiffrée".into()))
}

/// Les versions successives n'ont pas toutes les mêmes colonnes.
pub(crate) fn has_column(c: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(c.query_row("SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2", [table, column], |r| {
        r.get::<_, i64>(0)
    })? > 0)
}
