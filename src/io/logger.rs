use anyhow::Result;
use chrono::{self, Local};
use std::{
    fs::File,
    io::{BufWriter, Write},
};
use strip_ansi_escapes::Writer as StripWriter;

#[cfg(test)]
use mockall::automock;

use crate::model::Line;

#[cfg_attr(test, automock)]
pub trait LogWriter {
    fn start_logging(&mut self, host: &str) -> Result<()>;

    fn log_str(&mut self, line: &str) -> Result<()>;

    fn log_line(&mut self, prefix: &str, line: &Line) -> Result<()>;

    fn stop_logging(&mut self) -> Result<()>;

    fn set_timestamps(&mut self, enabled: bool);

    fn previous_output(&self, world: &str, limit: usize) -> Result<(i64, Vec<String>)>;
    fn is_logging(&self) -> bool;
}

#[derive(Default)]
pub struct Logger {
    file: Option<BufWriter<StripWriter<File>>>,
    timestamps: bool,
    path: Option<std::path::PathBuf>,
}

impl Logger {
    pub fn new(timestamps: bool) -> Self {
        Self {
            file: None,
            path: None,
            timestamps,
        }
    }
}

fn log_dir(host: &str) -> std::path::PathBuf {
    let safe_name: String = host
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    let safe_name = if safe_name == "." || safe_name == ".." {
        format!("%{}", safe_name)
    } else {
        safe_name
    };
    crate::DATA_DIR.join("logs").join(safe_name)
}

impl LogWriter for Logger {
    fn start_logging(&mut self, host: &str) -> Result<()> {
        if self.file.is_none() {
            let path = log_dir(host);
            std::fs::create_dir_all(&path)?;

            let logfile = path.join(format!(
                "{}.log",
                Local::now().format("%Y%m%d.%H:%M:%S%.9f")
            ));
            self.file = Some(BufWriter::new(StripWriter::new(File::create(&logfile)?)));
            self.path = Some(logfile);
        }
        Ok(())
    }

    fn log_str(&mut self, line: &str) -> Result<()> {
        if let Some(mut writer) = self.file.take() {
            if self.timestamps {
                for part in line.split('\n') {
                    write!(writer, "[{}] ", Local::now().format("%H:%M:%S"))?;
                    writer.write_all(part.as_bytes())?;
                    writer.write_all(b"\n")?;
                }
            } else {
                writer.write_all(line.as_bytes())?;
                if !line.ends_with('\n') {
                    writer.write_all(b"\n")?;
                }
            }
            writer.flush()?;
            self.file = Some(writer);
        }
        Ok(())
    }

    fn log_line(&mut self, prefix: &str, line: &Line) -> Result<()> {
        if let Some(line) = line.log_line() {
            self.log_str(&format!("{}{}", prefix, &line))
        } else {
            Ok(())
        }
    }

    fn stop_logging(&mut self) -> Result<()> {
        if let Some(mut writer) = self.file.take() {
            writer.flush()?;
        }
        Ok(())
    }

    fn previous_output(&self, world: &str, limit: usize) -> Result<(i64, Vec<String>)> {
        use std::io::{Read, Seek, SeekFrom};
        let dir = log_dir(world);
        if !dir.is_dir() {
            return Ok((0, vec![]));
        }
        let previous = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_file()))
            .map(|entry| entry.path())
            .filter(|p| {
                p.extension().is_some_and(|ext| ext == "log")
                    && !(self.is_logging() && self.path.as_ref() == Some(p))
            })
            .max();
        let Some(path) = previous else {
            return Ok((0, vec![]));
        };
        let mut file = File::open(path)?;
        let metadata = file.metadata()?;
        let time = chrono::DateTime::<Local>::from(metadata.modified()?).timestamp();
        const MAX_BYTES: u64 = 1024 * 1024;
        let offset = metadata.len().saturating_sub(MAX_BYTES);
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        let mut input = text.lines();
        if offset > 0 {
            input.next();
        }
        let mut lines: Vec<_> = input
            .rev()
            .filter(|line| {
                let body = if line.starts_with('[') && line.get(9..11) == Some("] ") {
                    &line[11..]
                } else {
                    line
                };
                !body.starts_with("> ") && !body.trim().is_empty()
            })
            .take(limit)
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control() || *c == '\t')
                    .take(4096)
                    .collect()
            })
            .collect();
        lines.reverse();
        Ok((time, lines))
    }

    fn is_logging(&self) -> bool {
        self.file.is_some()
    }

    fn set_timestamps(&mut self, enabled: bool) {
        self.timestamps = enabled;
    }
}

