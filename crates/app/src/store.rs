//! Local session storage (SQLite in the app data dir).
//! Damage values are u128 and can pass i64's range in long fights, so they
//! are stored as decimal TEXT, with an f64 copy for sorting and charts.

use anyhow::Result;
use d4dps_core::session::{Details, SessionRecord, SessionSummary, TimelinePoint};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::Path;

pub struct Store {
    conn: Connection,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub id: i64,
    pub started_at_ms: i64,
    pub duration_s: f64,
    pub total: String,
    pub total_f: f64,
    pub hits: i64,
    pub avg_dps: f64,
    pub peak_dps: f64,
    pub biggest_hit: String,
    pub biggest_hit_f: f64,
    pub label: String,
    /// Overflow displays seen (not counted).
    pub overflow_hits: i64,
    /// Biggest hit is far above the median hit (informational).
    pub outlier: bool,
    /// Deaths and damage taken (fraction of maximum life); `None` when the
    /// life globe was not read (sessions from older versions).
    pub deaths: Option<i64>,
    pub life_taken: Option<f64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TimelineOut {
    pub t_s: u32,
    pub cumulative: f64,
    pub dps: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetail {
    pub session: SessionRow,
    pub timeline: Vec<TimelineOut>,
    pub details: Details,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TopHit {
    pub value: String,
    pub value_f: f64,
    pub session_id: i64,
    pub label: String,
    pub started_at_ms: i64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Records {
    pub highest_hit: Option<SessionRow>,
    pub peak_dps: Option<SessionRow>,
    pub best_avg_dps: Option<SessionRow>,
    pub most_damage: Option<SessionRow>,
    pub top_hits: Vec<TopHit>,
    pub sessions: i64,
    pub combat_s: f64,
    pub total_damage: String,
    pub total_damage_f: f64,
    pub hits: i64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id INTEGER PRIMARY KEY,
    started_at INTEGER NOT NULL,
    duration_s REAL NOT NULL,
    total TEXT NOT NULL,
    total_f REAL NOT NULL,
    hits INTEGER NOT NULL,
    avg_dps REAL NOT NULL,
    peak_dps REAL NOT NULL,
    biggest_hit TEXT NOT NULL,
    biggest_hit_f REAL NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    timeline TEXT NOT NULL,
    overflow_hits INTEGER NOT NULL DEFAULT 0,
    outlier INTEGER NOT NULL DEFAULT 0,
    deaths INTEGER,
    life_taken REAL,
    details TEXT
);
CREATE TABLE IF NOT EXISTS hits (
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    t_ms REAL NOT NULL,
    value TEXT NOT NULL,
    value_f REAL NOT NULL,
    class INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS hits_value ON hits(value_f DESC);
CREATE INDEX IF NOT EXISTS hits_session ON hits(session_id);
";

/// Columns added after the first release: `CREATE TABLE IF NOT EXISTS`
/// leaves an existing table as it is.
const ADDED: &[(&str, &str)] = &[
    ("deaths", "INTEGER"),
    ("life_taken", "REAL"),
    ("details", "TEXT"),
];

const COLS: &str = "id, started_at, duration_s, total, total_f, hits, avg_dps, peak_dps, biggest_hit, biggest_hit_f, label, overflow_hits, outlier, deaths, life_taken";

fn row(r: &rusqlite::Row) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        id: r.get(0)?,
        started_at_ms: r.get(1)?,
        duration_s: r.get(2)?,
        total: r.get(3)?,
        total_f: r.get(4)?,
        hits: r.get(5)?,
        avg_dps: r.get(6)?,
        peak_dps: r.get(7)?,
        biggest_hit: r.get(8)?,
        biggest_hit_f: r.get(9)?,
        label: r.get(10)?,
        overflow_hits: r.get(11)?,
        outlier: r.get(12)?,
        deaths: r.get(13)?,
        life_taken: r.get(14)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        for (name, kind) in ADDED {
            let has: i64 = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = ?1",
                [name],
                |r| r.get(0),
            )?;
            if has == 0 {
                conn.execute_batch(&format!("ALTER TABLE sessions ADD COLUMN {name} {kind}"))?;
            }
        }
        Ok(Self { conn })
    }

    pub fn save(&mut self, rec: &SessionRecord) -> Result<i64> {
        let s: &SessionSummary = &rec.summary;
        let d = &rec.details;
        let timeline = serde_json::to_string(
            &rec.timeline
                .iter()
                .map(|p: &TimelinePoint| (p.t_s, p.cumulative.to_string(), p.dps))
                .collect::<Vec<_>>(),
        )?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sessions (started_at, duration_s, total, total_f, hits, avg_dps, peak_dps, biggest_hit, biggest_hit_f, label, timeline, overflow_hits, outlier, deaths, life_taken, details)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                s.started_at_ms,
                s.duration_s,
                s.total.to_string(),
                s.total as f64,
                s.hits as i64,
                s.avg_dps,
                s.peak_dps,
                s.biggest_hit.to_string(),
                s.biggest_hit as f64,
                s.label,
                timeline,
                s.overflow_hits as i64,
                s.outlier,
                d.vitals.then_some(d.deaths.len() as i64),
                d.vitals.then(|| d.life_taken()),
                serde_json::to_string(d)?
            ],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut st = tx.prepare("INSERT INTO hits (session_id, t_ms, value, value_f, class) VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for h in &rec.hits {
                st.execute(params![
                    id,
                    h.t_ms,
                    h.value.to_string(),
                    h.value as f64,
                    h.class
                ])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn list(&self, limit: i64, offset: i64) -> Result<Vec<SessionRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {COLS} FROM sessions ORDER BY started_at DESC LIMIT ?1 OFFSET ?2"
        ))?;
        let rows = st
            .query_map(params![limit, offset], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))?)
    }

    pub fn get(&self, id: i64) -> Result<Option<SessionDetail>> {
        let found = self
            .conn
            .query_row(
                &format!("SELECT {COLS}, timeline, details FROM sessions WHERE id = ?1"),
                [id],
                |r| {
                    Ok((
                        row(r)?,
                        r.get::<_, String>(15)?,
                        r.get::<_, Option<String>>(16)?,
                    ))
                },
            )
            .optional()?;
        let Some((session, tl, details)) = found else {
            return Ok(None);
        };
        let raw: Vec<(u32, String, f64)> = serde_json::from_str(&tl)?;
        let timeline = raw
            .into_iter()
            .map(|(t_s, c, dps)| TimelineOut {
                t_s,
                cumulative: c.parse::<u128>().map(|v| v as f64).unwrap_or(0.0),
                dps,
            })
            .collect();
        let details = details
            .and_then(|d| serde_json::from_str(&d).ok())
            .unwrap_or_default();
        Ok(Some(SessionDetail {
            session,
            timeline,
            details,
        }))
    }

    pub fn rename(&self, id: i64, label: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET label = ?2 WHERE id = ?1",
            params![id, label],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        Ok(())
    }

    fn best_by(&self, col: &str) -> Result<Option<SessionRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLS} FROM sessions ORDER BY {col} DESC LIMIT 1"),
                [],
                row,
            )
            .optional()?)
    }

    pub fn records(&self) -> Result<Records> {
        let mut r = Records {
            highest_hit: self.best_by("biggest_hit_f")?,
            peak_dps: self.best_by("peak_dps")?,
            best_avg_dps: self.best_by("avg_dps")?,
            most_damage: self.best_by("total_f")?,
            ..Default::default()
        };
        let mut st = self.conn.prepare(
            "SELECT h.value, h.value_f, s.id, s.label, s.started_at FROM hits h JOIN sessions s ON s.id = h.session_id
             ORDER BY h.value_f DESC LIMIT 10",
        )?;
        r.top_hits = st
            .query_map([], |x| {
                Ok(TopHit {
                    value: x.get(0)?,
                    value_f: x.get(1)?,
                    session_id: x.get(2)?,
                    label: x.get(3)?,
                    started_at_ms: x.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (n, secs, hits): (i64, f64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(duration_s), 0), COALESCE(SUM(hits), 0) FROM sessions",
            [],
            |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)),
        )?;
        r.sessions = n;
        r.combat_s = secs;
        r.hits = hits;
        // Exact lifetime total: sum the decimal strings in u128.
        let mut st = self.conn.prepare("SELECT total FROM sessions")?;
        let total: u128 = st
            .query_map([], |x| x.get::<_, String>(0))?
            .filter_map(|v| v.ok()?.parse::<u128>().ok())
            .fold(0u128, |a, b| a.saturating_add(b));
        r.total_damage = total.to_string();
        r.total_damage_f = total as f64;
        Ok(r)
    }

    /// All-time biggest single hit, for the live view.
    pub fn record_hit(&self) -> Result<f64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(biggest_hit_f), 0) FROM sessions",
            [],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d4dps_core::session::{Hit, build_record};

    /// A database from 0.9, without the newer columns.
    #[test]
    fn upgrades_old_database() {
        let dir = std::env::temp_dir().join(format!("d4dps-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let old: String = SCHEMA
            .lines()
            .filter(|l| !ADDED.iter().any(|(n, _)| l.trim().starts_with(n)))
            .collect::<Vec<_>>()
            .join("\n")
            .replace(
                "outlier INTEGER NOT NULL DEFAULT 0,",
                "outlier INTEGER NOT NULL DEFAULT 0",
            );
        let c = Connection::open(&path).unwrap();
        c.execute_batch(&old).unwrap();
        c.execute_batch(
            "INSERT INTO sessions VALUES (1, 5, 4.0, '9', 9, 1, 2, 3, '9', 9, 'Pit', '[]', 0, 0)",
        )
        .unwrap();
        drop(c);
        let mut s = Store::open(&path).unwrap();
        let d = s.get(1).unwrap().unwrap();
        assert_eq!((d.session.deaths, d.session.life_taken), (None, None));
        assert_eq!(d.details, Details::default());

        let hits = vec![Hit {
            t_ms: 0.0,
            value: 5,
            class: 1,
        }];
        let mut rec = build_record(hits, 6, 4.0, 5000.0);
        rec.details.vitals = true;
        rec.details.deaths = vec![3.0];
        let id = s.save(&rec).unwrap();
        // Opening again changes nothing.
        let s = Store::open(&path).unwrap();
        let d = s.get(id).unwrap().unwrap();
        assert_eq!(d.session.deaths, Some(1));
        assert_eq!(d.details, rec.details);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn roundtrip_and_records() {
        let dir = std::env::temp_dir().join(format!("d4dps-store-{}", std::process::id()));
        let mut s = Store::open(&dir.join("t.db")).unwrap();
        let big = 3_000_000_000_000_000_000u128; // 3000Q, past i64
        let hits = vec![
            Hit {
                t_ms: 0.0,
                value: big,
                class: 1,
            },
            Hit {
                t_ms: 1500.0,
                value: 5,
                class: 1,
            },
            Hit {
                t_ms: 4000.0,
                value: big,
                class: 2,
            },
        ];
        let rec = build_record(hits, 1_700_000_000_000, 4.0, 5000.0);
        let id = s.save(&rec).unwrap();
        let d = s.get(id).unwrap().unwrap();
        assert_eq!(d.session.total, (2 * big + 5).to_string());
        assert_eq!(d.session.biggest_hit, big.to_string());
        let r = s.records().unwrap();
        assert_eq!(r.sessions, 1);
        assert_eq!(r.top_hits.len(), 3);
        assert_eq!(r.total_damage, (2 * big + 5).to_string());
        s.rename(id, "Dummy").unwrap();
        assert_eq!(s.list(10, 0).unwrap()[0].label, "Dummy");
        s.delete(id).unwrap();
        assert_eq!(s.count().unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
