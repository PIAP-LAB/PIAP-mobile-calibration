use std::collections::HashMap;
use std::fs::{self, File};
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use rusqlite::{params, Connection, OpenFlags};
use uuid::Uuid;

use crate::models::{
    CorrectionPoint, Device, DeviceKind, DeviceStore, HumidityTempCurve, StandardMetadata,
};

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";
const DEFAULT_HUMIDITY_TEMP_C: f64 = 25.0;
const TEMP_MATCH_EPS: f64 = 1e-6;

/// Conflict resolution strategy when importing an external SQLite database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Add new devices and update existing ones matching `(code, kind)`.
    Merge,
    /// Replace the entire local store with the imported devices.
    Replace,
}

/// Summary statistics returned after loading and applying a SQLite database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub standards_read: usize,
    pub devices_added: usize,
    pub devices_updated: usize,
    pub corrections_imported: usize,
    pub uncertainty_budgets_found: usize,
}

struct RawStandardRow {
    id: i64,
    code: String,
    name: String,
    serial_number: Option<String>,
    inventory_number: Option<String>,
    device_type: String,
    certificate_number: Option<String>,
    certificate_date: Option<String>,
    probe_info: Option<String>,
    notes: Option<String>,
}

#[derive(Default)]
struct GroupedCorrections {
    temp_pts: Vec<CorrectionPoint>,
    hum_slices: Vec<HumidityTempCurve>,
}

/// Initializes the `PIAP core`-compatible `reference_standard` and `reference_correction` schema.
pub fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS reference_standard (
            id INTEGER NOT NULL,
            code VARCHAR NOT NULL,
            name VARCHAR NOT NULL,
            serial_number VARCHAR,
            inventory_number VARCHAR,
            device_type VARCHAR NOT NULL,
            certificate_number VARCHAR,
            certificate_date VARCHAR,
            probe_info VARCHAR,
            notes VARCHAR,
            PRIMARY KEY (id)
        );
        CREATE INDEX IF NOT EXISTS ix_reference_standard_code ON reference_standard (code);
        CREATE INDEX IF NOT EXISTS ix_reference_standard_name ON reference_standard (name);
        CREATE TABLE IF NOT EXISTS reference_correction (
            id INTEGER NOT NULL,
            standard_id INTEGER NOT NULL,
            parameter VARCHAR NOT NULL,
            nominal_point FLOAT NOT NULL,
            standard_reading FLOAT,
            correction FLOAT NOT NULL,
            unit VARCHAR NOT NULL,
            condition_temp FLOAT,
            notes VARCHAR,
            PRIMARY KEY (id),
            FOREIGN KEY(standard_id) REFERENCES reference_standard (id)
        );
        CREATE INDEX IF NOT EXISTS ix_reference_correction_standard_id ON reference_correction (standard_id);
        CREATE INDEX IF NOT EXISTS ix_reference_correction_nominal_point ON reference_correction (nominal_point);",
    )
}

fn verify_sqlite_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < SQLITE_MAGIC.len() || &bytes[..SQLITE_MAGIC.len()] != SQLITE_MAGIC {
        return Err("Selected file is not a valid SQLite 3 database.".to_string());
    }
    Ok(())
}

fn table_exists(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![name],
        |row| row.get::<_, i64>(0),
    )
    .map(|flag| flag != 0)
}

