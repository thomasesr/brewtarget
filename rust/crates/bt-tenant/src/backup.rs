// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/src/backup.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License, either version 3 of the License, or (at your option) any later version.
// See <http://www.gnu.org/licenses/>.

//! Taking a brewery's library away and putting it back.
//!
//! The file is **data, not a dump**.  `pg_dump` and `mysqldump` are not here, produce three
//! incompatible things, and restoring one means executing it -- and a restore is somebody
//! uploading a file.  This holds rows, and putting them back is typed inserts into tables whose
//! shape is already known (`PLAN.md` Appendix B, *Taking a copy away*).

use bt_store::Store;
use bt_store::generated::backup::{self, Tables};
use serde::{Deserialize, Serialize};

use crate::TenantError;

/// The only format this crate writes.
pub const FORMAT: &str = "brewtarget.library";
pub const FORMAT_VERSION: u32 = 1;

/// What a downloaded library is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    /// The format marker, so a file that is not one is refused before any table is touched.
    pub format: String,
    pub format_version: u32,
    /// The schema the rows were written from.  A file from the future is refused.
    pub schema_version: u32,
    /// Which brewery it came from, for a person reading it.  Never decides where it goes.
    pub brewery: String,
    pub tables: Tables,
}

/// Read a whole library out of a store.
pub async fn take(store: &Store, brewery: &str) -> Result<Backup, TenantError> {
    Ok(Backup {
        format: FORMAT.to_owned(),
        format_version: FORMAT_VERSION,
        schema_version: bt_schema::migrations().latest_version,
        brewery: brewery.to_owned(),
        tables: backup::dump(store).await?,
    })
}

/// Check the envelope, and nothing else.
pub fn check(backup: &Backup) -> Result<(), TenantError> {
    if backup.format != FORMAT {
        return Err(TenantError::Invalid("that file is not a Brewtarget library".to_owned()));
    }
    if backup.format_version > FORMAT_VERSION {
        return Err(TenantError::Invalid(format!(
            "that file was written by a newer version of Brewtarget (format {})",
            backup.format_version
        )));
    }
    if backup.schema_version > bt_schema::migrations().latest_version {
        return Err(TenantError::Invalid(format!(
            "that file is from schema {}, and this server understands {}",
            backup.schema_version,
            bt_schema::migrations().latest_version
        )));
    }
    Ok(())
}

/// Put a library back, replacing whatever is there.
///
/// The tables are emptied first, newest-pointing first, and then filled oldest-pointing first,
/// so no foreign key ever names a row that is not there.  A failure part-way leaves the library
/// empty rather than half old and half new: there is no transaction around generated inserts on
/// three backends that share no transaction type, so the alternative to empty is worse.
pub async fn restore(store: &Store, backup: &Backup) -> Result<usize, TenantError> {
    check(backup)?;
    backup::clear(store).await?;
    match backup::restore(store, &backup.tables).await {
        Ok(rows) => Ok(rows),
        Err(error) => {
            let _ = backup::clear(store).await;
            Err(TenantError::Store(error))
        }
    }
}

/// The bytes a download carries, and a restore accepts.
pub fn encode(backup: &Backup) -> Result<Vec<u8>, TenantError> {
    serde_json::to_vec(backup).map_err(|error| TenantError::Invalid(error.to_string()))
}

pub fn decode(bytes: &[u8]) -> Result<Backup, TenantError> {
    let backup: Backup = serde_json::from_slice(bytes)
        .map_err(|error| TenantError::Invalid(format!("that is not a library backup: {error}")))?;
    check(&backup)?;
    Ok(backup)
}
