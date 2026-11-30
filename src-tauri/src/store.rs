//! SQLite persistence: process identity, traffic samples, rollups.
//!
//! Process identity is keyed by PID (with name/path refreshed). Traffic samples
//! reference the PID directly, so joins always line up.

use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS process (
              pid INTEGER PRIMARY KEY,
              name TEXT NOT NULL,
              path TEXT NOT NULL,
              first_seen INTEGER NOT NULL,
              last_seen INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS traffic_sample (
              ts INTEGER NOT NULL,
              pid INTEGER NOT NULL,
              bytes_up_delta INTEGER NOT NULL,
              bytes_down_delta INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_sample_pid_ts ON traffic_sample(pid, ts);
            CREATE INDEX IF NOT EXISTS idx_sample_ts ON traffic_sample(ts);

            CREATE TABLE IF NOT EXISTS connection (
              id INTEGER PRIMARY KEY,
              pid INTEGER NOT NULL,
              protocol INTEGER NOT NULL,
              remote_ip TEXT NOT NULL,
              remote_port INTEGER NOT NULL,
              started_at INTEGER NOT NULL,
              ended_at INTEGER,
              bytes_up INTEGER DEFAULT 0,
              bytes_down INTEGER DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_conn_pid_time ON connection(pid, started_at);

            CREATE TABLE IF NOT EXISTS power_sample (
              ts INTEGER NOT NULL,
              pid INTEGER NOT NULL,
              cpu_time_ms INTEGER NOT NULL,
              cpu_cores REAL NOT NULL,
              mem_bytes INTEGER NOT NULL,
              mem_integral REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_power_pid_ts ON power_sample(pid, ts);
            CREATE INDEX IF NOT EXISTS idx_power_ts ON power_sample(ts);

            CREATE TABLE IF NOT EXISTS dns_map (
              ip TEXT PRIMARY KEY,
              domain TEXT NOT NULL,
              resolved_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS rollup_hour (
              hour_ts INTEGER NOT NULL,
              pid INTEGER NOT NULL,
              remote_ip TEXT NOT NULL,
              bytes_up INTEGER DEFAULT 0,
              bytes_down INTEGER DEFAULT 0,
              conn_count INTEGER DEFAULT 0,
              PRIMARY KEY (hour_ts, pid, remote_ip)
            );
            ",
        )
        .map_err(|e| e.to_string())?;

        // Migrate old schema if present (pid column missing).
        let has_pid: bool = {
            let mut stmt = conn
                .prepare("PRAGMA table_info(process)")
                .map_err(|e| e.to_string())?;
            let names = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?;
            let mut found = false;
            for n in names.flatten() {
                if n == "pid" {
                    found = true;
                }
            }
            found
        };
        if !has_pid {
            conn.execute_batch(
                "DROP TABLE IF EXISTS process;
                 DROP TABLE IF EXISTS traffic_sample;
                 CREATE TABLE process (pid INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL);
                 CREATE TABLE traffic_sample (ts INTEGER NOT NULL, pid INTEGER NOT NULL, bytes_up_delta INTEGER NOT NULL, bytes_down_delta INTEGER NOT NULL);
                 CREATE INDEX idx_sample_pid_ts ON traffic_sample(pid, ts);
                 CREATE INDEX idx_sample_ts ON traffic_sample(ts);",
            )
            .map_err(|e| e.to_string())?;
        }

        let store = Self {
            conn: Mutex::new(conn),
        };
        let _ = store.ensure_connection_index();
        Ok(store)
    }

    pub fn upsert_process(&self, pid: u32, name: &str, path: &str, seen: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO process (pid, name, path, first_seen, last_seen) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(pid) DO UPDATE SET name=excluded.name, path=excluded.path, last_seen=excluded.last_seen",
            params![pid as i64, name, path, seen],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_sample(&self, ts: i64, pid: u32, up: u64, down: u64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO traffic_sample (ts, pid, bytes_up_delta, bytes_down_delta)
             VALUES (?1, ?2, ?3, ?4)",
            params![ts, pid as i64, up as i64, down as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Per-process totals since a timestamp, with name from the process table.
    pub fn totals_since(&self, since_ms: i64) -> Result<Vec<(u32, String, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT p.pid, p.name,
                        COALESCE(SUM(s.bytes_up_delta),0) AS up,
                        COALESCE(SUM(s.bytes_down_delta),0) AS down
                 FROM process p
                 LEFT JOIN traffic_sample s ON s.pid = p.pid AND s.ts >= ?1
                 GROUP BY p.pid, p.name
                 HAVING up > 0 OR down > 0
                 ORDER BY (up + down) DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Aggregate traffic samples into fixed-width time buckets.
    /// `bucket_ms` = bucket width in ms (e.g. 5min, 1hour, 1day).
    /// Returns Vec<(bucket_start_ms, up, down)> sorted by time.
    pub fn series(&self, since_ms: i64, bucket_ms: i64) -> Result<Vec<(i64, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        // Group by floor(ts / bucket) * bucket.
        let mut stmt = conn
            .prepare(
                "SELECT (ts / ?2) * ?2 AS bucket,
                        COALESCE(SUM(bytes_up_delta),0) AS up,
                        COALESCE(SUM(bytes_down_delta),0) AS down
                 FROM traffic_sample
                 WHERE ts >= ?1
                 GROUP BY bucket
                 ORDER BY bucket",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since_ms, bucket_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Aggregate traffic samples for a single PID into time buckets.
    pub fn series_pid(&self, pid: u32, since_ms: i64, bucket_ms: i64) -> Result<Vec<(i64, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT (ts / ?3) * ?3 AS bucket,
                        COALESCE(SUM(bytes_up_delta),0) AS up,
                        COALESCE(SUM(bytes_down_delta),0) AS down
                 FROM traffic_sample
                 WHERE ts >= ?1 AND pid = ?2
                 GROUP BY bucket
                 ORDER BY bucket",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since_ms, pid as i64, bucket_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Per-process totals within a time range (for time-range totals).
    pub fn totals_range(&self, from_ms: i64, to_ms: i64) -> Result<Vec<(u32, String, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT p.pid, p.name,
                        COALESCE(SUM(s.bytes_up_delta),0) AS up,
                        COALESCE(SUM(s.bytes_down_delta),0) AS down
                 FROM process p
                 JOIN traffic_sample s ON s.pid = p.pid AND s.ts >= ?1 AND s.ts <= ?2
                 GROUP BY p.pid, p.name
                 HAVING up > 0 OR down > 0
                 ORDER BY (up + down) DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![from_ms, to_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Upsert a connection snapshot. The key includes started_at (= first_seen)
    /// so repeated snapshots of the same connection update one row.
    pub fn upsert_connection(
        &self,
        pid: u32,
        protocol: i64,
        remote_ip: &str,
        remote_port: u16,
        started_at: i64,
        ended_at: Option<i64>,
        up: i64,
        down: i64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO connection (pid, protocol, remote_ip, remote_port, started_at, ended_at, bytes_up, bytes_down)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(pid, remote_ip, remote_port, started_at) DO UPDATE SET ended_at=excluded.ended_at, bytes_up=excluded.bytes_up, bytes_down=excluded.bytes_down",
            params![pid as i64, protocol, remote_ip, remote_port as i64, started_at, ended_at, up, down],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Need a unique index for the upsert conflict target. Created here so old
    /// DBs get it too.
    pub fn ensure_connection_index(&self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_conn_unique
             ON connection(pid, remote_ip, remote_port, started_at);",
        )
        .map_err(|e| e.to_string())
    }

    /// Historical connections for a PID, newest first.
    /// Returns (ip, port, started_at, ended_at, up, down).
    pub fn connections_for_pid(&self, pid: u32, limit: i64) -> Result<Vec<(String, i64, i64, Option<i64>, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT remote_ip, remote_port, started_at, ended_at, bytes_up, bytes_down
                 FROM connection WHERE pid = ?1
                 ORDER BY started_at DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![pid as i64, limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Connection duration stats for a PID: count, avg seconds, max seconds.
    pub fn connection_stats(&self, pid: u32) -> Result<(i64, f64, f64), String> {
        let conn = self.conn.lock().unwrap();
        let (count, avg_ms, max_ms): (i64, Option<f64>, Option<f64>) = conn
            .query_row(
                "SELECT COUNT(*), AVG(ended_at - started_at), MAX(ended_at - started_at)
                 FROM connection
                 WHERE pid = ?1 AND ended_at IS NOT NULL AND ended_at > started_at",
                params![pid as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        Ok((count, avg_ms.unwrap_or(0.0) / 1000.0, max_ms.unwrap_or(0.0) / 1000.0))
    }

    /// All historical processes from the process table, with traffic totals.
    /// Returns (pid, name, path, up, down, last_seen).
    pub fn historical_processes(&self) -> Result<Vec<(u32, String, String, i64, i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT p.pid, p.name, p.path,
                        COALESCE(SUM(s.bytes_up_delta),0) AS up,
                        COALESCE(SUM(s.bytes_down_delta),0) AS down,
                        p.last_seen
                 FROM process p
                 LEFT JOIN traffic_sample s ON s.pid = p.pid
                 GROUP BY p.pid, p.name, p.path
                 ORDER BY (up + down) DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Persist one power sample row.
    pub fn add_power_sample(
        &self,
        ts: i64,
        pid: u32,
        cpu_time_ms: i64,
        cpu_cores: f64,
        mem_bytes: i64,
        mem_integral: f64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO power_sample (ts, pid, cpu_time_ms, cpu_cores, mem_bytes, mem_integral)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ts, pid as i64, cpu_time_ms, cpu_cores, mem_bytes, mem_integral],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Aggregate power samples for a PID into time buckets.
    /// Returns Vec<(bucket_ts, avg_cores, avg_mem_bytes, max_integral)>.
    pub fn power_series(&self, pid: u32, since_ms: i64, bucket_ms: i64) -> Result<Vec<(i64, f64, f64, f64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT (ts / ?3) * ?3 AS bucket,
                        AVG(cpu_cores) AS cores,
                        AVG(mem_bytes) AS mem,
                        MAX(mem_integral) AS integral
                 FROM power_sample
                 WHERE ts >= ?1 AND pid = ?2
                 GROUP BY bucket
                 ORDER BY bucket",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![since_ms, pid as i64, bucket_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Aggregate power samples per PID within a time range.
    /// Returns (pid, name, path, cpu_delta_ms, avg_cores, avg_mem, integral_delta).
    pub fn power_totals_range(
        &self,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<Vec<(u32, String, String, i64, f64, f64, f64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT s.pid, p.name, p.path,
                        MAX(s.cpu_time_ms) - MIN(s.cpu_time_ms) AS cpu_delta,
                        AVG(s.cpu_cores) AS avg_cores,
                        AVG(s.mem_bytes) AS avg_mem,
                        MAX(s.mem_integral) - MIN(s.mem_integral) AS integral_delta
                 FROM power_sample s
                 JOIN process p ON p.pid = s.pid
                 WHERE s.ts >= ?1 AND s.ts <= ?2
                 GROUP BY s.pid, p.name, p.path
                 HAVING cpu_delta > 0 OR integral_delta > 0
                 ORDER BY integral_delta DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![from_ms, to_ms], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Database statistics: sample count, first/last sample timestamps.
    pub fn stats(&self) -> Result<(i64, Option<i64>, Option<i64>), String> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM traffic_sample", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let first: Option<i64> = conn.query_row("SELECT MIN(ts) FROM traffic_sample", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let last: Option<i64> = conn.query_row("SELECT MAX(ts) FROM traffic_sample", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        Ok((count, first, last))
    }

    pub fn purge_before(&self, ts_ms: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM traffic_sample WHERE ts < ?1", params![ts_ms])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM power_sample WHERE ts < ?1", params![ts_ms])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
