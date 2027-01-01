//! Persistent reminder records and their RRULE-derived timing.

use std::sync::{Arc, RwLock};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{Db, ScheduleDelivery};
use crate::rrule::{self, ParsedRule};

pub const ONLY_TARGET: &str = "this_session";
/// Delivery retention: at most this many records per schedule.
pub const DELIVERY_RETENTION_COUNT: usize = 50;
/// Delivery retention window in milliseconds (30 days).
pub const DELIVERY_RETENTION_MS: i64 = 30 * 86_400_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRecord {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub rrule: String,
    pub target: String,
    /// Human frequency label rendered by the transcript card.
    pub frequency: String,
    pub time_zone: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub next_at: Option<i64>,
    pub last_fired_at: Option<i64>,
    pub last_occurrence_at: Option<i64>,
    /// Old rows without this field deserialize as `false`.
    #[serde(default)]
    pub paused: bool,
}

impl ScheduleRecord {
    pub fn next_datetime(&self) -> Option<DateTime<Utc>> {
        self.next_at
            .and_then(|ms| Utc.timestamp_millis_opt(ms).single())
    }
}

#[derive(Clone)]
pub struct ScheduleStore {
    db: Db,
    records: Arc<RwLock<Vec<ScheduleRecord>>>,
}

impl ScheduleStore {
    pub fn load(db: &Db) -> Result<Self, String> {
        Ok(Self {
            db: db.clone(),
            records: Arc::new(RwLock::new(db.load_schedules())),
        })
    }

    pub fn list(&self) -> Vec<ScheduleRecord> {
        self.records.read().expect("schedules lock").clone()
    }

    pub fn get(&self, id: &str) -> Option<ScheduleRecord> {
        self.records
            .read()
            .expect("schedules lock")
            .iter()
            .find(|record| record.id == id)
            .cloned()
    }

    pub fn due_before(&self, now: DateTime<Utc>) -> Vec<ScheduleRecord> {
        let now_ms = now.timestamp_millis();
        self.records
            .read()
            .expect("schedules lock")
            .iter()
            .filter(|record| !record.paused && record.next_at.is_some_and(|next| next <= now_ms))
            .cloned()
            .collect()
    }

    pub fn create(
        &self,
        title: &str,
        prompt: &str,
        rrule_text: &str,
        target: &str,
        now: DateTime<Utc>,
    ) -> Result<ScheduleRecord, String> {
        let rule = rrule::parse(rrule_text)?;
        let target = validate_target(target)?;
        let schedule = build_record(
            Uuid::new_v4().to_string(),
            title,
            prompt,
            target,
            &rule,
            now.timestamp_millis(),
            None,
            now,
        );
        self.records
            .write()
            .expect("schedules lock")
            .push(schedule.clone());
        self.save()?;
        Ok(schedule)
    }

