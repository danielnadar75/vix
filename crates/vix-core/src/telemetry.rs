use std::collections::VecDeque;

pub const RING_CAP: usize = 512;
pub const CMD_CAP: usize = 50;
pub const SLOW_THRESHOLD_US: u64 = 16_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    pub seq: u64,
    pub command: String,
    pub duration_us: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfStats {
    pub total_dispatches: u64,
    pub total_renders: u64,
    pub slow_dispatches: u64,
    pub slow_renders: u64,
    pub dispatch_p50_us: u64,
    pub dispatch_p95_us: u64,
    pub dispatch_p99_us: u64,
    pub dispatch_max_us: u64,
    pub render_p50_us: u64,
    pub render_p95_us: u64,
    pub render_p99_us: u64,
    pub render_max_us: u64,
}

#[derive(Debug, Clone, Default)]
pub struct PerfRecorder {
    dispatch_samples: VecDeque<u64>,
    render_samples: VecDeque<u64>,
    recent_cmds: VecDeque<CommandRecord>,
    next_seq: u64,
    total_dispatches: u64,
    total_renders: u64,
    slow_dispatches: u64,
    slow_renders: u64,
    dispatch_max_us: u64,
    render_max_us: u64,
}

impl PerfRecorder {
    pub fn new() -> Self {
        Self {
            dispatch_samples: VecDeque::with_capacity(RING_CAP),
            render_samples: VecDeque::with_capacity(RING_CAP),
            recent_cmds: VecDeque::with_capacity(CMD_CAP),
            next_seq: 1,
            total_dispatches: 0,
            total_renders: 0,
            slow_dispatches: 0,
            slow_renders: 0,
            dispatch_max_us: 0,
            render_max_us: 0,
        }
    }

    pub fn record_dispatch(&mut self, command_summary: impl Into<String>, duration_us: u64) {
        let mut summary = command_summary.into();
        let char_count = summary.chars().count();
        if char_count > 120 {
            let trunc: String = summary.chars().take(120).collect();
            summary = format!("{}...", trunc);
        }

        self.total_dispatches += 1;
        if duration_us > SLOW_THRESHOLD_US {
            self.slow_dispatches += 1;
        }
        if duration_us > self.dispatch_max_us {
            self.dispatch_max_us = duration_us;
        }

        if self.dispatch_samples.len() == RING_CAP {
            self.dispatch_samples.pop_back();
        }
        self.dispatch_samples.push_front(duration_us);

        if self.recent_cmds.len() == CMD_CAP {
            self.recent_cmds.pop_back();
        }
        self.recent_cmds.push_front(CommandRecord {
            seq: self.next_seq,
            command: summary,
            duration_us,
        });
        self.next_seq += 1;
    }

    pub fn record_render(&mut self, duration_us: u64) {
        self.total_renders += 1;
        if duration_us > SLOW_THRESHOLD_US {
            self.slow_renders += 1;
        }
        if duration_us > self.render_max_us {
            self.render_max_us = duration_us;
        }

        if self.render_samples.len() == RING_CAP {
            self.render_samples.pop_back();
        }
        self.render_samples.push_front(duration_us);
    }

    pub fn stats(&self) -> PerfStats {
        let calc_pct = |samples: &VecDeque<u64>| -> (u64, u64, u64) {
            if samples.is_empty() {
                return (0, 0, 0);
            }
            let mut sorted: Vec<u64> = samples.iter().copied().collect();
            sorted.sort_unstable();
            let len = sorted.len();

            let idx = |pct: usize| -> usize {
                ((len * pct).div_ceil(100)).saturating_sub(1).min(len - 1)
            };

            (sorted[idx(50)], sorted[idx(95)], sorted[idx(99)])
        };

        let (dp50, dp95, dp99) = calc_pct(&self.dispatch_samples);
        let (rp50, rp95, rp99) = calc_pct(&self.render_samples);

        PerfStats {
            total_dispatches: self.total_dispatches,
            total_renders: self.total_renders,
            slow_dispatches: self.slow_dispatches,
            slow_renders: self.slow_renders,
            dispatch_p50_us: dp50,
            dispatch_p95_us: dp95,
            dispatch_p99_us: dp99,
            dispatch_max_us: self.dispatch_max_us,
            render_p50_us: rp50,
            render_p95_us: rp95,
            render_p99_us: rp99,
            render_max_us: self.render_max_us,
        }
    }