/// Loads calibration standards and correction curves from a `PIAP core` SQLite file.
pub fn load_from_sqlite_path(path: &Path) -> Result<(DeviceStore, ImportReport), String> {
    let mut header = [0u8; 16];
    let mut file =
        File::open(path).map_err(|e| format!("Failed to open database {}: {e}", path.display()))?;
    file.read_exact(&mut header)
        .map_err(|_| "Selected file is not a valid SQLite 3 database.".to_string())?;
    verify_sqlite_header(&header)?;
    drop(file);

    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Failed to open SQLite database: {e}"))?;

    let mut report = ImportReport::default();

    if table_exists(&conn, "uncertainty_budget")
        .map_err(|e| format!("Failed to inspect uncertainty_budget table: {e}"))?
    {
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM uncertainty_budget", [], |row| {
                row.get(0)
            })
            .map_err(|e| format!("Failed to count uncertainty_budget rows: {e}"))?;
        report.uncertainty_budgets_found = usize::try_from(count).unwrap_or(0);
    }

    if !table_exists(&conn, "reference_standard")
        .map_err(|e| format!("Failed to inspect database tables: {e}"))?
    {
        return Ok((DeviceStore::default(), report));
    }

    let mut stmt = conn
        .prepare(
            "SELECT id, code, name, serial_number, inventory_number, device_type,
                    certificate_number, certificate_date, probe_info, notes
             FROM reference_standard
             ORDER BY id ASC",
        )
        .map_err(|e| format!("Failed to query reference_standard: {e}"))?;

    let standards = stmt
        .query_map([], |row| {
            Ok(RawStandardRow {
                id: row.get(0)?,
                code: row.get(1)?,
                name: row.get(2)?,
                serial_number: row.get(3)?,
                inventory_number: row.get(4)?,
                device_type: row.get(5)?,
                certificate_number: row.get(6)?,
                certificate_date: row.get(7)?,
                probe_info: row.get(8)?,
                notes: row.get(9)?,
            })
        })
        .map_err(|e| format!("Failed to read reference_standard rows: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to decode reference_standard row: {e}"))?;

    let mut by_standard: HashMap<i64, GroupedCorrections> = HashMap::new();

    if table_exists(&conn, "reference_correction")
        .map_err(|e| format!("Failed to inspect reference_correction table: {e}"))?
    {
        let mut c_stmt = conn
            .prepare(
                "SELECT standard_id, parameter, nominal_point, standard_reading, correction, condition_temp
                 FROM reference_correction
                 ORDER BY standard_id ASC, id ASC",
            )
            .map_err(|e| format!("Failed to query reference_correction: {e}"))?;

        let rows = c_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, f64>(2)?,
                    row.get::<_, Option<f64>>(3)?,
                    row.get::<_, f64>(4)?,
                    row.get::<_, Option<f64>>(5)?,
                ))
            })
            .map_err(|e| format!("Failed to read reference_correction rows: {e}"))?;

        for row_res in rows {
            let (
                standard_id,
                parameter,
                nominal_point,
                standard_reading,
                correction,
                condition_temp,
            ) = row_res.map_err(|e| format!("Failed to decode reference_correction row: {e}"))?;

            let x = standard_reading.unwrap_or(nominal_point);
            let y = correction;
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let pt = CorrectionPoint { x, y };
            let entry = by_standard.entry(standard_id).or_default();

            match parameter.trim().to_ascii_lowercase().as_str() {
                "temperature" => {
                    entry.temp_pts.push(pt);
                    report.corrections_imported += 1;
                }
                "humidity" => {
                    let temp_c = condition_temp
                        .filter(|v| v.is_finite())
                        .unwrap_or(DEFAULT_HUMIDITY_TEMP_C);
                    if let Some(slice) = entry
                        .hum_slices
                        .iter_mut()
                        .find(|s| (s.temperature_c - temp_c).abs() <= TEMP_MATCH_EPS)
                    {
                        slice.corrections.push(pt);
                    } else {
                        entry.hum_slices.push(HumidityTempCurve {
                            temperature_c: temp_c,
                            corrections: vec![pt],
                        });
                    }
                    report.corrections_imported += 1;
                }
                _ => {}
            }
        }
    }

    let mut devices = Vec::new();
    for std_row in standards {
        report.standards_read += 1;
        let metadata = StandardMetadata {
            serial_number: std_row.serial_number,
            inventory_number: std_row.inventory_number,
            device_type: Some(std_row.device_type.clone()),
            certificate_number: std_row.certificate_number,
            certificate_date: std_row.certificate_date,
            probe_info: std_row.probe_info,
            notes: std_row.notes,
        };

        let grouped = by_standard.remove(&std_row.id).unwrap_or_default();
        let has_temp = !grouped.temp_pts.is_empty();
        let has_hum = !grouped.hum_slices.is_empty();

        if has_temp {
            let mut dev = Device::new(
                &std_row.code,
                &std_row.name,
                DeviceKind::Temperature,
                grouped.temp_pts,
            );
            dev.metadata = metadata.clone();
            devices.push(dev);
        }

        if has_hum {
            let mut dev = Device::new_humidity(&std_row.code, &std_row.name, grouped.hum_slices);
            dev.metadata = metadata;
            devices.push(dev);
        } else if !has_temp {
            let dt_lower = std_row.device_type.to_ascii_lowercase();
            let inferred_kind =
                if dt_lower.contains("humidity") && !dt_lower.contains("temperature") {
                    DeviceKind::Humidity
                } else {
                    DeviceKind::Temperature
                };
            let mut dev = Device::new(&std_row.code, &std_row.name, inferred_kind, Vec::new());
            dev.metadata = metadata;
            devices.push(dev);
        }
    }

    Ok((DeviceStore { devices }, report))
}

