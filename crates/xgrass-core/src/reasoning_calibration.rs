//! SQLite-backed thinking-budget calibrator. One `meta` JSON blob, no schema
//! change.

use std::sync::Mutex;

use xgrass_harness::reasoning_guard::{
    CalibrationKey, CalibrationStore, GuardMode, GuardSettings, PolicySnapshot,
    ReasoningCalibrator, ReasoningSample, CALIBRATION_META_KEY,
};

use crate::db::Db;

static STORE_LOCK: Mutex<()> = Mutex::new(());

struct SqliteCalibrator {
    db: Db,
    adaptive: GuardMode,
}

impl SqliteCalibrator {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            adaptive: GuardSettings::from_env().adaptive,
        }
    }
}

impl ReasoningCalibrator for SqliteCalibrator {
    fn snapshot(&self, key: &CalibrationKey) -> PolicySnapshot {
        let _lock = STORE_LOCK.lock().expect("calibration lock");
        load_store(&self.db).snapshot(key, self.adaptive)
    }

    fn record(&self, sample: ReasoningSample) {
        let _lock = STORE_LOCK.lock().expect("calibration lock");
        let mut store = load_store(&self.db);
        store.record(sample, self.adaptive);
        if let Ok(json) = serde_json::to_string(&store) {
            if let Err(error) = self.db.meta_set(CALIBRATION_META_KEY, &json) {
                tracing::warn!("reasoning calibration persist: {error}");
            }
        }
    }
}

fn load_store(db: &Db) -> CalibrationStore {
    match db.meta_get(CALIBRATION_META_KEY) {
        Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_default(),
        _ => CalibrationStore::default(),
    }
}

/// Shared calibrator for the lead loop and every worker.
pub fn sqlite_calibrator(db: Db) -> std::sync::Arc<dyn ReasoningCalibrator> {
    std::sync::Arc::new(SqliteCalibrator::new(db))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgrass_harness::reasoning_guard::{CalibratorState, RequestStage, SampleClass};

    #[test]
    fn round_trips_through_meta() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let calibrator = SqliteCalibrator::new(db.clone());
        calibrator.record(ReasoningSample {
            at_ms: 1,
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            role: "lead".into(),
            effort: "high".into(),
            stage: RequestStage::FollowUp,
            class: SampleClass::A,
            reasoning_tokens: 100,
            duration_ms: 10,
            truncated: false,
            open_sampled: false,
            unlimited: false,
        });
        let raw = db.meta_get(CALIBRATION_META_KEY).unwrap().unwrap();
        assert!(raw.contains("deepseek"));
        let reloaded = SqliteCalibrator::new(db);
        let snap = reloaded.snapshot(&CalibrationKey {
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            effort: "high".into(),
            role: "lead".into(),
        });
        assert_eq!(snap.follow_up_budget, Some(16_384));
    }

    #[test]
    fn unlimited_samples_round_trip_in_unlimited_maps() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let calibrator = SqliteCalibrator::new(db.clone());
        calibrator.record(ReasoningSample {
            at_ms: 1,
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            role: "lead".into(),
            effort: "high".into(),
            stage: RequestStage::FollowUp,
            class: SampleClass::A,
            reasoning_tokens: 80_000,
            duration_ms: 10,
            truncated: false,
            open_sampled: false,
            unlimited: true,
        });
        let raw = db.meta_get(CALIBRATION_META_KEY).unwrap().unwrap();
        assert!(raw.contains("unlimitedFollowUp"));
        let store: CalibrationStore = serde_json::from_str(&raw).expect("calibration json");
        let key = CalibrationKey {
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            effort: "high".into(),
            role: "lead".into(),
        };
        assert!(store.follow_up.get(&key.as_str()).is_none());
        let bucket = store.unlimited_follow_up.get(&key.as_str()).unwrap();
        assert_eq!(bucket.samples.len(), 1);
        assert!(bucket.samples[0].unlimited);
        assert_eq!(bucket.samples[0].reasoning_tokens, 80_000);
        let snap = SqliteCalibrator::new(db).snapshot(&key);
        assert_eq!(snap.follow_up_budget, Some(16_384));
        assert_eq!(snap.follow_up_state, CalibratorState::Collecting);
    }
}