    pub fn recent_commands(&self) -> &VecDeque<CommandRecord> {
        &self.recent_cmds
    }

    pub fn last_command(&self) -> Option<&CommandRecord> {
        self.recent_cmds.front()
    }

    pub fn format_report(
        &self,
        doc_count: usize,
        pane_count: usize,
        active_lines: usize,
        active_bytes: usize,
        log_path: Option<&str>,
    ) -> String {
        use std::fmt::Write;
        let stats = self.stats();
        let mut report = String::new();

        let log_status = if let Some(p) = log_path {
            p.to_string()
        } else {
            "disabled (run with --log <path> or VIX_LOG=<path>)".to_string()
        };

        let _ = writeln!(report, "Vi eXpress — Performance & Telemetry (:perf)");
        let _ = writeln!(report);
        let _ = writeln!(report, "Dispatch latency table");
        let _ = writeln!(report, "  total: {}", stats.total_dispatches);
        let _ = writeln!(report, "  slow (>16ms): {}", stats.slow_dispatches);
        let _ = writeln!(report, "  p50: {}us", stats.dispatch_p50_us);
        let _ = writeln!(report, "  p95: {}us", stats.dispatch_p95_us);
        let _ = writeln!(report, "  p99: {}us", stats.dispatch_p99_us);
        let _ = writeln!(report, "  max: {}us", stats.dispatch_max_us);
        let _ = writeln!(report);
        let _ = writeln!(report, "Render latency table");
        let _ = writeln!(report, "  total: {}", stats.total_renders);
        let _ = writeln!(report, "  slow (>16ms): {}", stats.slow_renders);
        let _ = writeln!(report, "  p50: {}us", stats.render_p50_us);
        let _ = writeln!(report, "  p95: {}us", stats.render_p95_us);
        let _ = writeln!(report, "  p99: {}us", stats.render_p99_us);
        let _ = writeln!(report, "  max: {}us", stats.render_max_us);
        let _ = writeln!(report);
        let _ = writeln!(report, "Workspace stats");
        let _ = writeln!(report, "  buffers: {}", doc_count);
        let _ = writeln!(report, "  panes: {}", pane_count);
        let _ = writeln!(
            report,
            "  active buffer lines / bytes: {} / {}",
            active_lines, active_bytes
        );
        let _ = writeln!(report);
        let _ = writeln!(report, "Flight Recorder log path");
        let _ = writeln!(report, "  {}", log_status);
        let _ = writeln!(report);
        let _ = writeln!(report, "Recent commands (last 20)");

        let max_cmds = 20;
        for cmd in self.recent_cmds.iter().take(max_cmds) {
            let _ = writeln!(
                report,
                "  #{:<4} | {:>6}us | {}",
                cmd.seq, cmd.duration_us, cmd.command
            );
        }

        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_perf_recorder_empty() {
        let rec = PerfRecorder::new();
        let stats = rec.stats();
        assert_eq!(stats, PerfStats::default());
        assert!(rec.recent_commands().is_empty());
        assert_eq!(rec.last_command(), None);
    }

    #[test]
    fn test_perf_recorder_slow_threshold() {
        let mut rec = PerfRecorder::new();
        rec.record_dispatch("cmd1", 10_000);
        rec.record_dispatch("cmd2", 17_000); // slow
        rec.record_render(5_000);
        rec.record_render(16_001); // slow

        let stats = rec.stats();
        assert_eq!(stats.total_dispatches, 2);
        assert_eq!(stats.slow_dispatches, 1);
        assert_eq!(stats.total_renders, 2);
        assert_eq!(stats.slow_renders, 1);
    }

    #[test]
    fn test_perf_recorder_percentiles() {
        let mut rec = PerfRecorder::new();
        for i in 1..=100 {
            rec.record_dispatch(format!("cmd{}", i), i * 100);
            rec.record_render(i * 10);
        }

        let stats = rec.stats();
        // Percentile idx = ((len * pct).div_ceil(100)).saturating_sub(1).min(len - 1)
        // For len=100: p50 idx = (5000/100) - 1 = 49 -> value 50
        // p95 idx = (9500/100) - 1 = 94 -> value 95
        // p99 idx = (9900/100) - 1 = 98 -> value 99
        assert_eq!(stats.dispatch_p50_us, 5000);
        assert_eq!(stats.dispatch_p95_us, 9500);
        assert_eq!(stats.dispatch_p99_us, 9900);
        assert_eq!(stats.dispatch_max_us, 10000);

        assert_eq!(stats.render_p50_us, 500);
        assert_eq!(stats.render_p95_us, 950);
        assert_eq!(stats.render_p99_us, 990);
        assert_eq!(stats.render_max_us, 1000);
    }

    #[test]
    fn test_perf_recorder_ring_eviction() {
        let mut rec = PerfRecorder::new();
        for i in 0..(RING_CAP + 10) {
            rec.record_dispatch("cmd", i as u64);
        }

        let stats = rec.stats();
        assert_eq!(stats.total_dispatches, (RING_CAP + 10) as u64);
        assert_eq!(stats.dispatch_max_us, (RING_CAP + 9) as u64); // We kept max globally!

        // Wait, does max cover all time, or only the ring buffer?
        // The spec says:
        // "total_dispatches, total_renders, slow_dispatches, slow_renders, dispatch_max_us, render_max_us."
        // These are stored on PerfRecorder itself, so max covers all time.

        // Let's test CMD_CAP eviction
        assert_eq!(rec.recent_commands().len(), CMD_CAP);
        let first = rec.recent_commands().front().unwrap();
        // The 50 most recent commands from total 522 means sequences 473 to 522
        // If next_seq starts at 1, total is 522, last seq is 522.
        // oldest in 50 items is 522 - 50 + 1 = 473
        assert_eq!(first.seq, (RING_CAP + 10) as u64); // newest is at the front
        let oldest = rec.recent_commands().back().unwrap();
        assert_eq!(oldest.seq, (RING_CAP + 10 - CMD_CAP + 1) as u64);
    }

    #[test]
    fn test_command_summary_truncation() {
        let mut rec = PerfRecorder::new();
        // A string with 120 chars
        let long_str = "a".repeat(150);
        rec.record_dispatch(&long_str, 10);

        let cmd = rec.last_command().unwrap();
        assert_eq!(cmd.command.len(), 120 + 3); // 120 chars + "..."
        assert!(cmd.command.ends_with("..."));

        // Test UTF-8 char boundary truncation
        // "🌟" is 1 char (4 bytes). 160 of them is 160 chars.
        let utf8_str = "🌟".repeat(160); // 160 chars
        rec.record_dispatch(&utf8_str, 10);

        let utf8_cmd = rec.last_command().unwrap();
        let chars_count = utf8_cmd.command.chars().count();
        assert_eq!(chars_count, 120 + 3); // 120 stars + 3 dots
        assert!(utf8_cmd.command.ends_with("..."));
    }

    #[test]
    fn test_format_report() {
        let mut rec = PerfRecorder::new();
        rec.record_dispatch("test_cmd", 100);
        let report = rec.format_report(2, 3, 100, 2000, Some("/tmp/vix.log"));
        assert!(report.contains("Vi eXpress — Performance & Telemetry (:perf)"));
        assert!(report.contains("test_cmd"));
        assert!(report.contains("/tmp/vix.log"));
        assert!(report.contains("buffers"));
        assert!(report.contains("panes"));
    }
}
