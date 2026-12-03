//! Minimal logger: a file in the data folder plus the last lines for the UI.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};

pub type Lines = Arc<Mutex<VecDeque<String>>>;

struct Logger {
    file: Mutex<Option<std::fs::File>>,
    lines: Lines,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
            && (m.target().to_ascii_lowercase().starts_with("polychrome")
                || m.level() <= log::Level::Warn)
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
        let line = format!("{h:02}:{m:02}:{s:02} UTC {:5} {}", r.level(), r.args());
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{line}");
        }
        let mut l = self.lines.lock().unwrap();
        if l.len() >= 500 {
            l.pop_front();
        }
        l.push_back(line);
    }
    fn flush(&self) {}
}

pub fn init() -> Lines {
    let lines: Lines = Arc::new(Mutex::new(VecDeque::new()));
    let dir = crate::settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file = std::fs::File::create(dir.join("polychrome.log")).ok();
    let logger = LOGGER.get_or_init(|| Logger {
        file: Mutex::new(file),
        lines: lines.clone(),
    });
    let _ = log::set_logger(logger);
    log::set_max_level(log::LevelFilter::Info);
    logger.lines.clone()
}
