use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

static LOGGER: OnceLock<Mutex<File>> = OnceLock::new();

/// 初始化单一日志文件 `logs/music-one.log`。失败时静默降级，不影响程序运行。
pub fn init(log_dir: &Path) -> PathBuf {
    let path = log_dir.join("music-one.log");
    if fs::create_dir_all(log_dir).is_err() {
        return path;
    }
    let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
        return path;
    };
    let _ = LOGGER.set(Mutex::new(file));
    info(format!("=== Music One {} 启动 ===", env!("CARGO_PKG_VERSION")));
    path
}

/// 不引入额外时间库，把 Unix 秒数换算成 UTC 的 `YYYY-MM-DDTHH:MM:SSZ`。
fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let time_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = time_of_day / 3600;
    let minute = (time_of_day % 3600) / 60;
    let second = time_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant 的 civil_from_days 算法（UTC，无时区偏移）。
fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn write_line(level: &str, message: &str) {
    let Some(logger) = LOGGER.get() else {
        return;
    };
    if let Ok(mut file) = logger.lock() {
        let _ = writeln!(file, "{} [{level}] {message}", timestamp());
        let _ = file.flush();
    }
}

pub fn info(message: impl AsRef<str>) {
    write_line("INFO", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    write_line("WARN", message.as_ref());
}

#[allow(dead_code)]
pub fn error(message: impl AsRef<str>) {
    write_line("ERROR", message.as_ref());
}