    pub fn edit(
        &self,
        id: &str,
        title: Option<&str>,
        prompt: Option<&str>,
        rrule_text: Option<&str>,
        target: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<ScheduleRecord, String> {
        let mut records = self.records.write().expect("schedules lock");
        let current = records
            .iter()
            .find(|record| record.id == id)
            .cloned()
            .ok_or_else(|| format!("schedule not found: {id}"))?;
        let rule = match rrule_text {
            Some(text) => rrule::parse(text)?,
            None => rrule::parse(&current.rrule)?,
        };
        let new_target = match target {
            Some(value) => validate_target(value)?.to_string(),
            None => current.target.clone(),
        };
        let mut record = build_record(
            current.id.clone(),
            title.unwrap_or(&current.title),
            prompt.unwrap_or(&current.prompt),
            &new_target,
            &rule,
            current.created_at,
            Some(current.last_fired_at),
            now,
        );
        record.paused = current.paused;
        if current.paused {
            record.next_at = None;
        } else if rrule_text.is_none() {
            // Editing only the title/prompt must not skip the reminder that is
            // already waiting.
            record.next_at = current.next_at;
            record.last_occurrence_at = current.last_occurrence_at;
        }
        if let Some(slot) = records.iter_mut().find(|record| record.id == id) {
            *slot = record.clone();
        }
        drop(records);
        self.save()?;
        Ok(record)
    }

    pub fn mark_fired(
        &self,
        id: &str,
        latest_due: DateTime<Utc>,
        next: Option<DateTime<Utc>>,
    ) -> Result<Option<ScheduleRecord>, String> {
        let mut records = self.records.write().expect("schedules lock");
        let Some(record) = records.iter_mut().find(|record| record.id == id) else {
            return Ok(None);
        };
        record.last_occurrence_at = Some(latest_due.timestamp_millis());
        record.last_fired_at = Some(Utc::now().timestamp_millis());
        record.next_at = next.map(|d| d.timestamp_millis());
        let copy = record.clone();
        drop(records);
        self.save()?;
        Ok(Some(copy))
    }

    /// Pause a schedule: keep the record, clear its next occurrence and leave
    /// other fields untouched.
    pub fn pause(&self, id: &str) -> Result<ScheduleRecord, String> {
        let mut records = self.records.write().expect("schedules lock");
        let Some(record) = records.iter_mut().find(|record| record.id == id) else {
            return Err(format!("schedule not found: {id}"));
        };
        record.paused = true;
        record.next_at = None;
        record.updated_at = Utc::now().timestamp_millis();
        let copy = record.clone();
        drop(records);
        self.save()?;
        Ok(copy)
    }

    /// Resume a paused schedule. Returns `not_future` (keeping it paused) when
    /// the stored rule has no future occurrence.
    pub fn resume(&self, id: &str, now: DateTime<Utc>) -> Result<ScheduleRecord, String> {
        let mut records = self.records.write().expect("schedules lock");
        let Some(index) = records.iter().position(|record| record.id == id) else {
            return Err(format!("schedule not found: {id}"));
        };
        let record = records[index].clone();
        let rule = rrule::parse(&record.rrule)?;
        let Some(next) = rule.next_after(now) else {
            return Err("not_future: the schedule has no future occurrence".to_string());
        };
        records[index].paused = false;
        records[index].next_at = Some(next.timestamp_millis());
        records[index].updated_at = now.timestamp_millis();
        let copy = records[index].clone();
        drop(records);
        self.save()?;
        Ok(copy)
    }

    /// Stop a record whose stored RRULE can no longer be parsed. The record is
    /// kept so the user can still see it in history and stays not paused (it
    /// is ended, not paused).
    pub fn clear_next(&self, id: &str) -> Result<(), String> {
        let mut records = self.records.write().expect("schedules lock");
        if let Some(record) = records.iter_mut().find(|record| record.id == id) {
            record.next_at = None;
            record.updated_at = Utc::now().timestamp_millis();
        }
        drop(records);
        self.save()
    }

    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let mut records = self.records.write().expect("schedules lock");
        let before = records.len();
        records.retain(|record| record.id != id);
        let removed = records.len() != before;
        drop(records);
        if removed {
            self.save()?;
            self.db.delete_schedule_deliveries(id)?;
        }
        Ok(removed)
    }

    /// Delete every ended schedule (`!paused && next_at == None`) together
    /// with its saved delivery records.
    pub fn clear_ended(&self) -> Result<usize, String> {
        let mut records = self.records.write().expect("schedules lock");
        let removed_ids: Vec<String> = records
            .iter()
            .filter(|record| !record.paused && record.next_at.is_none())
            .map(|record| record.id.clone())
            .collect();
        records.retain(|record| record.paused || record.next_at.is_some());
        drop(records);
        if removed_ids.is_empty() {
            return Ok(0);
        }
        self.save()?;
        for id in &removed_ids {
            self.db.delete_schedule_deliveries(id)?;
        }
        Ok(removed_ids.len())
    }

