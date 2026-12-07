//! Persistent reminder records and their RRULE-derived timing.

use std::sync::{Arc, RwLock};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Db;
use crate::rrule::{self, ParsedRule};

pub const ONLY_TARGET: &str = "this_session";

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
            .filter(|record| record.next_at.is_some_and(|next| next <= now_ms))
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
        if rrule_text.is_none() {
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

    /// Stop a record whose stored RRULE can no longer be parsed. The record is
    /// kept so the user can still see it in history.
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
        }
        Ok(removed)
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
