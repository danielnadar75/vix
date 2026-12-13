use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_HANG_THRESHOLD: Duration = Duration::from_millis(2_000);

pub fn json_escape(s: &str) -> String {
    // Escapes quotes, backslashes, newlines, tabs, control chars, and preserves Unicode cleanly.
    let mut escaped = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                escaped.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => escaped.push(c),
        }
    }
    escaped
}

fn now_unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

struct WatchdogState {
    busy: bool,
    op_started: Instant,
    op_label: String,
    mode: String,
    recent_cmds: Vec<String>,
    reported: bool,
    shutdown: bool,
}

pub struct FlightRecorder {
    file: Arc<Mutex<File>>,
    watchdog_state: Arc<(Mutex<WatchdogState>, Condvar)>,
    watchdog_thread: Option<thread::JoinHandle<()>>,
}

impl FlightRecorder {
    pub fn open(path: &Path, hang_threshold: Duration) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let file = Arc::new(Mutex::new(file));

        let watchdog_state = Arc::new((
            Mutex::new(WatchdogState {
                busy: false,
                op_started: Instant::now(),
                op_label: String::new(),
                mode: String::new(),
                recent_cmds: Vec::new(),
                reported: false,
                shutdown: false,
            }),
            Condvar::new(),
        ));

        let thread_state = Arc::clone(&watchdog_state);
        let thread_file = Arc::clone(&file);

        let watchdog_thread = Some(thread::spawn(move || {
            let (lock, cvar) = &*thread_state;
            let check_interval =
                (hang_threshold / 4).clamp(Duration::from_millis(10), Duration::from_millis(250));

            let mut st = lock.lock().unwrap();
            loop {
                if st.shutdown {
                    break;
                }
                if st.busy && !st.reported && st.op_started.elapsed() >= hang_threshold {
                    st.reported = true;
                    let elapsed_ms = st.op_started.elapsed().as_millis();
                    let op_label = json_escape(&st.op_label);
                    let mode = json_escape(&st.mode);
                    let recent_cmds: Vec<String> =
                        st.recent_cmds.iter().map(|s| json_escape(s)).collect();
                    let ts_ms = now_unix_ms();

                    drop(st);

                    let recent_cmds_str = recent_cmds
                        .iter()
                        .map(|s| format!("\"{}\"", s))
                        .collect::<Vec<_>>()
                        .join(",");

                    let line = format!(
                        "{{\"ts_ms\":{},\"event\":\"hang_detected\",\"elapsed_ms\":{},\"op\":\"{}\",\"mode\":\"{}\",\"recent_commands\":[{}]}}\n",
                        ts_ms, elapsed_ms, op_label, mode, recent_cmds_str
                    );

                    if let Ok(mut f) = thread_file.lock() {
                        let _ = f.write_all(line.as_bytes());
                        let _ = f.flush();
                    }

                    st = lock.lock().unwrap();
                    continue;
                }
                st = cvar.wait_timeout(st, check_interval).unwrap().0;
            }
        }));