/// Validates and loads calibration standards from raw SQLite file bytes via a temporary file.
pub fn load_from_sqlite_bytes(bytes: &[u8]) -> Result<(DeviceStore, ImportReport), String> {
    verify_sqlite_header(bytes)?;

    let tmp_dir = crate::storage::data_dir().join("tmp");
    fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Failed to create temporary import directory: {e}"))?;
    let tmp_path = tmp_dir.join(format!("import-{}.db", Uuid::new_v4()));

    fs::write(&tmp_path, bytes).map_err(|e| format!("Failed to stage imported database: {e}"))?;

    let result = load_from_sqlite_path(&tmp_path);
    let _ = fs::remove_file(&tmp_path);
    result
}

/// Applies imported devices onto `target` according to `mode`, updating `report` counts.
pub fn apply_import(
    target: &mut DeviceStore,
    imported: DeviceStore,
    mode: ImportMode,
    report: &mut ImportReport,
) {
    match mode {
        ImportMode::Replace => {
            report.devices_added = imported.devices.len();
            report.devices_updated = 0;
            target.devices = imported.devices;
        }
        ImportMode::Merge => {
            report.devices_added = 0;
            report.devices_updated = 0;
            for mut dev in imported.devices {
                let code_key = dev.code.trim().to_ascii_lowercase();
                if let Some(existing) = target
                    .devices
                    .iter_mut()
                    .find(|d| d.kind == dev.kind && d.code.trim().to_ascii_lowercase() == code_key)
                {
                    dev.id = existing.id.clone();
                    *existing = dev;
                    report.devices_updated += 1;
                } else {
                    target.devices.push(dev);
                    report.devices_added += 1;
                }
            }
        }
    }
}

