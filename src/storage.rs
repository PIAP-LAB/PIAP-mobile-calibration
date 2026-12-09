use std::fs;
use std::path::PathBuf;

use directories::ProjectDirs;

use crate::models::{DeviceKind, DeviceStore, HumidityTempCurve};

/// Returns the base directory for persistent application data.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = crate::db::android_files_dir() {
        return dir;
    }
    if let Some(proj) = ProjectDirs::from("pl", "piap", "calibration-suite") {
        return proj.data_local_dir().to_path_buf();
    }
    PathBuf::from("piap_calibration_data")
}

/// Returns the full path to the legacy serialized device store JSON file.
pub fn store_file_path() -> PathBuf {
    data_dir().join("devices.json")
}

/// Returns the full path to the PIAP core-compatible SQLite database file.
pub fn db_file_path() -> PathBuf {
    data_dir().join("wzorce.db")
}

/// Migrates any legacy flat `Humidity` devices into `humidity_curves` at 25 °C.
pub fn normalize_store(mut store: DeviceStore) -> DeviceStore {
    for dev in &mut store.devices {
        if dev.kind == DeviceKind::Humidity
            && dev.humidity_curves.is_empty()
            && !dev.corrections.is_empty()
        {
            let mut pts = std::mem::take(&mut dev.corrections);
            pts.sort_by(|a, b| a.x.total_cmp(&b.x));
            dev.humidity_curves = vec![HumidityTempCurve {
                temperature_c: 25.0,
                corrections: pts,
            }];
        }
    }
    store
}

/// Loads saved devices from `wzorce.db`, migrating legacy `devices.json` if present.
pub fn load_store() -> DeviceStore {
    let db_path = db_file_path();
    if db_path.exists() {
        return crate::db::load_from_sqlite_path(&db_path)
            .map(|(s, _)| s)
            .unwrap_or_default();
    }

    let legacy_path = store_file_path();
    if !legacy_path.exists() {
        return DeviceStore::default();
    }

    let store = match fs::read_to_string(&legacy_path) {
        Ok(raw) => serde_json::from_str(&raw)
            .map(normalize_store)
            .unwrap_or_default(),
        Err(_) => DeviceStore::default(),
    };
    if !store.devices.is_empty() {
        let _ = save_store(&store);
    }
    store
}

/// Persists the device store to `wzorce.db` in PIAP core SQLite format.
pub fn save_store(store: &DeviceStore) -> Result<(), String> {
    crate::db::save_to_sqlite_path(&db_file_path(), store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CorrectionPoint, Device};

    #[test]
    fn device_store_round_trips_through_json_with_humidity_curves() {
        let store = DeviceStore {
            devices: vec![
                Device::new(
                    "TEMP-1",
                    "Test Temperature Sensor",
                    DeviceKind::Temperature,
                    vec![
                        CorrectionPoint { x: 0.0, y: 0.03 },
                        CorrectionPoint { x: 50.0, y: -0.11 },
                    ],
                ),
                Device::new_humidity(
                    "HUM-1",
                    "Test Humidity Sensor",
                    vec![
                        HumidityTempCurve {
                            temperature_c: 20.0,
                            corrections: vec![
                                CorrectionPoint { x: 20.0, y: 0.5 },
                                CorrectionPoint { x: 80.0, y: -0.5 },
                            ],
                        },
                        HumidityTempCurve {
                            temperature_c: 25.0,
                            corrections: vec![
                                CorrectionPoint { x: 15.0, y: 0.8 },
                                CorrectionPoint { x: 85.0, y: -0.9 },
                            ],
                        },
                    ],
                ),
            ],
        };
        let json = serde_json::to_string(&store).unwrap();
        let decoded: DeviceStore = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, store);
    }

    #[test]
    fn normalize_store_migrates_legacy_humidity_device() {
        let legacy_json = r#"{
            "devices": [
                {
                    "id": "h-legacy",
                    "code": "H0",
                    "full_name": "Legacy RH Probe",
                    "kind": "Humidity",
                    "corrections": [
                        {"x": 80.0, "y": -0.5},
                        {"x": 20.0, "y": 0.5}
                    ]
                }
            ]
        }"#;
        let decoded: DeviceStore = serde_json::from_str(legacy_json).unwrap();
        let normalized = normalize_store(decoded);
        let dev = &normalized.devices[0];
        assert!(dev.corrections.is_empty());
        assert_eq!(dev.humidity_curves.len(), 1);
        assert_eq!(dev.humidity_curves[0].temperature_c, 25.0);
        assert_eq!(dev.humidity_curves[0].corrections[0].x, 20.0);
    }
}