        Ok(Self {
            file,
            watchdog_state,
            watchdog_thread,
        })
    }

    pub fn log_session_start(&self, version: &str, docs: usize, panes: usize) {
        let line = format!(
            "{{\"ts_ms\":{},\"event\":\"session_start\",\"version\":\"{}\",\"docs\":{},\"panes\":{}}}\n",
            now_unix_ms(),
            json_escape(version),
            docs,
            panes
        );
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
            // No flush needed for session_start immediately
        }
    }

    pub fn begin_op(&self, op_label: &str, mode: &str, recent_cmds: &[String]) {
        let (lock, _cvar) = &*self.watchdog_state;
        if let Ok(mut st) = lock.lock() {
            st.busy = true;
            st.op_started = Instant::now();
            st.reported = false;
            st.op_label = op_label.to_string();
            st.mode = mode.to_string();
            st.recent_cmds = recent_cmds.to_vec();
        }
    }

    pub fn end_op(&self, input_label: &str, cmd_label: Option<&str>, duration_us: u64) {
        let (lock, _cvar) = &*self.watchdog_state;
        if let Ok(mut st) = lock.lock() {
            st.busy = false;
        }

        let slow = duration_us > vix_core::telemetry::SLOW_THRESHOLD_US;
        let cmd_str = cmd_label
            .map(|c| format!("\"{}\"", json_escape(c)))
            .unwrap_or_else(|| "null".to_string());

        let line = format!(
            "{{\"ts_ms\":{},\"event\":\"dispatch\",\"input\":\"{}\",\"cmd\":{},\"duration_us\":{},\"slow\":{}}}\n",
            now_unix_ms(),
            json_escape(input_label),
            cmd_str,
            duration_us,
            slow
        );

        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
            if slow {
                let _ = f.flush();
            }
        }
    }

    pub fn log_render(&self, mode: &str, panes: usize, duration_us: u64) {
        let slow = duration_us > vix_core::telemetry::SLOW_THRESHOLD_US;
        let line = format!(
            "{{\"ts_ms\":{},\"event\":\"render\",\"mode\":\"{}\",\"panes\":{},\"duration_us\":{},\"slow\":{}}}\n",
            now_unix_ms(),
            json_escape(mode),
            panes,
            duration_us,
            slow
        );

        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
            if slow {
                let _ = f.flush();
            }
        }
    }

    pub fn log_session_end(&self, stats: &vix_core::telemetry::PerfStats) {
        let line = format!(
            "{{\"ts_ms\":{},\"event\":\"session_end\",\"total_dispatches\":{},\"total_renders\":{},\"slow_dispatches\":{},\"slow_renders\":{},\"dispatch_p50_us\":{},\"dispatch_p95_us\":{},\"dispatch_p99_us\":{},\"dispatch_max_us\":{},\"render_p50_us\":{},\"render_p95_us\":{},\"render_p99_us\":{},\"render_max_us\":{}}}\n",
            now_unix_ms(),
            stats.total_dispatches,
            stats.total_renders,
            stats.slow_dispatches,
            stats.slow_renders,
            stats.dispatch_p50_us,
            stats.dispatch_p95_us,
            stats.dispatch_p99_us,
            stats.dispatch_max_us,
            stats.render_p50_us,
            stats.render_p95_us,
            stats.render_p99_us,
            stats.render_max_us
        );

        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
}

impl Drop for FlightRecorder {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.watchdog_state;
        if let Ok(mut st) = lock.lock() {
            st.shutdown = true;
            cvar.notify_all();
        }
        if let Some(thread) = self.watchdog_thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_json_escape() {
        assert_eq!(json_escape("hello"), "hello");
        assert_eq!(
            json_escape("a\"b\\c\nd\te\rf\x07g"),
            "a\\\"b\\\\c\\nd\\te\\rf\\u0007g"
        );
        assert_eq!(json_escape("🦀"), "🦀");
    }

    #[test]
    fn test_flight_recorder_writes_jsonl() {
        let dir = std::env::temp_dir();
        let path = dir.join("vix_flight_recorder_test.jsonl");
        let _ = fs::remove_file(&path);

        {
            let recorder = FlightRecorder::open(&path, Duration::from_millis(2000)).unwrap();
            recorder.log_session_start("1.0.0", 1, 2);
            recorder.begin_op("Key('a')", "Normal", &["Move".to_string()]);
            recorder.end_op("Key('a')", Some("Move"), 1000);
            recorder.log_render("Normal", 2, 500);
            recorder.log_session_end(&vix_core::telemetry::PerfStats {
                total_dispatches: 1,
                total_renders: 1,
                slow_dispatches: 0,
                slow_renders: 0,
                dispatch_p50_us: 1000,
                dispatch_p95_us: 1000,
                dispatch_p99_us: 1000,
                dispatch_max_us: 1000,
                render_p50_us: 500,
                render_p95_us: 500,
                render_p99_us: 500,
                render_max_us: 500,
            });
        } // Drop completes

        let content = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("\"event\":\"session_start\""));
        assert!(lines[1].contains("\"event\":\"dispatch\""));
        assert!(lines[2].contains("\"event\":\"render\""));
        assert!(lines[3].contains("\"event\":\"session_end\""));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_hang_watchdog() {
        let dir = std::env::temp_dir();
        let path = dir.join("vix_flight_recorder_watchdog_test.jsonl");
        let _ = fs::remove_file(&path);

        let start = Instant::now();
        {
            let recorder = FlightRecorder::open(&path, Duration::from_millis(40)).unwrap();
            recorder.begin_op("CharFind('z')", "Normal", &["Move".to_string()]);
            thread::sleep(Duration::from_millis(90));
            recorder.end_op("CharFind('z')", Some("Find"), 90000);
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(150),
            "Drop should be fast, took {:?}",
            elapsed
        );

        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("\"event\":\"hang_detected\""));
        assert!(content.contains("CharFind('z')"));

        let _ = fs::remove_file(&path);
    }
}
