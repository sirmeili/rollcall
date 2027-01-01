//! The printers in PRINTERS (ADR-0007). Each is added once, the first time the server sees its
//! serial. From then on the app's copy is the one in use, and is changed on the Devices page.

use super::connection::Printer;
use super::saved::seal_access_code;
use crate::answers::Failure;
use crate::database::Database;
use crate::sealed::SettingsKey;
use crate::times::Time;

/// Add each printer in PRINTERS whose serial wasn't added before. A printer that is already in the
/// database, from before printers were changed in the app, takes the values in PRINTERS.
pub async fn seed(
    database: &Database,
    key: &SettingsKey,
    printers: &[Printer],
    now: Time,
) -> Result<(), Failure> {
    let mut database = database.write().await?;
    let now = now.stored();
    let mut added = 0;
    for printer in printers {
        let seeded = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT * FROM seeded_printer WHERE serial = ?) AS "seeded!: bool""#,
            printer.serial
        )
        .fetch_one(&mut *database)
        .await?;
        if seeded {
            continue;
        }
        let port = i64::from(printer.port);
        let id = sqlx::query_scalar!(
            r#"INSERT INTO printer (name, serial, host, port) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT (serial) DO UPDATE SET name = ?1, host = ?3, port = ?4
               RETURNING id AS "id!""#,
            printer.name,
            printer.serial,
            printer.host,
            port
        )
        .fetch_one(&mut *database)
        .await?;
        seal_access_code(&mut database, key, id, &printer.access_code).await?;
        sqlx::query!(
            "INSERT INTO seeded_printer (serial, seeded_at) VALUES (?, ?)",
            printer.serial,
            now
        )
        .execute(&mut *database)
        .await?;
        added += 1;
    }
    database.commit().await?;
    if added > 0 {
        eprintln!("rollcall: added {added} printer(s) from PRINTERS");
    }
    Ok(())
}