    /// Append one delivery record and enforce the 50-row / 30-day retention.
    pub fn append_delivery(
        &self,
        schedule_id: &str,
        occurred_at: i64,
        source: &str,
    ) -> Result<ScheduleDelivery, String> {
        let delivery = ScheduleDelivery {
            id: Uuid::new_v4().to_string(),
            schedule_id: schedule_id.to_string(),
            occurred_at,
            source: source.to_string(),
        };
        self.db.insert_schedule_delivery(&delivery)?;
        self.db.prune_schedule_deliveries(
            schedule_id,
            occurred_at.saturating_sub(DELIVERY_RETENTION_MS),
            DELIVERY_RETENTION_COUNT,
        )?;
        Ok(delivery)
    }

    /// Saved delivery records for one schedule, newest first.
    pub fn list_deliveries(&self, id: &str, limit: usize) -> Result<Vec<ScheduleDelivery>, String> {
        self.db.load_schedule_deliveries(id, limit)
    }

    pub fn save(&self) -> Result<(), String> {
        let records = self.records.read().expect("schedules lock").clone();
        self.db.save_schedules(&records)
    }
}

fn build_record(
    id: String,
    title: &str,
    prompt: &str,
    target: &str,
    rule: &ParsedRule,
    created_at: i64,
    preserve_fired: Option<Option<i64>>,
    now: DateTime<Utc>,
) -> ScheduleRecord {
    ScheduleRecord {
        id,
        title: title.trim().to_string(),
        prompt: prompt.trim().to_string(),
        rrule: rule.expression.clone(),
        target: target.to_string(),
        frequency: rule.summary.clone(),
        time_zone: rule.time_zone.clone(),
        created_at,
        updated_at: now.timestamp_millis(),
        next_at: rule.next_after(now).map(|d| d.timestamp_millis()),
        last_fired_at: preserve_fired.flatten(),
        last_occurrence_at: None,
        paused: false,
    }
}