#[cfg(test)]
mod logger_tests {

    use super::*;

    #[test]
    fn previous_log_excludes_input_and_current_file() {
        let mut logger = Logger::default();
        let name = format!("restore:{}", std::process::id());
        let dir = log_dir(&name);
        assert!(!dir.ends_with(&name));
        logger.start_logging(&name).unwrap();
        logger
            .log_str("omitted\nold\n> private\n[12:00:00] > private\n[12:00:01] new")
            .unwrap();
        logger.stop_logging().unwrap();
        logger.start_logging(&name).unwrap();
        logger.log_str("live").unwrap();
        let (_, lines) = logger.previous_output(&name, 2).unwrap();
        assert_eq!(lines, ["old", "[12:00:01] new"]);
        logger.stop_logging().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_logger() {
        let mut logger = Logger::default();
        assert!(!logger.is_logging());
        logger.start_logging("hostname").unwrap();
        assert!(logger.is_logging());
        logger.stop_logging().unwrap();
        assert!(!logger.is_logging());
    }

    #[test]
    fn test_logger_default() {
        let logger = Logger::default();
        assert!(!logger.is_logging());
    }

    #[test]
    fn test_logger_start_twice() {
        let mut logger = Logger::default();
        logger.start_logging("test_host").unwrap();
        // Starting again should be a no-op (file already exists)
        logger.start_logging("test_host").unwrap();
        assert!(logger.is_logging());
        logger.stop_logging().unwrap();
    }

    #[test]
    fn test_logger_log_str() {
        let mut logger = Logger::default();
        logger.start_logging("test_host_log").unwrap();
        assert!(logger.log_str("test line").is_ok());
        assert!(logger.log_str("test line with newline\n").is_ok());
        logger.stop_logging().unwrap();
    }

    #[test]
    fn test_logger_log_str_not_logging() {
        let mut logger = Logger::default();
        // Should not error when not logging
        assert!(logger.log_str("test line").is_ok());
    }

    #[test]
    fn test_logger_log_line() {
        let mut logger = Logger::default();
        logger.start_logging("test_host_line").unwrap();
        let line = Line::from("test output line");
        assert!(logger.log_line("[<<] ", &line).is_ok());
        logger.stop_logging().unwrap();
    }

    #[test]
    fn test_logger_stop_not_started() {
        let mut logger = Logger::default();
        // Should not error when stopping without starting
        assert!(logger.stop_logging().is_ok());
    }

    #[test]
    fn test_log_dir() {
        let path = log_dir("test_create_dir");
        assert!(path.to_string_lossy().contains("test_create_dir"));
    }

    #[test]
    fn test_timestamps_default_disabled() {
        let logger = Logger::default();
        assert!(!logger.timestamps);
    }

    #[test]
    fn test_set_timestamps() {
        let mut logger = Logger::default();
        assert!(!logger.timestamps);
        logger.set_timestamps(true);
        assert!(logger.timestamps);
        logger.set_timestamps(false);
        assert!(!logger.timestamps);
    }

    #[test]
    fn test_logger_new_with_timestamps() {
        let logger = Logger::new(true);
        assert!(logger.timestamps);

        let logger = Logger::new(false);
        assert!(!logger.timestamps);
    }

    #[test]
    fn test_timestamps_log_str() {
        let mut logger = Logger::new(true);
        logger.start_logging("test_timestamps").unwrap();
        assert!(logger.log_str("test with timestamp").is_ok());
        logger.stop_logging().unwrap();
    }
}
