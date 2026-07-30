use crate::{
    config,
    model::{CaptureEvent, EventKind},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};

pub struct CaptureDatabase {
    connection: Connection,
}

impl CaptureDatabase {
    pub fn open() -> Result<Self> {
        config::ensure_app_dir()?;
        let path = config::database_path()?;
        let connection = Connection::open(&path)
            .with_context(|| format!("Could not open {}", path.display()))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS capture_events (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                captured_at TEXT NOT NULL,
                text TEXT NOT NULL,
                app TEXT,
                window_title TEXT,
                duration_seconds REAL,
                synced_at TEXT,
                created_at TEXT NOT NULL DEFAULT (datetime('now'))
            );
            CREATE INDEX IF NOT EXISTS capture_events_pending_idx
                ON capture_events(captured_at)
                WHERE synced_at IS NULL;",
        )?;
        Ok(Self { connection })
    }

    pub fn insert(&self, event: &CaptureEvent) -> Result<bool> {
        let changed = self.connection.execute(
            "INSERT OR IGNORE INTO capture_events (
                id, kind, captured_at, text, app, window_title, duration_seconds
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                event.id,
                event.kind.as_str(),
                event.captured_at,
                event.text,
                event.app,
                event.window_title,
                event.duration_seconds,
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn pending(&self, limit: usize) -> Result<Vec<CaptureEvent>> {
        let mut statement = self.connection.prepare(
            "SELECT id, kind, captured_at, text, app, window_title, duration_seconds
             FROM capture_events
             WHERE synced_at IS NULL
             ORDER BY captured_at ASC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| {
            let kind: String = row.get(1)?;
            Ok((
                row.get::<_, String>(0)?,
                kind,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<f64>>(6)?,
            ))
        })?;

        let mut events = Vec::new();
        for row in rows {
            let (id, kind, captured_at, text, app, window_title, duration_seconds) = row?;
            if let Some(kind) = EventKind::from_database(&kind) {
                events.push(CaptureEvent {
                    id,
                    kind,
                    captured_at,
                    text,
                    app,
                    window_title,
                    duration_seconds,
                });
            }
        }
        Ok(events)
    }

    pub fn mark_synced(&mut self, event_ids: &[String]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let synced_at = chrono::Utc::now().to_rfc3339();
        for event_id in event_ids {
            transaction.execute(
                "UPDATE capture_events SET synced_at = ?1 WHERE id = ?2",
                params![synced_at, event_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn counts(&self) -> Result<(u64, u64)> {
        let total: i64 =
            self.connection
                .query_row("SELECT count(*) FROM capture_events", [], |row| row.get(0))?;
        let pending: i64 = self.connection.query_row(
            "SELECT count(*) FROM capture_events WHERE synced_at IS NULL",
            [],
            |row| row.get(0),
        )?;
        Ok((total.max(0) as u64, pending.max(0) as u64))
    }
}