fn validate_target(target: &str) -> Result<&str, String> {
    let target = target.trim();
    if target.is_empty() {
        return Ok(ONLY_TARGET);
    }
    match target {
        ONLY_TARGET => Ok(ONLY_TARGET),
        "new" | "new_once" => Err(format!(
            "target `{target}` is not available in this single-conversation app; use `{ONLY_TARGET}`"
        )),
        other => Err(format!("unknown target `{other}`; use `{ONLY_TARGET}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("xgrass-schedule-{}", Uuid::new_v4()))
    }

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).single().unwrap()
    }

    #[test]
    fn pause_resume_ended_and_due_filter() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let now = at(2026, 1, 1, 8, 0, 0);
        let active = store
            .create(
                "daily",
                "prompt",
                "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY",
                "this_session",
                now,
            )
            .unwrap();
        assert!(!active.paused);
        assert_eq!(
            active.next_at,
            Some(at(2026, 1, 1, 9, 0, 0).timestamp_millis())
        );
        assert_eq!(store.due_before(at(2026, 1, 1, 9, 0, 0)).len(), 1);

        let paused = store.pause(&active.id).unwrap();
        assert!(paused.paused);
        assert_eq!(paused.next_at, None);
        assert!(store.due_before(at(2026, 1, 1, 10, 0, 0)).is_empty());
        // Editing text on a paused record keeps it paused.
        let edited = store
            .edit(&active.id, Some("renamed"), None, None, None, now)
            .unwrap();
        assert!(edited.paused);
        assert_eq!(edited.next_at, None);
        // Resume recomputes the next occurrence.
        let resumed = store.resume(&active.id, now).unwrap();
        assert!(!resumed.paused);
        assert_eq!(
            resumed.next_at,
            Some(at(2026, 1, 1, 9, 0, 0).timestamp_millis())
        );

        // Ended: one-shot in the past.
        let ended = store
            .create(
                "once",
                "prompt",
                "DTSTART:20250101T090000Z\nRRULE:FREQ=DAILY;COUNT=1",
                "this_session",
                now,
            )
            .unwrap();
        assert!(!ended.paused);
        assert_eq!(ended.next_at, None);
        let paused_ended = store.pause(&ended.id).unwrap();
        assert!(paused_ended.paused);
        let error = store.resume(&ended.id, now).unwrap_err();
        assert!(error.starts_with("not_future"), "{error}");
        let still = store.get(&ended.id).unwrap();
        assert!(still.paused);
        assert_eq!(still.next_at, None);

        // clear_ended removes ended (not paused) rows and keeps active/paused.
        let cleared = store.clear_ended().unwrap();
        assert_eq!(cleared, 0);
        store.pause(&ended.id).unwrap();
        let another_ended = store
            .create(
                "ended two",
                "prompt",
                "DTSTART:20250101T090000Z\nRRULE:FREQ=DAILY;COUNT=1",
                "this_session",
                now,
            )
            .unwrap();
        assert_eq!(store.clear_ended().unwrap(), 1);
        assert!(store.get(&another_ended.id).is_none());
        assert!(store.get(&ended.id).is_some());
        assert!(store.get(&active.id).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_rows_without_paused_deserialize_as_false() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        db.connection()
            .execute(
                "INSERT INTO schedules (id, data) VALUES (?1, ?2)",
                rusqlite::params![
                    "legacy",
                    r#"{"id":"legacy","title":"t","prompt":"p","rrule":"DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY","target":"this_session","frequency":"每天","timeZone":"UTC","createdAt":1,"updatedAt":1,"nextAt":null,"lastFiredAt":null,"lastOccurrenceAt":null}"#
                ],
            )
            .unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let record = store.get("legacy").unwrap();
        assert!(!record.paused);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deliveries_prune_to_fifty_rows_and_thirty_days_and_delete_with_schedule() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let now = at(2026, 1, 1, 8, 0, 0);
        let record = store
            .create(
                "daily",
                "prompt",
                "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY",
                "this_session",
                now,
            )
            .unwrap();
        let base = at(2025, 12, 1, 0, 0, 0).timestamp_millis();
        for i in 0..55 {
            store
                .append_delivery(
                    &record.id,
                    base + i * 1000,
                    if i == 54 { "run_now" } else { "scheduled" },
                )
                .unwrap();
        }
        let deliveries = store.list_deliveries(&record.id, 100).unwrap();
        assert_eq!(deliveries.len(), 50);
        assert_eq!(deliveries[0].source, "run_now");
        assert_eq!(deliveries[0].occurred_at, base + 54_000);
        // A newer append older than 30 days relative to ... first drop rows
        // older than 30 days before the new occurrence.
        let later = base + 40 * 86_400_000;
        store
            .append_delivery(&record.id, later, "scheduled")
            .unwrap();
        let deliveries = store.list_deliveries(&record.id, 100).unwrap();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].occurred_at, later);
        assert!(store.list_deliveries(&record.id, 0).unwrap().is_empty());
        // Deleting the schedule removes its delivery rows.
        store.delete(&record.id).unwrap();
        assert!(store
            .db
            .load_schedule_deliveries(&record.id, 100)
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_reloads_and_edits_a_reminder() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let now = Utc::now();
        let record = store
            .create(
                "喝水提醒",
                "喝一杯水",
                "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=1",
                "this_session",
                now,
            )
            .unwrap();
        assert_eq!(record.frequency, "仅一次");
        assert_eq!(store.list().len(), 1);

        let reloaded = ScheduleStore::load(&db).unwrap();
        assert_eq!(reloaded.get(&record.id).unwrap().title, "喝水提醒");

        let edited = reloaded
            .edit(&record.id, Some("喝水"), None, None, None, now)
            .unwrap();
        assert_eq!(edited.title, "喝水");
        assert_eq!(edited.created_at, record.created_at);

        let err = store
            .create(
                "x",
                "x",
                "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY",
                "new",
                now,
            )
            .unwrap_err();
        assert!(err.contains("this_session"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