fn first_non_empty<'a>(items: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
    items
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Persists `store` atomically into a self-contained `PIAP core`-compatible SQLite database.
pub fn save_to_sqlite_path(path: &Path, store: &DeviceStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create database directory: {e}"))?;
    }

    let tmp_path = path.with_extension("db.tmp");
    if tmp_path.exists() {
        let _ = fs::remove_file(&tmp_path);
    }

    let mut conn = Connection::open(&tmp_path).map_err(|e| {
        format!(
            "Failed to create SQLite database {}: {e}",
            tmp_path.display()
        )
    })?;
    conn.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA foreign_keys = ON;")
        .map_err(|e| format!("Failed to configure SQLite pragmas: {e}"))?;
    init_schema(&conn).map_err(|e| format!("Failed to initialize SQLite schema: {e}"))?;

    // Group devices sharing the same lowercase trimmed code while keeping first-seen order.
    let mut groups: Vec<(String, Vec<&Device>)> = Vec::new();
    for dev in &store.devices {
        let key = dev.code.trim().to_ascii_lowercase();
        if let Some((_, list)) = groups.iter_mut().find(|(k, _)| *k == key) {
            list.push(dev);
        } else {
            groups.push((key, vec![dev]));
        }
    }

    {
        let tx = conn
            .transaction()
            .map_err(|e| format!("Failed to start SQLite transaction: {e}"))?;

        for (_key, devs) in groups {
            let has_temp = devs.iter().any(|d| d.kind == DeviceKind::Temperature);
            let has_hum = devs.iter().any(|d| d.kind == DeviceKind::Humidity);

            let device_type = if has_temp && has_hum {
                "temperature_humidity".to_string()
            } else if let Some(dt) =
                first_non_empty(devs.iter().map(|d| d.metadata.device_type.as_deref()))
            {
                dt
            } else if has_hum {
                "humidity".to_string()
            } else {
                "temperature".to_string()
            };

            let code = devs
                .iter()
                .map(|d| d.code.trim())
                .find(|s| !s.is_empty())
                .unwrap_or("DEV")
                .to_string();
            let name = devs
                .iter()
                .map(|d| d.full_name.trim())
                .find(|s| !s.is_empty())
                .unwrap_or(&code)
                .to_string();

            let serial_number =
                first_non_empty(devs.iter().map(|d| d.metadata.serial_number.as_deref()));
            let inventory_number =
                first_non_empty(devs.iter().map(|d| d.metadata.inventory_number.as_deref()));
            let certificate_number = first_non_empty(
                devs.iter()
                    .map(|d| d.metadata.certificate_number.as_deref()),
            );
            let certificate_date =
                first_non_empty(devs.iter().map(|d| d.metadata.certificate_date.as_deref()));
            let probe_info = first_non_empty(devs.iter().map(|d| d.metadata.probe_info.as_deref()));
            let notes = first_non_empty(devs.iter().map(|d| d.metadata.notes.as_deref()));

            tx.execute(
                "INSERT INTO reference_standard (
                    code, name, serial_number, inventory_number, device_type,
                    certificate_number, certificate_date, probe_info, notes
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    code,
                    name,
                    serial_number,
                    inventory_number,
                    device_type,
                    certificate_number,
                    certificate_date,
                    probe_info,
                    notes,
                ],
            )
            .map_err(|e| format!("Failed to insert reference_standard: {e}"))?;

            let standard_id = tx.last_insert_rowid();
            let mut insert_corr = tx
                .prepare_cached(
                    "INSERT INTO reference_correction (
                        standard_id, parameter, nominal_point, standard_reading,
                        correction, unit, condition_temp, notes
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .map_err(|e| format!("Failed to prepare reference_correction insert: {e}"))?;

            for dev in devs {
                match dev.kind {
                    DeviceKind::Temperature => {
                        for pt in &dev.corrections {
                            insert_corr
                                .execute(params![
                                    standard_id,
                                    "temperature",
                                    pt.x + pt.y,
                                    Some(pt.x),
                                    pt.y,
                                    "°C",
                                    Option::<f64>::None,
                                    Option::<String>::None,
                                ])
                                .map_err(|e| {
                                    format!("Failed to insert temperature correction: {e}")
                                })?;
                        }
                    }
                    DeviceKind::Humidity => {
                        for slice in dev.effective_humidity_curves() {
                            for pt in &slice.corrections {
                                insert_corr
                                    .execute(params![
                                        standard_id,
                                        "humidity",
                                        pt.x + pt.y,
                                        Some(pt.x),
                                        pt.y,
                                        "%RH",
                                        Some(slice.temperature_c),
                                        Option::<String>::None,
                                    ])
                                    .map_err(|e| {
                                        format!("Failed to insert humidity correction: {e}")
                                    })?;
                            }
                        }
                    }
                }
            }
        }

        tx.commit()
            .map_err(|e| format!("Failed to commit SQLite transaction: {e}"))?;
    }

    drop(conn);

    if path.exists() {
        fs::remove_file(path)
            .map_err(|e| format!("Failed to replace database {}: {e}", path.display()))?;
    }
    fs::rename(&tmp_path, path)
        .map_err(|e| format!("Failed to finalize database {}: {e}", path.display()))?;

    Ok(())
}

/// Exports the current `DeviceStore` to `exports/wzorce.db` and returns `(bytes, path)`.
pub fn export_to_sqlite_bytes(store: &DeviceStore) -> Result<(Vec<u8>, PathBuf), String> {
    let export_path = crate::storage::data_dir().join("exports").join("wzorce.db");
    save_to_sqlite_path(&export_path, store)?;
    let bytes = fs::read(&export_path).map_err(|e| {
        format!(
            "Failed to read exported database {}: {e}",
            export_path.display()
        )
    })?;
    Ok((bytes, export_path))
}

/// Result of launching a native file picker dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerResult<T> {
    Selected(T),
    Cancelled,
}

/// Returns Android's private app `filesDir` when running on Android, otherwise `None`.
#[must_use]
pub fn android_files_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        static ANDROID_FILES_DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        ANDROID_FILES_DIR
            .get_or_init(|| android_jni::files_dir().ok())
            .clone()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn run_blocking<T, F>(f: F) -> impl Future<Output = T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    struct BlockingFuture<T> {
        state: Arc<Mutex<BlockingState<T>>>,
    }
    struct BlockingState<T> {
        result: Option<T>,
        waker: Option<Waker>,
    }
    impl<T> Future for BlockingFuture<T> {
        type Output = T;

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(val) = guard.result.take() {
                Poll::Ready(val)
            } else {
                guard.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    let state = Arc::new(Mutex::new(BlockingState {
        result: None,
        waker: None,
    }));
    let worker_state = Arc::clone(&state);
    std::thread::spawn(move || {
        let val = f();
        let waker = {
            let mut guard = worker_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.result = Some(val);
            guard.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    });
    BlockingFuture { state }
}

/// Opens the native Android SAF document picker to import a `.db` file without blocking the UI thread.
pub async fn pick_android_import_db_async() -> Result<PickerResult<PathBuf>, String> {
    #[cfg(target_os = "android")]
    {
        run_blocking(android_jni::pick_import_db).await
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Native Android file picker is only available on Android.".to_string())
    }
}

/// Opens the native Android SAF document creator to save an exported `wzorce.db` copy.
pub async fn export_android_db_async(source_path: PathBuf) -> Result<PickerResult<()>, String> {
    #[cfg(target_os = "android")]
    {
        run_blocking(move || android_jni::export_db(&source_path)).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = source_path;
        Ok(PickerResult::Cancelled)
    }
}

#[cfg(target_os = "android")]
mod android_jni {
    use std::path::{Path, PathBuf};

    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

    use super::PickerResult;

    fn clear_pending_exception(env: &mut JNIEnv<'_>) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    fn with_android_env<T>(
        f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| format!("Failed to acquire Android JavaVM: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("Failed to attach thread to Android JVM: {e}"))?;
        let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
        let res = f(&mut env, &activity);
        if res.is_err() {
            clear_pending_exception(&mut env);
        }
        res
    }

    fn load_bridge_class<'a>(
        env: &mut JNIEnv<'a>,
        activity: &JObject<'_>,
    ) -> Result<JClass<'a>, String> {
        let class_loader = env
            .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .and_then(|v| v.l())
            .map_err(|e| format!("Failed to get Android ClassLoader: {e}"))?;
        let class_name = env
            .new_string("pl.piap.calibration.DbBridge")
            .map_err(|e| format!("Failed to allocate DbBridge class name: {e}"))?;
        let cls_obj = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .and_then(|v| v.l())
            .map_err(|e| format!("Failed to load DbBridge class: {e}"))?;
        Ok(JClass::from(cls_obj))
    }

    pub fn files_dir() -> Result<PathBuf, String> {
        with_android_env(|env, activity| {
            let file_obj = env
                .call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling Context.getFilesDir: {e}"))?;
            let path_obj = env
                .call_method(&file_obj, "getAbsolutePath", "()Ljava/lang/String;", &[])
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling File.getAbsolutePath: {e}"))?;
            let jstr = JString::from(path_obj);
            let dir_str: String = env
                .get_string(&jstr)
                .map_err(|e| format!("Failed decoding Android filesDir: {e}"))?
                .into();
            Ok(PathBuf::from(dir_str))
        })
    }

    pub fn pick_import_db() -> Result<PickerResult<PathBuf>, String> {
        with_android_env(|env, activity| {
            let cls = load_bridge_class(env, activity)?;
            let ret = env
                .call_static_method(
                    &cls,
                    "pickImportDb",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(activity)],
                )
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling DbBridge.pickImportDb: {e}"))?;
            let jstr = JString::from(ret);
            let outcome: String = env
                .get_string(&jstr)
                .map_err(|e| format!("Failed decoding picker outcome: {e}"))?
                .into();
            if outcome == "CANCELLED" {
                Ok(PickerResult::Cancelled)
            } else if let Some(path) = outcome.strip_prefix("OK:") {
                Ok(PickerResult::Selected(PathBuf::from(path)))
            } else {
                Err(outcome.strip_prefix("ERR:").unwrap_or(&outcome).to_string())
            }
        })
    }

    pub fn export_db(source_path: &Path) -> Result<PickerResult<()>, String> {
        with_android_env(|env, activity| {
            let cls = load_bridge_class(env, activity)?;
            let j_source = env
                .new_string(source_path.to_string_lossy().as_ref())
                .map_err(|e| format!("Failed allocating export source path: {e}"))?;
            let ret = env
                .call_static_method(
                    &cls,
                    "exportDb",
                    "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(activity), JValue::Object(&j_source)],
                )
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling DbBridge.exportDb: {e}"))?;
            let jstr = JString::from(ret);
            let outcome: String = env
                .get_string(&jstr)
                .map_err(|e| format!("Failed decoding export outcome: {e}"))?
                .into();
            match outcome.as_str() {
                "OK" => Ok(PickerResult::Selected(())),
                "CANCELLED" => Ok(PickerResult::Cancelled),
                other => Err(other.strip_prefix("ERR:").unwrap_or(other).to_string()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_db(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("piap-test-{label}-{}.db", Uuid::new_v4()))
    }

    #[test]
    fn sqlite_round_trips_temp_humidity_and_combined_standards_with_metadata() {
        let path = temp_test_db("roundtrip");

        let mut t_only = Device::new(
            "T-SYN",
            "Synthetic Temperature Probe",
            DeviceKind::Temperature,
            vec![
                CorrectionPoint { x: 10.0, y: 0.04 },
                CorrectionPoint { x: 30.0, y: -0.06 },
            ],
        );
        t_only.metadata = StandardMetadata {
            serial_number: Some("SN-100".to_string()),
            inventory_number: Some("INV-1".to_string()),
            device_type: Some("temperature".to_string()),
            certificate_number: Some("CERT-01".to_string()),
            certificate_date: Some("2026-01-15".to_string()),
            probe_info: Some("Pt100".to_string()),
            notes: Some("Synthetic fixture".to_string()),
        };

        let mut h_only = Device::new_humidity(
            "H-SYN",
            "Synthetic Humidity Meter",
            vec![
                HumidityTempCurve {
                    temperature_c: 20.0,
                    corrections: vec![
                        CorrectionPoint { x: 30.0, y: 0.5 },
                        CorrectionPoint { x: 70.0, y: -0.4 },
                    ],
                },
                HumidityTempCurve {
                    temperature_c: 25.0,
                    corrections: vec![
                        CorrectionPoint { x: 20.0, y: 0.8 },
                        CorrectionPoint { x: 50.0, y: 0.1 },
                        CorrectionPoint { x: 80.0, y: -0.9 },
                    ],
                },
            ],
        );
        h_only.metadata.device_type = Some("humidity".to_string());

        let mut combo_t = Device::new(
            "TH-SYN",
            "Synthetic Combo Logger",
            DeviceKind::Temperature,
            vec![
                CorrectionPoint { x: 15.0, y: 0.12 },
                CorrectionPoint { x: 35.0, y: -0.08 },
            ],
        );
        combo_t.metadata.serial_number = Some("SN-COMBO".to_string());

        let combo_h = Device::new_humidity(
            "TH-SYN",
            "Synthetic Combo Logger",
            vec![HumidityTempCurve {
                temperature_c: 23.0,
                corrections: vec![
                    CorrectionPoint { x: 25.0, y: 0.6 },
                    CorrectionPoint { x: 75.0, y: -0.6 },
                ],
            }],
        );

        let store = DeviceStore {
            devices: vec![t_only, h_only, combo_t, combo_h],
        };
        save_to_sqlite_path(&path, &store).unwrap();

        // Confirm combo merged into one reference_standard row with device_type='temperature_humidity'.
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let std_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM reference_standard", [], |r| r.get(0))
            .unwrap();
        assert_eq!(std_count, 3);
        let combo_type: String = conn
            .query_row(
                "SELECT device_type FROM reference_standard WHERE code = 'TH-SYN'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(combo_type, "temperature_humidity");
        drop(conn);

        let (loaded, report) = load_from_sqlite_path(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(report.standards_read, 3);
        assert_eq!(report.corrections_imported, 11);
        assert_eq!(loaded.devices.len(), 4);

        let t_loaded = loaded
            .devices
            .iter()
            .find(|d| d.code == "T-SYN" && d.kind == DeviceKind::Temperature)
            .unwrap();
        assert_eq!(t_loaded.metadata.serial_number.as_deref(), Some("SN-100"));
        assert_eq!(
            t_loaded.metadata.certificate_number.as_deref(),
            Some("CERT-01")
        );
        assert_eq!(t_loaded.corrections.len(), 2);

        let h_loaded = loaded
            .devices
            .iter()
            .find(|d| d.code == "H-SYN" && d.kind == DeviceKind::Humidity)
            .unwrap();
        assert_eq!(h_loaded.humidity_curves.len(), 2);
        assert_eq!(h_loaded.humidity_curves[0].temperature_c, 20.0);
        assert_eq!(h_loaded.humidity_curves[1].corrections.len(), 3);

        let combo_t_loaded = loaded
            .devices
            .iter()
            .find(|d| d.code == "TH-SYN" && d.kind == DeviceKind::Temperature)
            .unwrap();
        let combo_h_loaded = loaded
            .devices
            .iter()
            .find(|d| d.code == "TH-SYN" && d.kind == DeviceKind::Humidity)
            .unwrap();
        assert_eq!(
            combo_t_loaded.metadata.serial_number.as_deref(),
            Some("SN-COMBO")
        );
        assert_eq!(
            combo_h_loaded.metadata.serial_number.as_deref(),
            Some("SN-COMBO")
        );
        assert_eq!(combo_h_loaded.humidity_curves[0].temperature_c, 23.0);
    }

    #[test]
    fn apply_import_handles_merge_and_replace() {
        let existing_t = Device::new(
            "T-01",
            "Old Temp Name",
            DeviceKind::Temperature,
            vec![CorrectionPoint { x: 0.0, y: 0.1 }],
        );
        let original_id = existing_t.id.clone();
        let existing_h = Device::new_humidity(
            "H-01",
            "Keep Humidity",
            vec![HumidityTempCurve {
                temperature_c: 25.0,
                corrections: vec![CorrectionPoint { x: 50.0, y: 0.2 }],
            }],
        );

        let mut target = DeviceStore {
            devices: vec![existing_t, existing_h],
        };

        let updated_t = Device::new(
            " t-01 ",
            "Updated Temp Name",
            DeviceKind::Temperature,
            vec![CorrectionPoint { x: 10.0, y: -0.2 }],
        );
        let added_t = Device::new(
            "T-02",
            "Brand New Temp",
            DeviceKind::Temperature,
            vec![CorrectionPoint { x: 20.0, y: 0.3 }],
        );

        let mut merge_report = ImportReport::default();
        apply_import(
            &mut target,
            DeviceStore {
                devices: vec![updated_t.clone(), added_t.clone()],
            },
            ImportMode::Merge,
            &mut merge_report,
        );
        assert_eq!(merge_report.devices_updated, 1);
        assert_eq!(merge_report.devices_added, 1);
        assert_eq!(target.devices.len(), 3);
        assert_eq!(target.devices[0].id, original_id);
        assert_eq!(target.devices[0].full_name, "Updated Temp Name");

        let mut replace_report = ImportReport::default();
        apply_import(
            &mut target,
            DeviceStore {
                devices: vec![added_t],
            },
            ImportMode::Replace,
            &mut replace_report,
        );
        assert_eq!(replace_report.devices_added, 1);
        assert_eq!(replace_report.devices_updated, 0);
        assert_eq!(target.devices.len(), 1);
        assert_eq!(target.devices[0].code, "T-02");
    }

    #[test]
    fn non_sqlite_bytes_are_rejected_cleanly() {
        let err = load_from_sqlite_bytes(b"{\"devices\":[]}").unwrap_err();
        assert!(err.contains("SQLite 3"));
    }

    #[test]
    fn uncertainty_only_database_reports_budget_count_with_empty_store() {
        let path = temp_test_db("uncertainty");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE uncertainty_budget (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO uncertainty_budget (name) VALUES ('Budget A'), ('Budget B');",
        )
        .unwrap();
        drop(conn);

        let (store, report) = load_from_sqlite_path(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert!(store.devices.is_empty());
        assert_eq!(report.standards_read, 0);
        assert_eq!(report.uncertainty_budgets_found, 2);
    }

    #[test]
    fn run_blocking_executes_closure_on_worker_thread_and_resolves() {
        use std::task::Wake;
        struct ThreadWaker(std::thread::Thread);
        impl Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }

        let main_id = std::thread::current().id();
        let mut fut = std::pin::pin!(run_blocking(move || {
            let worker_id = std::thread::current().id();
            assert_ne!(worker_id, main_id);
            42usize
        }));
        let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(val) => {
                    assert_eq!(val, 42);
                    break;
                }
                Poll::Pending => std::thread::park_timeout(std::time::Duration::from_millis(50)),
            }
        }
    }
}
