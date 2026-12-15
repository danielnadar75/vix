/* ==========================================================================
   vix.run — Interactive v0.3.0 TUI Workbench Simulator & Telemetry Engine
   Zero-dependency ESM faithful to crates/vix-core & crates/vix-tui.
   ========================================================================== */

import { copyText, showToast } from "./chrome.js";

const RING_CAP = 512;
const CMD_CAP = 50;
const SLOW_THRESHOLD_US = 16000;

const THEMES = [
  { id: "default", label: "default", swatch: "#64c8ff" },
  { id: "tokyo-night", label: "tokyo-night", swatch: "#7aa2f7" },
  { id: "catppuccin-mocha", label: "catppuccin-mocha", swatch: "#cba6f7" },
  { id: "catppuccin-latte", label: "catppuccin-latte", swatch: "#eff1f5" },
  { id: "gruvbox", label: "gruvbox", swatch: "#fabd2f" },
];

const SCENARIOS = [
  { id: 1, key: "1", label: "Agent Pairing", hint: "<leader>a · Ctrl+Space Vi Copy · ]c OSC 133" },
  { id: 2, key: "2", label: "Git & vix review", hint: "<leader>g · Tab:Commits · s:Stage · t:Resolve" },
  { id: 3, key: "3", label: "Splits & Fuzzy <Space>ff", hint: "<leader>e · <leader>ff · <C-w>w" },
  { id: 4, key: "4", label: ":perf Telemetry", hint: ":perf · 512-sample ring · VIX_LOG" },
  { id: 5, key: "5", label: "Vim Grammar", hint: "[count][op][motion|obj] · u / Ctrl+r" },
];

/* ── XSS-Safe Escaping & Syntax Highlighters ───────────────────────────── */

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

const RUST_KW = new Set([
  "pub", "fn", "let", "mut", "match", "if", "else", "return", "use", "struct",
  "enum", "impl", "for", "in", "while", "const", "Self", "self", "true", "false",
  "Some", "None", "Ok", "Err", "mod", "crate", "where", "as",
]);

const RUST_TYPES = new Set([
  "AgentState", "AttentionKind", "Osc7501Status", "OscEvent", "PromptZone",
  "PerfRecorder", "PerfStats", "CommandRecord", "ReviewComment", "ReviewStore",
  "ReviewSide", "AppState", "Command", "Effect", "TablineFilter", "Theme",
  "String", "str", "usize", "u64", "u32", "u16", "u8", "bool", "Vec", "VecDeque",
  "Option", "Result", "Path", "PathBuf",
]);

function highlightRustLine(rawLine, bracketCols = null) {
  const commentIdx = rawLine.indexOf("//");
  const codePart = commentIdx >= 0 ? rawLine.slice(0, commentIdx) : rawLine;
  const commentPart = commentIdx >= 0 ? rawLine.slice(commentIdx) : "";

  let out = "";
  let i = 0;
  while (i < codePart.length) {
    const ch = codePart[i];

    if (bracketCols && bracketCols.has(i) && (ch === "{" || ch === "}" || ch === "(" || ch === ")")) {
      out += `<span class="tui-bracket-match">${escapeHtml(ch)}</span>`;
      i += 1;
      continue;
    }

    if (ch === "#" && codePart[i + 1] === "[") {
      const end = codePart.indexOf("]", i);
      if (end !== -1) {
        out += `<span class="tok-prop">${escapeHtml(codePart.slice(i, end + 1))}</span>`;
        i = end + 1;
        continue;
      }
    }

    if (ch === '"') {
      let j = i + 1;
      while (j < codePart.length) {
        if (codePart[j] === "\\") {
          j += 2;
          continue;
        }
        if (codePart[j] === '"') {
          j += 1;
          break;
        }
        j += 1;
      }
      out += `<span class="tok-str">${escapeHtml(codePart.slice(i, j))}</span>`;
      i = j;
      continue;
    }

    if (/[A-Za-z_]/.test(ch)) {
      let j = i + 1;
      while (j < codePart.length && /[A-Za-z0-9_]/.test(codePart[j])) j += 1;
      const word = codePart.slice(i, j);
      const nextCh = codePart[j] || "";
      if (nextCh === "!") {
        out += `<span class="tok-fn">${escapeHtml(word)}!</span>`;
        i = j + 1;
        continue;
      }
      if (RUST_KW.has(word)) {
        out += `<span class="tok-kw">${escapeHtml(word)}</span>`;
      } else if (RUST_TYPES.has(word) || /^[A-Z]/.test(word)) {
        out += `<span class="tok-type">${escapeHtml(word)}</span>`;
      } else if (nextCh === "(") {
        out += `<span class="tok-fn">${escapeHtml(word)}</span>`;
      } else {
        out += escapeHtml(word);
      }
      i = j;
      continue;
    }

    if (/[0-9]/.test(ch)) {
      let j = i + 1;
      while (j < codePart.length && /[0-9_a-zA-Z]/.test(codePart[j])) j += 1;
      out += `<span class="tok-num">${escapeHtml(codePart.slice(i, j))}</span>`;
      i = j;
      continue;
    }

    if ("=+-*/&|<>!?:".includes(ch)) {
      out += `<span class="tok-op">${escapeHtml(ch)}</span>`;
      i += 1;
      continue;
    }

    if ("{}()[];,.".includes(ch)) {
      out += `<span class="tok-punc">${escapeHtml(ch)}</span>`;
      i += 1;
      continue;
    }

    out += escapeHtml(ch);
    i += 1;
  }

  if (commentPart) {
    out += `<span class="tok-cm">${escapeHtml(commentPart)}</span>`;
  }
  return out;
}

function highlightTomlLine(rawLine) {
  const trimmed = rawLine.trimStart();
  if (trimmed.startsWith("#")) {
    return `<span class="tok-cm">${escapeHtml(rawLine)}</span>`;
  }
  const eqIdx = rawLine.indexOf("=");
  if (eqIdx === -1) return escapeHtml(rawLine);

  const keyPart = rawLine.slice(0, eqIdx);
  const valPart = rawLine.slice(eqIdx + 1);
  const cmIdx = valPart.indexOf("#");
  const rawVal = cmIdx >= 0 ? valPart.slice(0, cmIdx) : valPart;
  const cmPart = cmIdx >= 0 ? valPart.slice(cmIdx) : "";

  let styledVal = escapeHtml(rawVal);
  if (rawVal.includes('"')) {
    styledVal = `<span class="tok-str">${escapeHtml(rawVal)}</span>`;
  } else if (/\b(true|false)\b/.test(rawVal)) {
    styledVal = `<span class="tok-num">${escapeHtml(rawVal)}</span>`;
  }

  return (
    `<span class="tok-prop">${escapeHtml(keyPart)}</span>` +
    `<span class="tok-op">=</span>` +
    styledVal +
    (cmPart ? `<span class="tok-cm">${escapeHtml(cmPart)}</span>` : "")
  );
}

function findMatchingBracePair(lines, cursorIdx) {
  const map = new Map();
  const stack = [];
  for (let r = 0; r < lines.length; r += 1) {
    const line = lines[r].split("//")[0];
    for (let c = 0; c < line.length; c += 1) {
      if (line[c] === "{") {
        stack.push({ r, c });
      } else if (line[c] === "}" && stack.length) {
        const open = stack.pop();
        if (open.r === cursorIdx || r === cursorIdx) {
          if (!map.has(open.r)) map.set(open.r, new Set());
          if (!map.has(r)) map.set(r, new Set());
          map.get(open.r).add(open.c);
          map.get(r).add(c);
          return map;
        }
      }
    }
  }
  return map;
}

/* ── 8 Authentic vix Workspace Files ───────────────────────────────────── */

const VIX_FILES = {
  "crates/vix-core/src/osc.rs": {
    short: "src/osc.rs",
    lang: "rust",
    lines: [
      "//! Pure raw-byte OSC interceptor for terminal & agent buffers.",
      "use serde::{Deserialize, Serialize};",
      "",
      "#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]",
      "pub enum AgentState {",
      "    Blocked,  // Permission / auth prompt",
      "    Error,    // Non-zero command or crash",
      "    Working,  // Streaming tokens / tool run",
      "    Done,     // Ready for review",
      "    Idle,",
      "}",
      "",
      "pub fn parse_osc_7501(raw: &[u8]) -> Option<Osc7501Status> {",
      "    let payload = core::str::from_utf8(raw).ok()?;",
      "    let mut status = Osc7501Status::default();",
      "    for pair in payload.split(':') {",
      "        if let Some((k, v)) = pair.split_once('=') {",
      "            match k {",
      "                \"state\" => status.state = parse_state(v),",
      "                \"msg\" => status.msg = decode_base64(v),",
      "                _ => {}",
      "            }",
      "        }",
      "    }",
      "    Some(status)",
      "}",
    ],
  },
  "crates/vix-core/src/app.rs": {
    short: "src/app.rs",
    lang: "rust",
    lines: [
      "//! Pure deterministic state machine — zero ratatui/crossterm deps.",
      "use crate::command::{Command, Operator, OperatorTarget};",
      "use crate::telemetry::PerfRecorder;",
      "",
      "impl AppState {",
      "    pub fn dispatch(&mut self, cmd: Command) -> Result<Effect, String> {",
      "        let t0 = Instant::now();",
      "        let summary = format!(\"{:?}\", cmd);",
      "        let effect = match cmd {",
      "            Command::ToggleAgentsPanel => self.toggle_agents_dock(),",
      "            Command::ExitTerminalMode => self.enter_terminal_copy_mode(),",
      "            Command::JumpPromptZone { next } => self.jump_osc133(next),",
      "            Command::ExecuteExCommand(ex) => self.run_ex(&ex)?,",
      "            other => self.apply_editor_command(other)?,",
      "        };",
      "        self.perf.record_dispatch(summary, t0.elapsed().as_micros() as u64);",
      "        Ok(effect)",
      "    }",
      "}",
    ],
  },
  "vixrc.example": {
    short: "vixrc.example",
    lang: "toml",
    lines: [
      "# ~/.vixrc — All 8 supported configuration keys in vix v0.3.0",
      "",
      "leader = \" \"                           # Modal leader key",
      "relative_number = true                 # Hybrid relative line numbers",
      "wrap = true                            # Soft line wrapping",
      "tabline = true                         # Top buffer tabline (:tabs all|agents)",
      "theme = \"default\"                      # default | tokyo-night | catppuccin-* | gruvbox",
      "icons = \"nerd\"                         # nerd | ascii",
      "syntax = true                          # 11 built-in Tree-sitter grammars",
      "log_path = \"/tmp/vix_telemetry.jsonl\"  # Flight Recorder JSONL output",
    ],
  },
  "crates/vix-core/src/review.rs": {
    short: "src/review.rs",
    lang: "rust",
    lines: [
      "//! Atomic .git/vix-review.json store shared by TUI & `vix review` CLI.",
      "use serde::{Deserialize, Serialize};",
      "",
      "#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]",
      "pub struct ReviewComment {",
      "    pub id: u64,",
      "    pub file: String,",
      "    pub line: usize,",
      "    pub author: String,",
      "    pub body: String,",
      "    pub resolved: bool,",
      "}",
      "",
      "impl ReviewStore {",
      "    pub fn save(&self, path: &Path) -> Result<(), String> {",
      "        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;",
      "        let tmp = path.with_extension(format!(\"tmp.{}\", std::process::id()));",
      "        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;",
      "        std::fs::rename(&tmp, path).map_err(|e| e.to_string())",
      "    }",
      "}",
    ],
  },
  "crates/vix-core/src/telemetry.rs": {
    short: "src/telemetry.rs",
    lang: "rust",
    lines: [
      "use std::collections::VecDeque;",
      "",
      "pub const RING_CAP: usize = 512;",
      "pub const CMD_CAP: usize = 50;",
      "pub const SLOW_THRESHOLD_US: u64 = 16_000;",
      "",
      "impl PerfRecorder {",
      "    pub fn record_dispatch(&mut self, cmd: impl Into<String>, us: u64) {",
      "        self.total_dispatches += 1;",
      "        if us > SLOW_THRESHOLD_US {",
      "            self.slow_dispatches += 1;",
      "        }",
      "        if self.dispatch_samples.len() == RING_CAP {",
      "            self.dispatch_samples.pop_back();",
      "        }",
      "        self.dispatch_samples.push_front(us);",
      "        self.recent_cmds.push_front(CommandRecord {",
      "            seq: self.next_seq,",
      "            command: cmd.into(),",
      "            duration_us: us,",
      "        });",
      "        self.next_seq += 1;",
      "    }",
      "}",
    ],
  },
  "crates/vix-core/src/command.rs": {
    short: "src/command.rs",
    lang: "rust",
    lines: [
      "//! Canonical serde-serializable Command bus for replay & flight recorder.",
      "use serde::{Deserialize, Serialize};",
      "",
      "#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]",
      "pub enum Command {",
      "    ToggleAgentsPanel,",
      "    OpenTerminal { command: Option<String>, as_agent: bool },",
      "    ExitTerminalMode,",
      "    JumpPromptZone { next: bool },",
      "    GitToggleView,",
      "    GitStage,",
      "    GitToggleCommentResolved,",
      "    OpenPicker(PickerKind),",
      "    ApplyOperator { op: Operator, target: OperatorTarget, count: usize },",
      "    ExecuteExCommand(String),",
      "}",
    ],
  },
  "crates/vix-tui/src/render.rs": {
    short: "src/render.rs",
    lang: "rust",
    lines: [
      "//! Stateless ratatui renderer — synchronized 1:1 with terminal::sync_viewport.",
      "use crate::theme::Theme;",
      "",
      "pub fn render_workspace(frame: &mut Frame, state: &AppState, theme: &Theme) {",
      "    let areas = compute_workspace_areas_full(frame.area(), state);",
      "    if state.tabline_enabled {",
      "        render_tabline(frame, areas.tabline, state, theme);",
      "    }",
      "    render_active_dock(frame, areas.dock, state, theme);",
      "    render_split_tree(frame, areas.editor, state, theme);",
      "    render_attention_toast(frame, areas.editor, state, theme);",
      "    render_status_and_cmd(frame, areas.status, areas.cmd, state, theme);",
      "}",
    ],
  },
  "crates/vix-tui/src/theme.rs": {
    short: "src/theme.rs",
    lang: "rust",
    lines: [
      "//! 5 built-in semantic TUI themes (:theme <name>).",
      "",
      "pub const BUILTIN_THEMES: &[&str] = &[",
      "    \"default\",",
      "    \"tokyo-night\",",
      "    \"catppuccin-mocha\",",
      "    \"catppuccin-latte\",",
      "    \"gruvbox\",",
      "];",
      "",
      "impl Theme {",
      "    pub fn by_name(name: &str) -> Option<Self> {",
      "        match name {",
      "            \"default\" => Some(Self::default_dark()),",
      "            \"tokyo-night\" => Some(Self::tokyo_night()),",
      "            \"catppuccin-mocha\" => Some(Self::catppuccin_mocha()),",
      "            \"catppuccin-latte\" => Some(Self::catppuccin_latte()),",
      "            \"gruvbox\" => Some(Self::gruvbox()),",
      "            _ => None,",
      "        }",
      "    }",
      "}",
    ],
  },
};

const FILE_PATHS = Object.keys(VIX_FILES);

/* ── PerfRecorder Port (Exact Percentile Math from telemetry.rs) ───────── */

function createPerfRecorder() {
  const seedDispatch = [
    9, 10, 11, 12, 14, 15, 16, 17, 17, 18,
    19, 21, 24, 28, 33, 39, 46, 55, 64, 112,
  ];
  const seedRender = [
    26, 29, 31, 34, 36, 38, 39, 40, 41, 42,
    45, 49, 54, 61, 68, 75, 82, 89, 96, 148,
  ];
  const initialCmds = [
    { seq: 20, durationUs: 18, command: 'OscEvent(AgentStatus { app: "claude", state: Blocked })' },
    { seq: 19, durationUs: 24, command: "ToggleAgentsPanel" },
    { seq: 18, durationUs: 64, command: 'OpenTerminal { command: Some("claude"), as_agent: true }' },
    { seq: 17, durationUs: 15, command: 'SetTabline(Some(true))' },
    { seq: 16, durationUs: 39, command: 'OpenFile { path: "crates/vix-core/src/osc.rs" }' },
    { seq: 15, durationUs: 14, command: "Move { dir: Down, count: 4 }" },
  ];

  const state = {
    dispatchSamples: [...seedDispatch],
    renderSamples: [...seedRender],
    recentCmds: [...initialCmds],
    nextSeq: 21,
    totalDispatches: 20,
    totalRenders: 20,
    slowDispatches: 0,
    slowRenders: 0,
    dispatchMaxUs: 112,
    renderMaxUs: 148,
  };

  function calcPct(samples) {
    if (!samples.length) return [0, 0, 0];
    const sorted = [...samples].sort((a, b) => a - b);
    const len = sorted.length;
    const idx = (pct) => Math.min(Math.max(Math.ceil((len * pct) / 100) - 1, 0), len - 1);
    return [sorted[idx(50)], sorted[idx(95)], sorted[idx(99)]];
  }

  return {
    record(commandSummary, durationUs) {
      const clean = String(commandSummary).slice(0, 120);
      state.totalDispatches += 1;
      if (durationUs > SLOW_THRESHOLD_US) state.slowDispatches += 1;
      if (durationUs > state.dispatchMaxUs) state.dispatchMaxUs = durationUs;
      if (state.dispatchSamples.length >= RING_CAP) state.dispatchSamples.pop();
      state.dispatchSamples.unshift(durationUs);

      const renderUs = Math.max(28, Math.min(146, Math.round(durationUs * 1.6 + 14)));
      state.totalRenders += 1;
      if (renderUs > SLOW_THRESHOLD_US) state.slowRenders += 1;
      if (renderUs > state.renderMaxUs) state.renderMaxUs = renderUs;
      if (state.renderSamples.length >= RING_CAP) state.renderSamples.pop();
      state.renderSamples.unshift(renderUs);

      const rec = { seq: state.nextSeq, command: clean, durationUs };
      state.nextSeq += 1;
      if (state.recentCmds.length >= CMD_CAP) state.recentCmds.pop();
      state.recentCmds.unshift(rec);
      return rec;
    },
    stats() {
      const [dp50, dp95, dp99] = calcPct(state.dispatchSamples);
      const [rp50, rp95, rp99] = calcPct(state.renderSamples);
      return {
        totalDispatches: state.totalDispatches,
        totalRenders: state.totalRenders,
        slowDispatches: state.slowDispatches,
        slowRenders: state.slowRenders,
        dispatchP50: dp50,
        dispatchP95: dp95,
        dispatchP99: dp99,
        dispatchMax: state.dispatchMaxUs,
        renderP50: rp50,
        renderP95: rp95,
        renderP99: rp99,
        renderMax: state.renderMaxUs,
      };
    },
    recent(limit = 20) {
      return state.recentCmds.slice(0, limit);
    },
  };
}

/* ── Fuzzy Matcher for <leader>ff Picker ───────────────────────────────── */

function fuzzyMatch(query, candidate) {
  if (!query) return { matched: true, score: 100, indices: [] };
  const q = query.toLowerCase();
  const c = candidate.toLowerCase();

  const subIdx = c.indexOf(q);
  if (subIdx !== -1) {
    const indices = [];
    for (let k = 0; k < q.length; k += 1) indices.push(subIdx + k);
    const bonus = subIdx === 0 || candidate[subIdx - 1] === "/" ? 40 : 20;
    return { matched: true, score: 100 + bonus - candidate.length * 0.2, indices };
  }

  const indices = [];
  let qi = 0;
  let score = 0;
  let prevIdx = -2;
  for (let ci = 0; ci < c.length && qi < q.length; ci += 1) {
    if (c[ci] === q[qi]) {
      indices.push(ci);
      score += ci === prevIdx + 1 ? 12 : 4;
      if (ci === 0 || "/._-".includes(candidate[ci - 1])) score += 8;
      prevIdx = ci;
      qi += 1;
    }
  }
  if (qi < q.length) return { matched: false, score: -1, indices: [] };
  return { matched: true, score, indices };
}

function renderFuzzyHighlighted(text, indices) {
  const hitSet = new Set(indices);
  let html = "";
  for (let i = 0; i < text.length; i += 1) {
    const ch = escapeHtml(text[i]);
    html += hitSet.has(i) ? `<span class="tui-picker-match">${ch}</span>` : ch;
  }
  return html;
}

/* ── Scenario 5 Grammar Initial Buffer ─────────────────────────────────── */

const GRAMMAR_INITIAL = {
  lines: [
    "pub struct AgentSession {",
    "    pub name: String,",
    "    pub prompt: String,",
    "}",
    "",
    "pub fn greet_agent(role: String) -> String {",
    "    let banner = \"claude ready in vix\";",
    "    let mode_tag = \"TERMINAL\";",
    "    format!(\"{banner} [{mode_tag}] {role}\")",
    "}",
  ],
  cursorLine: 6,
  cursorCol: 18,
  mode: "NORMAL",
  register: "\"\"",
  ast: 'Ready — click a Vim grammar pill above (e.g. ci", di{, 2dd, Ctrl+v I // )',
  label: "Initial buffer",
};

/* ── Main Mount Function ───────────────────────────────────────────────── */

export function mountSimulator(root = document.getElementById("vix-simulator-root")) {
  const host = typeof root === "string" ? document.querySelector(root) : root;
  if (!host || host.dataset.vixSimMounted === "true") return null;
  host.dataset.vixSimMounted = "true";

  const perf = createPerfRecorder();

  const state = {
    theme: "default",
    scenario: 1,
    tabFilterAgents: false,
    mobileDockOpen: false,

    // Live Command Bus Wire
    bus: {
      actor: "ACTOR: AGENT · OSC 7501",
      isAgent: true,
      cmd: 'OscEvent::AgentStatus { app: "claude", state: Blocked, kind: Permission }',
      durationUs: 18,
      seq: 20,
    },
    cmdLineMsg: '⚠ claude needs permission · press <leader>a or Ctrl+Space for Vi Copy Mode',

    // Scenario 1: Agent Pairing
    s1: {
      focus: "pty", // "dock" | "editor" | "pty"
      selectedSession: "claude",
      cursorLine: 13,
      cursorCol: 8,
      copyMode: false,
      copyVisual: true,
      promptZoneIdx: 1,
      toastVisible: true,
      claudeAllowed: false,
    },

    // Scenario 2: Git & vix review
    s2: {
      view: "changes", // "changes" | "commits"
      selectedCommit: 0,
      hunkStaged: false,
      nextCommentId: 3,
      presetIdx: 0,
      comments: [
        {
          id: 1,
          file: "crates/vix-core/src/osc.rs",
          line: 88,
          side: "new",
          author: "human",
          body: "Support URL-safe base64 in OSC 7501 msg payloads",
          resolved: false,
        },
        {
          id: 2,
          file: "crates/vix-core/src/osc.rs",
          line: 95,
          side: "new",
          author: "agent",
          body: "Handled RFC 4648 URL_SAFE_NO_PAD + added regression test",
          resolved: false,
        },
      ],
    },

    // Scenario 3: Splits & Fuzzy <leader>ff
    s3: {
      activeSplit: 0, // 0 = left split, 1 = right split
      panes: ["crates/vix-core/src/app.rs", "vixrc.example"],
      cursors: [5, 6],
      pickerOpen: true,
      pickerQuery: "",
      pickerSel: 0,
    },

    // Scenario 4: :perf Telemetry
    s4: {
      cursorLine: 7,
      logEnabled: false,
    },

    // Scenario 5: Vim Grammar & Startup Welcome
    s5: {
      showWelcome: false,
      history: [structuredCloneSnapshot(GRAMMAR_INITIAL)],
      histIdx: 0,
    },
  };

  function structuredCloneSnapshot(snap) {
    return {
      lines: [...snap.lines],
      cursorLine: snap.cursorLine,
      cursorCol: snap.cursorCol,
      mode: snap.mode,
      register: snap.register,
      ast: snap.ast,
      label: snap.label,
    };
  }

  let busFlashTimer = null;

  function dispatchSim({
    cmd,
    actor = "ACTOR: HUMAN · CSI-u",
    isAgent = false,
    durationUs = 18,
    msg = "",
  }) {
    const rec = perf.record(cmd, durationUs);
    state.bus = {
      actor,
      isAgent,
      cmd: cmd.startsWith("Command::") || cmd.startsWith("OscEvent::") ? cmd : `Command::${cmd}`,
      durationUs: rec.durationUs,
      seq: rec.seq,
    };
    if (msg) state.cmdLineMsg = msg;
    renderAll();
    triggerBusFlash();
  }

  function triggerBusFlash() {
    const busEl = host.querySelector(".vix-sim__bus");
    if (!busEl) return;
    busEl.classList.remove("is-flashing");
    void busEl.offsetWidth;
    busEl.classList.add("is-flashing");
    clearTimeout(busFlashTimer);
    busFlashTimer = setTimeout(() => busEl.classList.remove("is-flashing"), 520);
  }

  /* ── Build Shell DOM Once ────────────────────────────────────────────── */

  host.innerHTML = `
    <div class="vix-sim" data-vix-theme="${state.theme}">
      <div class="vix-sim__controls" role="toolbar" aria-label="Simulator Scenario and Theme Controls">
        <div class="vix-sim__scenarios" role="tablist" aria-label="vix Workbench Scenarios"></div>
        <div class="vix-sim__themes" role="group" aria-label="vix Built-in Themes"></div>
      </div>

      <div class="vix-sim__frame" tabindex="0" aria-label="Interactive vix v0.3.0 Terminal Workbench">
        <div class="vix-sim__windowbar">
          <div class="vix-sim__dots" aria-hidden="true">
            <span class="vix-sim__dot vix-sim__dot--close"></span>
            <span class="vix-sim__dot vix-sim__dot--min"></span>
            <span class="vix-sim__dot vix-sim__dot--max"></span>
          </div>
          <div class="vix-sim__tabline"></div>
          <button type="button" class="vix-sim__tab-filter" data-action="toggle-tab-filter" title="Filter tabline (:tabs all | agents)"></button>
        </div>

        <div class="vix-sim__mobile-bar"></div>
        <div class="vix-sim__workspace"></div>
        <div class="vix-sim__statusbar"></div>
        <div class="vix-sim__cmdbar"></div>
      </div>

      <div class="vix-sim__bus" aria-live="polite"></div>
    </div>
  `;

  const simRoot = host.querySelector(".vix-sim");
  const scenariosEl = host.querySelector(".vix-sim__scenarios");
  const themesEl = host.querySelector(".vix-sim__themes");
  const tablineEl = host.querySelector(".vix-sim__tabline");
  const tabFilterBtn = host.querySelector(".vix-sim__tab-filter");
  const mobileBarEl = host.querySelector(".vix-sim__mobile-bar");
  const workspaceEl = host.querySelector(".vix-sim__workspace");
  const statusbarEl = host.querySelector(".vix-sim__statusbar");
  const cmdbarEl = host.querySelector(".vix-sim__cmdbar");
  const busEl = host.querySelector(".vix-sim__bus");
  const frameEl = host.querySelector(".vix-sim__frame");

  /* ── Render Top Controls & Tabline ───────────────────────────────────── */

  function renderControls() {
    simRoot.setAttribute("data-vix-theme", state.theme);

    scenariosEl.innerHTML = SCENARIOS.map(
      (s) => `
        <button type="button"
          class="vix-sim__scenario-btn ${state.scenario === s.id ? "is-active" : ""}"
          role="tab"
          aria-selected="${state.scenario === s.id}"
          data-action="select-scenario"
          data-scenario="${s.id}">
          <span class="vix-sim__scenario-key">${s.key}</span>
          <span>${escapeHtml(s.label)}</span>
        </button>`
    ).join("");

    themesEl.innerHTML =
      `<span class="vix-sim__themes-label">:theme</span>` +
      THEMES.map(
        (t) => `
          <button type="button"
            class="vix-sim__theme-pill ${state.theme === t.id ? "is-active" : ""}"
            data-action="select-theme"
            data-theme="${t.id}">
            <span class="vix-sim__swatch" style="background:${t.swatch}"></span>
            <span>${t.label}</span>
          </button>`
      ).join("");
  }

  function renderTabline() {
    const claudeIcon = state.s1.claudeAllowed
      ? `<span class="tok-term">◐</span>`
      : `<span class="tok-err">!</span>`;

    const allTabs = [
      { id: "osc", kind: "file", html: `1: osc.rs` },
      { id: "claude", kind: "agent", html: `2: ${claudeIcon} claude` },
      { id: "codex", kind: "agent", html: `3: <span class="tok-term">◐</span> codex` },
      { id: "cargo", kind: "term", html: `4: <span class="tok-term">&gt;_</span> cargo` },
    ];

    const visible = state.tabFilterAgents
      ? allTabs.filter((t) => t.kind === "agent")
      : allTabs;

    const activeTabId =
      state.scenario === 1
        ? state.s1.focus === "editor"
          ? "osc"
          : state.s1.selectedSession === "aider"
          ? "claude"
          : state.s1.selectedSession
        : "osc";

    tablineEl.innerHTML = visible
      .map((t, i) => {
        const sep = i < visible.length - 1 ? `<span class="vix-sim__tab-sep">│</span>` : "";
        return `
          <button type="button"
            class="vix-sim__tab ${activeTabId === t.id ? "is-active" : ""}"
            data-action="select-tab"
            data-tab="${t.id}">${t.html}</button>${sep}`;
      })
      .join("");

    tabFilterBtn.className = `vix-sim__tab-filter ${state.tabFilterAgents ? "is-filtered" : ""}`;
    tabFilterBtn.textContent = state.tabFilterAgents ? "[agents]" : "[all · :tabs agents]";
  }

  /* ── Render Code Lines Helper ────────────────────────────────────────── */

  function renderCodeBuffer(filePath, cursorLine, paneTag, extraOpts = {}) {
    const file = VIX_FILES[filePath] || VIX_FILES["crates/vix-core/src/osc.rs"];
    const lines = extraOpts.overrideLines || file.lines;
    const clampedCursor = Math.max(0, Math.min(cursorLine, Math.max(0, lines.length - 1)));
    const braceMap = file.lang === "rust" ? findMatchingBracePair(lines, clampedCursor) : new Map();

    return `
      <div class="tui-code">
        ${lines
          .map((line, idx) => {
            const isCur = idx === clampedCursor;
            const cols = braceMap.get(idx) || null;
            const rendered =
              file.lang === "toml" ? highlightTomlLine(line) : highlightRustLine(line, cols);
            return `
              <div class="tui-code-line ${isCur ? "is-cursor" : ""}"
                   data-action="click-line"
                   data-pane="${paneTag}"
                   data-line="${idx}">
                <span class="tui-gutter">${String(idx + 1).padStart(3, " ")} │</span>
                <span class="tui-code-text">${rendered || " "}</span>
              </div>`;
          })
          .join("")}
      </div>`;
  }

  /* ── Scenario 1: Agent Pairing (v0.3.0) ──────────────────────────────── */

  function getPtySessionData(session, s1) {
    if (session === "codex") {
      return {
        title: s1.copyMode ? "codex [COPY · ALT SCREEN · i:live]" : "codex",
        zones: [1, 5, 10],
        yankText: "◐ Scanning crates/vix-core/src/osc.rs (chunk boundary UTF-8 tests)\n  ✓ test_osc_7501_split_chunks ... ok (14µs)\n  ✓ test_osc_133_prompt_zones ... ok (9µs)",
        lines: [
          { z: 0, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-term">codex</span> <span class="tok-punc">~/dev/vix</span> <span class="tok-kw">&gt;</span> audit OSC 7501 chunked base64` },
          { html: `<span class="tok-term">◐ [OSC 9;4;1;68]</span> Progress <span class="tok-num">68%</span> — Scanning <span class="tok-str">crates/vix-core/src/osc.rs</span>` },
          { sel: true, html: `  • Checked arbitrary PTY read splits across 1..64 byte boundaries` },
          { sel: true, html: `  • <span class="tok-ok">✓</span> test_osc_7501_split_chunks ... <span class="tok-ok">ok</span>` },
          { z: 1, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-term">codex</span> <span class="tok-punc">~/dev/vix</span> <span class="tok-kw">&gt;</span> verify zero TUI deps in vix-core` },
          { sel: true, html: `  • <span class="tok-ok">✓</span> cargo tree -p vix --no-default-features: 0 tree-sitter` },
          { cursor: true, html: `  <span class="tok-term">▌</span> Streaming patch summary…` },
        ],
      };
    }
    if (session === "aider") {
      return {
        title: s1.copyMode ? "aider [COPY · i:live]" : "aider",
        zones: [0, 4],
        yankText: "test result: ok. 36 passed; 0 failed; finished in 0.04s",
        lines: [
          { z: 0, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-ok">aider</span> <span class="tok-punc">main</span> <span class="tok-kw">&gt;</span> /test cargo test -p vix-core vim_invariants` },
          { sel: true, html: `   Compiling vix-core v0.3.0 (/home/user/dev/vix/crates/vix-core)` },
          { sel: true, html: `running 36 tests — cursor bounds &amp; undo/redo byte-exact` },
          { sel: true, html: `<span class="tok-ok">test result: ok. 36 passed; 0 failed; 0 ignored (0.04s)</span>` },
          { z: 1, cursor: true, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-ok">✓</span> <span class="tok-ag">[OSC 7501 state=done]</span> Ready for human review in <span class="tok-cmd">&lt;leader&gt;g</span>` },
        ],
      };
    }
    if (session === "cargo") {
      return {
        title: s1.copyMode ? "cargo [COPY · i:live]" : "cargo",
        zones: [0, 5],
        yankText: "Finished `test` profile [unoptimized + debuginfo] in 0.28s\n     Running unittests src/lib.rs (vix-core): 412 passed",
        lines: [
          { z: 0, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-term">user@vix</span>:<span class="tok-fn">~/dev/vix</span>$ cargo test --workspace --locked` },
          { html: `    <span class="tok-ok">Finished</span> \`test\` profile in 0.28s` },
          { sel: true, html: `     <span class="tok-ok">Running</span> crates/vix-core: <span class="tok-num">412</span> passed; <span class="tok-num">0</span> failed` },
          { sel: true, html: `     <span class="tok-ok">Running</span> crates/vix-tui:  <span class="tok-num">184</span> passed; <span class="tok-num">0</span> failed` },
          { sel: true, html: `     <span class="tok-ok">Running</span> crates/vix:       <span class="tok-num">29</span> passed; <span class="tok-num">0</span> failed` },
          { z: 1, cursor: true, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-term">user@vix</span>:<span class="tok-fn">~/dev/vix</span>$ <span class="tok-term">█</span>` },
        ],
      };
    }

    // Default: claude
    const lines = [
      { z: 0, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-ag">claude</span> <span class="tok-punc">(Opus · vix-core)</span> <span class="tok-kw">&gt;</span> Wire URL-safe base64 in OSC 7501` },
      { html: `  <span class="tok-ok">✓</span> Read <span class="tok-str">crates/vix-core/src/osc.rs</span> (lines 1..145)` },
      { sel: true, html: `  <span class="tok-ok">✓</span> Patched <span class="tok-fn">decode_base64</span> for RFC 4648 <span class="tok-type">URL_SAFE_NO_PAD</span>` },
      { sel: true, html: `  <span class="tok-ok">✓</span> Replied to <span class="tok-cmd">vix review #2</span> in <span class="tok-str">.git/vix-review.json</span>` },
      { z: 1, sel: true, html: `<span class="tok-cm">[OSC 133;A]</span> <span class="tok-ag">[OSC 7501 state=${s1.claudeAllowed ? "working" : "blocked"}:kind=permission]</span>` },
    ];

    if (s1.claudeAllowed) {
      lines.push({
        z: 2,
        cursor: true,
        html: `  <span class="tok-ok">✓ Allowed:</span> running <span class="tok-term">cargo test --workspace --locked</span>… <span class="tok-num">92%</span>`,
      });
    } else {
      lines.push({
        z: 2,
        cursor: true,
        html: `  <span class="tok-cmd">⚠ Permission needed:</span> Allow <span class="tok-str">cargo test --workspace</span>? <span class="tok-punc">[y/n]</span>`,
      });
    }

    return {
      title: s1.copyMode ? "claude [COPY · ALT SCREEN · i:live]" : "claude",
      zones: [0, 4, 5],
      yankText:
        "✓ Patched decode_base64 for RFC 4648 URL_SAFE_NO_PAD\n✓ Replied to vix review #2 in .git/vix-review.json\n[OSC 7501 state=blocked:kind=permission]",
      lines,
    };
  }

  function renderScenario1() {
    const { s1 } = state;
    const pty = getPtySessionData(s1.selectedSession, s1);

    const claudeBadge = s1.claudeAllowed
      ? `<span class="tok-term">92%</span>`
      : `<span class="tok-cmd">[perm]</span>`;
    const claudePrefix = s1.claudeAllowed
      ? `<span class="tok-term">◐</span>`
      : `<span class="tok-err">!</span>`;
    const claudeSub = s1.claudeAllowed
      ? "Running cargo test --workspace"
      : "Allow cargo test --workspace?";

    const dockBorder = s1.focus === "dock" ? "tui-pane--active-agents" : "";
    const editorBorder = s1.focus === "editor" ? "tui-pane--active-normal" : "";
    const ptyBorder =
      s1.focus === "pty"
        ? s1.copyMode
          ? s1.copyVisual
            ? "tui-pane--active-visual"
            : "tui-pane--active-normal"
          : "tui-pane--active-terminal"
        : "";

    const activeZone = s1.promptZoneIdx % 3;

    return `
      <aside class="tui-pane tui-pane--dock ${dockBorder} ${state.mobileDockOpen ? "" : "is-mobile-collapsed"}">
        <span class="tui-pane__title-top">╭─ Agents &amp; Terms [All] ─╮</span>
        <span class="tui-pane__title-bottom">╰─ n:term a:agent r:ren x:kill ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-section-hdr tui-section-hdr--agents">── Agents (3) ──</div>

          <button type="button" class="tui-session-item ${s1.selectedSession === "claude" ? "is-selected" : ""}"
                  data-action="select-session" data-session="claude">
            <div class="tui-session-row">
              <span class="tui-session-name">${s1.selectedSession === "claude" ? "▸" : " "}${claudePrefix} claude</span>
              ${claudeBadge}
            </div>
            <div class="tui-session-sub">${escapeHtml(claudeSub)}</div>
          </button>

          <button type="button" class="tui-session-item ${s1.selectedSession === "codex" ? "is-selected" : ""}"
                  data-action="select-session" data-session="codex">
            <div class="tui-session-row">
              <span class="tui-session-name">${s1.selectedSession === "codex" ? "▸" : " "}<span class="tok-term">◐</span> codex</span>
              <span class="tok-term">68%</span>
            </div>
            <div class="tui-progress-track"><div class="tui-progress-fill" style="width:68%"></div></div>
            <div class="tui-session-sub">Scanning src/osc.rs</div>
          </button>

          <button type="button" class="tui-session-item ${s1.selectedSession === "aider" ? "is-selected" : ""}"
                  data-action="select-session" data-session="aider">
            <div class="tui-session-row">
              <span class="tui-session-name">${s1.selectedSession === "aider" ? "▸" : " "}<span class="tok-ok">✓</span> aider</span>
              <span class="tok-ok">done</span>
            </div>
            <div class="tui-session-sub">36 vim_invariants pass</div>
          </button>

          <div class="tui-section-hdr tui-section-hdr--terminal">── Terminals (1) ──</div>

          <button type="button" class="tui-session-item ${s1.selectedSession === "cargo" ? "is-selected" : ""}"
                  data-action="select-session" data-session="cargo">
            <div class="tui-session-row">
              <span class="tui-session-name">${s1.selectedSession === "cargo" ? "▸" : " "}<span class="tok-term">&gt;_</span> cargo</span>
              <span class="tok-cm">zsh</span>
            </div>
            <div class="tui-session-sub">cargo test --workspace</div>
          </button>
        </div>
      </aside>

      <section class="tui-pane ${editorBorder}">
        <span class="tui-pane__title-top">╭─ src/osc.rs ─╮</span>
        <span class="tui-pane__title-bottom">╰─ utf-8 · rust · tree-sitter ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          ${renderCodeBuffer("crates/vix-core/src/osc.rs", s1.cursorLine, "s1-editor")}
        </div>
      </section>

      <section class="tui-pane ${ptyBorder}">
        <span class="tui-pane__title-top">╭─ ${escapeHtml(pty.title)} ─╮</span>
        <span class="tui-pane__title-bottom">╰─ ${s1.copyMode ? "Vi Copy · hjkl / v / y / i:live" : "PTY Live · OSC 7501 + OSC 133"} ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-toolbar">
            <button type="button"
              class="tui-btn ${s1.copyMode ? "tui-btn--visual is-active" : "tui-btn--accent"}"
              data-action="toggle-copy-mode">
              Ctrl+Space · ${s1.copyMode ? "Return Live (i)" : "Toggle Vi Copy Mode"}
            </button>
            ${
              s1.copyMode
                ? `<button type="button" class="tui-btn" data-action="toggle-copy-submode">
                     ${s1.copyVisual ? "Mode: VISUAL (v)" : "Mode: NORMAL (Esc)"}
                   </button>`
                : ""
            }
            <button type="button" class="tui-btn" data-action="jump-prompt-zone">
              ]c / [c · Jump Prompt (OSC 133)
            </button>
            <button type="button" class="tui-btn tui-btn--command" data-action="yank-pty">
              &quot;+y · Yank Selection (OSC 52)
            </button>
            ${
              !s1.toastVisible
                ? `<button type="button" class="tui-btn" data-action="retrigger-toast" title="Simulate incoming OSC 7501 permission signal">
                     ⚡ Emit OSC 7501
                   </button>`
                : ""
            }
          </div>

          <div class="tui-pty-wrap">
            ${
              s1.toastVisible
                ? `<div class="tui-toast" role="region" aria-label="Agent Attention Toast">
                     <span class="tui-toast__title">⚠ claude: Allow bash? · &lt;leader&gt;a</span>
                     <button type="button" class="tui-toast__btn tui-toast__btn--allow" data-action="allow-toast">Allow (y)</button>
                     <button type="button" class="tui-toast__btn" data-action="dismiss-toast">Dismiss</button>
                   </div>`
                : ""
            }
            <div class="tui-pty-lines" data-action="focus-pty">
              ${pty.lines
                .map((ln) => {
                  const isZone = typeof ln.z === "number";
                  const isZoneActive = isZone && ln.z === activeZone;
                  const showSel = s1.copyMode && s1.copyVisual && ln.sel;
                  const showRevCursor = s1.copyMode && ln.cursor;
                  const inner = showSel
                    ? `<span class="tui-pty-sel">${ln.html}</span>`
                    : ln.html;
                  const withCur = showRevCursor
                    ? `${inner} <span class="tui-cursor-cell">█</span>`
                    : inner;
                  return `<div class="tui-pty-line ${isZone ? "is-prompt-zone" : ""} ${isZoneActive ? "is-prompt-active" : ""}">${withCur}</div>`;
                })
                .join("")}
            </div>
          </div>
        </div>
      </section>
    `;
  }

  /* ── Scenario 2: Git & vix review ────────────────────────────────────── */

  const COMMITS = [
    { hash: "1d845d3", title: "M8a agent & terminal buffers", stats: "14 files, +2,840 -62" },
    { hash: "475277e", title: "Git Commits view & :lang", stats: "6 files, +612 -48" },
    { hash: "fbcbd94", title: "Languages pack & :theme", stats: "9 files, +1,190 -31" },
  ];

  const COMMENT_PRESETS = [
    { author: "human", line: 96, body: "Verify unpadded 2-byte tail rejects trailing non-zero bits" },
    { author: "agent", line: 96, body: "Added strict bit-mask check + unit test in osc::tests" },
  ];

  function renderScenario2() {
    const { s2 } = state;
    const openCount = s2.comments.filter((c) => !c.resolved).length;
    const totalComments = s2.comments.length;
    const stagedCount = s2.hunkStaged ? 2 : 1;
    const unstagedCount = s2.hunkStaged ? 1 : 2;

    const dockTitle =
      s2.view === "changes"
        ? "Git · Changes [Tab:Commits]"
        : "Git · Commits [Tab:Changes]";

    const reviewStoreJson = JSON.stringify(
      {
        version: 1,
        next_id: s2.nextCommentId,
        comments: s2.comments.map((c) => ({
          id: c.id,
          file: c.file,
          line: c.line,
          side: c.side,
          author: c.author,
          body: c.body,
          resolved: c.resolved,
        })),
      },
      null,
      2
    );

    return `
      <aside class="tui-pane tui-pane--dock tui-pane--active-kw ${state.mobileDockOpen ? "" : "is-mobile-collapsed"}">
        <span class="tui-pane__title-top">╭─ ${escapeHtml(dockTitle)} ─╮</span>
        <span class="tui-pane__title-bottom">╰─ s:stage m:comment t:resolve ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-toolbar">
            <button type="button" class="tui-btn tui-btn--command" data-action="git-toggle-view">
              Tab · Switch to ${s2.view === "changes" ? "Commits" : "Changes"}
            </button>
          </div>

          ${
            s2.view === "changes"
              ? `
                <div class="tui-section-hdr tui-section-hdr--staged">▾ Staged Changes (${stagedCount})</div>
                <button type="button" class="tui-git-item" data-action="git-select-file" data-file="theme.rs">
                  <span><span class="tok-ok">M</span> src/theme.rs</span>
                  <span class="tok-ok">+17 -2</span>
                </button>
                ${
                  s2.hunkStaged
                    ? `<button type="button" class="tui-git-item is-selected" data-action="git-select-file" data-file="osc.rs">
                         <span><span class="tok-ok">M</span> src/osc.rs</span>
                         <span class="tok-cmd">💬${openCount}/${totalComments}</span>
                       </button>`
                    : ""
                }

                <div class="tui-section-hdr tui-section-hdr--git" style="margin-top:8px">▾ Unstaged Changes (${unstagedCount})</div>
                ${
                  !s2.hunkStaged
                    ? `<button type="button" class="tui-git-item is-selected" data-action="git-select-file" data-file="osc.rs">
                         <span><span class="tok-cmd">M</span> src/osc.rs</span>
                         <span class="tok-cmd">💬${openCount}/${totalComments}</span>
                       </button>`
                    : ""
                }
                <button type="button" class="tui-git-item" data-action="git-select-file" data-file="render.rs">
                  <span><span class="tok-cmd">M</span> src/render.rs</span>
                  <span class="tok-cm">+17 -2</span>
                </button>
              `
              : `
                <div class="tui-section-hdr tui-section-hdr--git">▾ Recent Commits (main)</div>
                ${COMMITS.map(
                  (c, idx) => `
                    <button type="button"
                      class="tui-git-item ${s2.selectedCommit === idx ? "is-selected" : ""}"
                      data-action="git-select-commit"
                      data-commit="${idx}">
                      <span><span class="tok-cmd">${c.hash}</span> ${escapeHtml(c.title)}</span>
                    </button>`
                ).join("")}
              `
          }
        </div>
      </aside>

      <section class="tui-pane tui-pane--active-normal">
        <span class="tui-pane__title-top">╭─ Continuous Diff (2 files, +48 -6, ${openCount} open / ${totalComments} comments) ─╮</span>
        <span class="tui-pane__title-bottom">╰─ ]h/[h:hunk · ]c/[c:comment · .git/vix-review.json ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-diff-banner">━━ crates/vix-core/src/osc.rs (+31 -4) [${s2.hunkStaged ? "Staged ✓" : "Unstaged"}] ━━━━━━━━━━━━━━</div>

          <div class="tui-diff-hunk">
            <span>@@ -84,6 +84,19 @@ pub fn parse_osc_7501(raw: &amp;[u8])</span>
            <div style="display:flex;gap:6px;flex-wrap:wrap">
              <button type="button" class="tui-btn ${s2.hunkStaged ? "tui-btn--ok" : "tui-btn--accent"}" data-action="git-toggle-stage">
                ${s2.hunkStaged ? "u · Unstage Hunk" : "s · Stage Hunk"}
              </button>
              <button type="button" class="tui-btn tui-btn--command" data-action="git-add-comment">
                Add Comment (m)
              </button>
            </div>
          </div>

          <div style="overflow-x:auto;padding:4px 0">
            <div class="tui-diff-row">
              <span class="tui-diff-nums">84  84 │</span><span>     match key {</span>
            </div>
            <div class="tui-diff-row tui-diff-row--del">
              <span class="tui-diff-nums">85     │</span><span>-        "msg" =&gt; status.msg = decode_std_b64(val),</span>
            </div>
            <div class="tui-diff-row tui-diff-row--add">
              <span class="tui-diff-nums">    85 │</span><span>+        "msg" =&gt; status.msg = decode_base64(val), // std + URL_SAFE_NO_PAD</span>
            </div>
            <div class="tui-diff-row tui-diff-row--add">
              <span class="tui-diff-nums">    86 │</span><span>+        "kind" =&gt; status.kind = parse_attention_kind(val),</span>
            </div>

            ${s2.comments
              .map(
                (c) => `
                  <div class="tui-review-bubble ${c.resolved ? "is-resolved" : ""}">
                    <span>▎ ${c.resolved ? "✓" : "💬"} #${c.id} [${c.resolved ? "resolved · " + escapeHtml(c.author) : escapeHtml(c.author)}] ${escapeHtml(c.body)}</span>
                    <button type="button" class="tui-btn" data-action="git-toggle-resolve" data-id="${c.id}">
                      t · ${c.resolved ? "Reopen" : "Resolve"}
                    </button>
                  </div>`
              )
              .join("")}

            <div class="tui-diff-row">
              <span class="tui-diff-nums">87  97 │</span><span>         _ =&gt; {}</span>
            </div>
          </div>

          <div class="tui-review-drawer">
            <div class="tui-review-drawer__head">
              <span>$ vix review list --json  <span class="tok-cm">(.git/vix-review.json)</span></span>
              <button type="button" class="tui-btn" data-action="copy-review-json">Copy JSON</button>
            </div>
            <pre class="tui-review-drawer__json">${escapeHtml(reviewStoreJson)}</pre>
          </div>
        </div>
      </section>
    `;
  }

  /* ── Scenario 3: Splits & Fuzzy <Space>ff ────────────────────────────── */

  function getFilteredPickerFiles() {
    const q = state.s3.pickerQuery.trim();
    const results = [];
    for (const path of FILE_PATHS) {
      const m = fuzzyMatch(q, path);
      if (m.matched) {
        results.push({ path, score: m.score, indices: m.indices, lang: VIX_FILES[path].lang });
      }
    }
    results.sort((a, b) => b.score - a.score);
    return results;
  }

  function renderPickerRowsHtml(filtered) {
    if (!filtered.length) {
      return `<div style="padding:10px 8px;color:var(--tui-gutter)">No matching files in workspace</div>`;
    }
    const sel = Math.max(0, Math.min(state.s3.pickerSel, filtered.length - 1));
    return filtered
      .map(
        (item, idx) => `
          <button type="button"
            class="tui-picker-row ${idx === sel ? "is-selected" : ""}"
            data-action="picker-choose"
            data-path="${escapeHtml(item.path)}">
            <span>${idx === sel ? "▸ " : "  "}${renderFuzzyHighlighted(item.path, item.indices)}</span>
            <span class="tui-picker-lang">${escapeHtml(item.lang)}</span>
          </button>`
      )
      .join("");
  }

  function renderScenario3() {
    const { s3 } = state;
    const leftFile = s3.panes[0];
    const rightFile = s3.panes[1];
    const filtered = getFilteredPickerFiles();

    const treeItems = [
      { label: "▾ vix", dir: true, indent: 0 },
      { label: "▾ crates/vix-core/src", dir: true, indent: 1 },
      { label: "app.rs", path: "crates/vix-core/src/app.rs", indent: 2 },
      { label: "osc.rs", path: "crates/vix-core/src/osc.rs", indent: 2 },
      { label: "review.rs", path: "crates/vix-core/src/review.rs", indent: 2 },
      { label: "telemetry.rs", path: "crates/vix-core/src/telemetry.rs", indent: 2 },
      { label: "command.rs", path: "crates/vix-core/src/command.rs", indent: 2 },
      { label: "▾ crates/vix-tui/src", dir: true, indent: 1 },
      { label: "render.rs", path: "crates/vix-tui/src/render.rs", indent: 2 },
      { label: "theme.rs", path: "crates/vix-tui/src/theme.rs", indent: 2 },
      { label: "vixrc.example", path: "vixrc.example", indent: 1 },
    ];

    const activePath = s3.panes[s3.activeSplit];

    return `
      <aside class="tui-pane tui-pane--dock tui-pane--active-prop ${state.mobileDockOpen ? "" : "is-mobile-collapsed"}">
        <span class="tui-pane__title-top">╭─ Files ─╮</span>
        <span class="tui-pane__title-bottom">╰─ Enter:open v:vsplit &lt;Space&gt;e ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          ${treeItems
            .map((it) => {
              const pad = 8 + it.indent * 12;
              if (it.dir) {
                return `<div class="tui-tree-item" style="padding-left:${pad}px;color:var(--tui-syn-prop);font-weight:700;cursor:default">${escapeHtml(it.label)}</div>`;
              }
              return `
                <button type="button"
                  class="tui-tree-item ${activePath === it.path ? "is-active" : ""}"
                  style="padding-left:${pad}px"
                  data-action="tree-open"
                  data-path="${escapeHtml(it.path)}">
                  <span>≡ ${escapeHtml(it.label)}</span>
                </button>`;
            })
            .join("")}
        </div>
      </aside>

      <section class="tui-pane ${s3.activeSplit === 0 ? "tui-pane--active-normal" : ""}" data-action="focus-split" data-split="0">
        <span class="tui-pane__title-top">╭─ ${escapeHtml(VIX_FILES[leftFile].short)} [split 1/2] ─╮</span>
        <span class="tui-pane__title-bottom">╰─ ${escapeHtml(VIX_FILES[leftFile].lang)} ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-toolbar">
            <button type="button" class="tui-btn tui-btn--command" data-action="toggle-picker">
              &lt;leader&gt;ff · ${s3.pickerOpen ? "Close Picker" : "Reopen Picker"}
            </button>
            <button type="button" class="tui-btn" data-action="swap-split">
              &lt;C-w&gt;w · Swap Split
            </button>
          </div>
          ${renderCodeBuffer(leftFile, s3.cursors[0], "s3-left")}
        </div>
      </section>

      <section class="tui-pane ${s3.activeSplit === 1 ? "tui-pane--active-normal" : ""}" data-action="focus-split" data-split="1">
        <span class="tui-pane__title-top">╭─ ${escapeHtml(VIX_FILES[rightFile].short)} [split 2/2] ─╮</span>
        <span class="tui-pane__title-bottom">╰─ 8 valid ~/.vixrc keys ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          ${renderCodeBuffer(rightFile, s3.cursors[1], "s3-right")}
        </div>
      </section>

      ${
        s3.pickerOpen
          ? `<div class="tui-picker-overlay" data-action="picker-backdrop">
               <div class="tui-picker-modal" role="dialog" aria-label="Find Files Fuzzy Picker">
                 <span class="tui-picker-title" data-picker-title>╭─ Find Files (${filtered.length}/${FILE_PATHS.length}) ─╮</span>
                 <button type="button" class="tui-picker-close" data-action="toggle-picker">Esc</button>
                 <div class="tui-picker-input-row">
                   <span class="tui-picker-prompt">&gt;</span>
                   <input type="text"
                     class="tui-picker-input"
                     value="${escapeHtml(s3.pickerQuery)}"
                     placeholder="Fuzzy filter 8 vix files (e.g. osc, vixrc, perf)…"
                     autocomplete="off"
                     spellcheck="false" />
                 </div>
                 <div class="tui-picker-list" data-picker-list>
                   ${renderPickerRowsHtml(filtered)}
                 </div>
               </div>
             </div>`
          : ""
      }
    `;
  }

  /* ── Scenario 4: :perf Telemetry ─────────────────────────────────────── */

  function buildPlainPerfReport() {
    const st = perf.stats();
    const cmds = perf.recent(20);
    const logLine = state.s4.logEnabled
      ? "/tmp/vix_telemetry.jsonl (streaming JSONL)"
      : "disabled (run with --log <path> or VIX_LOG=<path>)";

    return [
      "Vi eXpress — Performance & Telemetry (:perf)",
      "",
      "Dispatch latency table",
      `  total: ${st.totalDispatches}`,
      `  slow (>16ms): ${st.slowDispatches}`,
      `  p50: ${st.dispatchP50}us`,
      `  p95: ${st.dispatchP95}us`,
      `  p99: ${st.dispatchP99}us`,
      `  max: ${st.dispatchMax}us`,
      "",
      "Render latency table",
      `  total: ${st.totalRenders}`,
      `  slow (>16ms): ${st.slowRenders}`,
      `  p50: ${st.renderP50}us`,
      `  p95: ${st.renderP95}us`,
      `  p99: ${st.renderP99}us`,
      `  max: ${st.renderMax}us`,
      "",
      "Workspace stats",
      "  buffers: 4",
      "  panes: 2",
      "  active buffer lines / bytes: 25 / 814",
      "",
      "Flight Recorder log path",
      `  ${logLine}`,
      "",
      "Recent commands (last 20)",
      ...cmds.map(
        (c) => `  #${String(c.seq).padEnd(4, " ")} | ${String(c.durationUs).padStart(6, " ")}us | ${c.command}`
      ),
    ].join("\n");
  }

  function renderScenario4() {
    const st = perf.stats();
    const cmds = perf.recent(20);
    const logStatus = state.s4.logEnabled
      ? `<span class="tok-ok">/tmp/vix_telemetry.jsonl</span> <span class="tok-cm">(JSONL Flight Recorder active)</span>`
      : `disabled (run with --log &lt;path&gt; or VIX_LOG=&lt;path&gt;)`;

    return `
      <section class="tui-pane">
        <span class="tui-pane__title-top">╭─ crates/vix-core/src/telemetry.rs ─╮</span>
        <span class="tui-pane__title-bottom">╰─ 512-sample ring buffer ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          ${renderCodeBuffer("crates/vix-core/src/telemetry.rs", state.s4.cursorLine, "s4-editor")}
        </div>
      </section>

      <section class="tui-pane tui-pane--active-command">
        <span class="tui-pane__title-top">╭─ [Perf] [RO] ─╮</span>
        <span class="tui-pane__title-bottom">╰─ :perf · 16ms frame budget = 16,000us ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-toolbar">
            <button type="button" class="tui-btn tui-btn--command" data-action="perf-burst">
              ⚡ Run 50-Command Burst
            </button>
            <button type="button" class="tui-btn" data-action="perf-toggle-log">
              Flight Recorder: ${state.s4.logEnabled ? "ON (--log)" : "OFF"}
            </button>
            <button type="button" class="tui-btn" data-action="perf-copy">
              Copy :perf
            </button>
          </div>

          <div class="tui-perf-report" style="padding:6px 10px 10px">
<div class="tui-perf-heading">Vi eXpress — Performance &amp; Telemetry (:perf)</div>
<div class="tui-perf-sec">Dispatch latency table</div>  total: <span class="tok-num">${st.totalDispatches}</span>
  slow (&gt;16ms): <span class="tok-ok">${st.slowDispatches}</span>
  p50: <span class="tok-term">${st.dispatchP50}us</span>   p95: <span class="tok-term">${st.dispatchP95}us</span>   p99: <span class="tok-cmd">${st.dispatchP99}us</span>   max: <span class="tok-num">${st.dispatchMax}us</span>
<div class="tui-perf-sec">Render latency table</div>  total: <span class="tok-num">${st.totalRenders}</span>
  slow (&gt;16ms): <span class="tok-ok">${st.slowRenders}</span>
  p50: <span class="tok-term">${st.renderP50}us</span>   p95: <span class="tok-term">${st.renderP95}us</span>   p99: <span class="tok-cmd">${st.renderP99}us</span>   max: <span class="tok-num">${st.renderMax}us</span>
<div class="tui-perf-sec">Flight Recorder: --log / VIX_LOG</div>  ${logStatus}
<div class="tui-perf-sec">Recent commands (last 20 · live ring buffer)</div>${cmds
              .map(
                (c) =>
                  `<div class="tui-perf-cmd-row">  #${String(c.seq).padEnd(4, " ")} | ${String(c.durationUs).padStart(5, " ")}us | ${escapeHtml(c.command)}</div>`
              )
              .join("")}</div>
        </div>
      </section>
    `;
  }

  /* ── Scenario 5: Vim Grammar & Authentic Startup Welcome ─────────────── */

  function currentGrammarSnap() {
    return state.s5.history[state.s5.histIdx];
  }

  function pushGrammarMutation(mutator) {
    const base = structuredCloneSnapshot(currentGrammarSnap());
    const result = mutator(base);
    if (!result) return;
    state.s5.showWelcome = false;
    state.s5.history = state.s5.history.slice(0, state.s5.histIdx + 1);
    state.s5.history.push(base);
    state.s5.histIdx = state.s5.history.length - 1;
    dispatchSim(result);
  }

  function applyVimAction(opKey) {
    if (opKey === "undo") {
      if (state.s5.histIdx > 0) {
        state.s5.histIdx -= 1;
        state.s5.showWelcome = false;
        const snap = currentGrammarSnap();
        dispatchSim({
          cmd: "Undo",
          durationUs: 12,
          msg: `1 change; before #${state.s5.histIdx + 1} (${snap.lines.length}L restored byte-for-byte)`,
        });
      } else {
        showToast("Already at oldest change");
      }
      return;
    }

    if (opKey === "redo") {
      if (state.s5.histIdx < state.s5.history.length - 1) {
        state.s5.histIdx += 1;
        state.s5.showWelcome = false;
        dispatchSim({
          cmd: "Redo",
          durationUs: 13,
          msg: `1 change; after #${state.s5.histIdx} (replayed transaction)`,
        });
      } else {
        showToast("Already at newest change");
      }
      return;
    }

    if (opKey === "reset") {
      state.s5.showWelcome = false;
      state.s5.history = [structuredCloneSnapshot(GRAMMAR_INITIAL)];
      state.s5.histIdx = 0;
      dispatchSim({
        cmd: "ReloadFile { force: true }",
        durationUs: 19,
        msg: '"grammar_demo.rs" restored cleanly',
      });
      return;
    }

    if (opKey === "ci-quote") {
      pushGrammarMutation((snap) => {
        let targetIdx = snap.lines.findIndex((l, idx) => idx >= snap.cursorLine && /"[^"]*"/.test(l));
        if (targetIdx === -1) targetIdx = snap.lines.findIndex((l) => /"[^"]*"/.test(l));
        if (targetIdx === -1) return null;
        const match = snap.lines[targetIdx].match(/"([^"]*)"/);
        snap.register = `"${match[1]}"`;
        snap.lines[targetIdx] = snap.lines[targetIdx].replace(/"[^"]*"/, '"vix-0.3.0-pty"');
        snap.cursorLine = targetIdx;
        snap.cursorCol = Math.max(0, snap.lines[targetIdx].indexOf('"') + 1);
        snap.mode = "INSERT";
        snap.label = 'ci" → Change Inner Quote';
        snap.ast = 'count: 1 · op: Change · target: TextObject { Inner, DoubleQuote }';
        return {
          cmd: "ApplyOperator { op: Change, target: TextObject { scope: Inner, kind: DoubleQuote }, count: 1 }",
          durationUs: 21,
          msg: 'ci" replaced string literal & committed ropey transaction',
        };
      });
      return;
    }

    if (opKey === "di-brace") {
      pushGrammarMutation((snap) => {
        const openIdx = snap.lines.findIndex((l) => l.includes("{"));
        const closeIdx = snap.lines.findIndex((l, i) => i > openIdx && l.trim() === "}");
        if (openIdx === -1 || closeIdx === -1 || closeIdx <= openIdx + 1) {
          snap.ast = "di{ (inner block already empty)";
          snap.label = "di{ (no-op)";
          return {
            cmd: "ApplyOperator { op: Delete, target: TextObject { scope: Inner, kind: Brace }, count: 1 }",
            durationUs: 15,
            msg: "di{ — inner brace block already empty",
          };
        }
        const removed = snap.lines.splice(openIdx + 1, closeIdx - openIdx - 1);
        snap.register = `${removed.length} lines`;
        snap.cursorLine = Math.min(openIdx, snap.lines.length - 1);
        snap.cursorCol = 0;
        snap.mode = "NORMAL";
        snap.label = `di{ (-${removed.length}L)`;
        snap.ast = "count: 1 · op: Delete · target: TextObject { Inner, Brace }";
        return {
          cmd: "ApplyOperator { op: Delete, target: TextObject { scope: Inner, kind: Brace }, count: 1 }",
          durationUs: 23,
          msg: `${removed.length} fewer lines in inner { ... } block`,
        };
      });
      return;
    }

    if (opKey === "2dd") {
      pushGrammarMutation((snap) => {
        if (snap.lines.length <= 1) return null;
        const start = Math.min(snap.cursorLine, snap.lines.length - 1);
        const delCount = Math.min(2, snap.lines.length - start);
        const removed = snap.lines.splice(start, delCount);
        if (!snap.lines.length) snap.lines.push("");
        snap.register = `${removed.length}L linewise`;
        snap.cursorLine = Math.min(start, snap.lines.length - 1);
        snap.cursorCol = 0;
        snap.mode = "NORMAL";
        snap.label = `2dd (-${removed.length}L)`;
        snap.ast = "count: 2 · op: Delete · target: Line";
        return {
          cmd: "ApplyOperator { op: Delete, target: Line, count: 2 }",
          durationUs: 16,
          msg: `${removed.length} fewer lines (linewise register updated)`,
        };
      });
      return;
    }

    if (opKey === "block-comment") {
      pushGrammarMutation((snap) => {
        const start = Math.min(snap.cursorLine, snap.lines.length - 1);
        const end = Math.min(start + 2, snap.lines.length - 1);
        for (let i = start; i <= end; i += 1) {
          snap.lines[i] = `// ${snap.lines[i]}`;
        }
        snap.mode = "VISUAL";
        snap.label = `Ctrl+v I // (${end - start + 1}L)`;
        snap.ast = 'VisualKind::Block · InsertColumnPrefix("// ")';
        return {
          cmd: 'VisualBlockInsert { prefix: "// ", rows: 3 }',
          durationUs: 27,
          msg: ` prefixed "// " across ${end - start + 1} visual-block rows`,
        };
      });
      return;
    }

    if (opKey === "sub-str") {
      pushGrammarMutation((snap) => {
        let hits = 0;
        let touchedLines = 0;
        snap.lines = snap.lines.map((line) => {
          if (!line.includes("String")) return line;
          touchedLines += 1;
          return line.replace(/String/g, () => {
            hits += 1;
            return "&str";
          });
        });
        snap.mode = "COMMAND";
        snap.label = `:%s/String/&str/g (${hits || 0}x)`;
        snap.ast = 'ExCommand::Substitute { range: AllLines, pat: "String", rep: "&str", global: true }';
        return {
          cmd: 'ExecuteExCommand("%s/String/&str/g")',
          durationUs: 34,
          msg: hits ? `${hits} substitutions on ${touchedLines} lines` : "Pattern not found: String",
        };
      });
    }
  }

  function renderScenario5() {
    const snap = currentGrammarSnap();

    return `
      <section class="tui-pane tui-pane--active-normal">
        <span class="tui-pane__title-top">╭─ ${state.s5.showWelcome ? "[No Name]" : "src/grammar_demo.rs [+]"} ─╮</span>
        <span class="tui-pane__title-bottom">╰─ cursor (${snap.cursorLine + 1}:${snap.cursorCol + 1}) &lt; ${snap.lines.length}L invariant ✓ ─╯</span>
        <div class="tui-pane__body tui-pane__body--flush">
          <div class="tui-toolbar">
            <button type="button" class="tui-btn tui-btn--accent" data-action="vim-op" data-op="ci-quote">ci&quot;</button>
            <button type="button" class="tui-btn tui-btn--accent" data-action="vim-op" data-op="di-brace">di{</button>
            <button type="button" class="tui-btn tui-btn--accent" data-action="vim-op" data-op="2dd">2dd</button>
            <button type="button" class="tui-btn tui-btn--accent" data-action="vim-op" data-op="block-comment">Ctrl+v I // </button>
            <button type="button" class="tui-btn tui-btn--command" data-action="vim-op" data-op="sub-str">:%s/String/&amp;str/g</button>
            <button type="button" class="tui-btn" data-action="vim-op" data-op="undo">u Undo</button>
            <button type="button" class="tui-btn" data-action="vim-op" data-op="redo">Ctrl+r Redo</button>
            <button type="button" class="tui-btn" data-action="vim-op" data-op="reset">Reset</button>
            <button type="button" class="tui-btn ${state.s5.showWelcome ? "tui-btn--command is-active" : ""}" data-action="toggle-welcome">
              ${state.s5.showWelcome ? "Back to Code" : "Show Startup Welcome"}
            </button>
          </div>

          ${
            state.s5.showWelcome
              ? `
                <div style="display:flex;flex:1;position:relative;padding:8px 0">
                  <div style="position:absolute;left:0;top:8px;bottom:8px;width:32px;color:var(--tui-gutter);padding-left:8px;line-height:1.6">~<br>~<br>~<br>~<br>~<br>~<br>~<br>~<br>~<br>~</div>
                  <div class="tui-welcome">
                    <div class="tui-welcome__title">Vi eXpress  v0.3.0</div>
                    <div class="tui-welcome__sub">A modern Vim-native editor built in Rust</div>
                    <div class="tui-welcome__row"><span class="tui-welcome__key">i          </span><span>Enter insert mode</span></div>
                    <div class="tui-welcome__row"><span class="tui-welcome__key">:e &lt;file&gt;  </span><span>Open or create a file</span></div>
                    <div class="tui-welcome__row"><span class="tui-welcome__key">:set rnu   </span><span>Toggle relative line numbers</span></div>
                    <div class="tui-welcome__row"><span class="tui-welcome__key">:help      </span><span>Open built-in help</span></div>
                    <div class="tui-welcome__row"><span class="tui-welcome__key">:q         </span><span>Quit vix</span></div>
                  </div>
                </div>
              `
              : renderCodeBuffer("crates/vix-core/src/osc.rs", snap.cursorLine, "s5-editor", {
                  overrideLines: snap.lines,
                })
          }
        </div>
      </section>

      <aside class="tui-pane">
        <span class="tui-pane__title-top">╭─ Grammar AST &amp; Undo Tree ─╮</span>
        <span class="tui-pane__title-bottom">╰─ ropey byte-exact snapshots ─╯</span>
        <div class="tui-pane__body">
          <div class="tui-ast-box">
            <div class="tui-ast-card">
              <div class="tui-ast-label">Parsed Composition</div>
              <div style="color:var(--tui-command);font-weight:600">${escapeHtml(snap.ast)}</div>
            </div>
            <div class="tui-ast-card">
              <div class="tui-ast-label">Unnamed Register (&quot;&quot;)</div>
              <div class="tok-str">${escapeHtml(snap.register)}</div>
            </div>
            <div class="tui-ast-card">
              <div class="tui-ast-label">Transaction History (${state.s5.histIdx + 1}/${state.s5.history.length})</div>
              ${state.s5.history
                .map(
                  (h, idx) => `
                    <div class="tui-undo-item ${idx === state.s5.histIdx ? "is-current" : ""}">
                      <span>${idx === state.s5.histIdx ? "▸" : " "} #${idx} ${escapeHtml(h.label)}</span>
                      <span>${h.lines.length}L</span>
                    </div>`
                )
                .join("")}
            </div>
          </div>
        </div>
      </aside>
    `;
  }

  /* ── Render Mobile Bar, Status Bar, Command Bar & Bus Wire ───────────── */

  function renderMobileBar() {
    const dockLabels = {
      1: "Agents & Terms (<leader>a)",
      2: "Git Sidebar (<leader>g)",
      3: "File Explorer (<leader>e)",
    };
    const label = dockLabels[state.scenario];
    if (!label) {
      mobileBarEl.innerHTML = "";
      mobileBarEl.style.display = "none";
      return;
    }
    mobileBarEl.style.display = "";
    mobileBarEl.innerHTML = `
      <button type="button" class="vix-sim__mobile-dock-btn" data-action="toggle-mobile-dock">
        ${state.mobileDockOpen ? "▾ Hide" : "▸ Show"} ${escapeHtml(label)}
      </button>
    `;
  }

  function getStatusDescriptor() {
    if (state.scenario === 1) {
      const { s1 } = state;
      if (s1.focus === "editor") {
        return {
          mode: "NORMAL",
          pillMod: "normal",
          file: "crates/vix-core/src/osc.rs",
          meta: "[buf 1/4]",
          pos: `${s1.cursorLine + 1}:${s1.cursorCol}`,
        };
      }
      if (s1.copyMode) {
        return {
          mode: s1.copyVisual ? "VISUAL" : "NORMAL",
          pillMod: s1.copyVisual ? "visual" : "normal",
          file: `term://${s1.selectedSession} [COPY]`,
          meta: "[RO] [buf 2/4]",
          pos: `${s1.promptZoneIdx + 1}:1`,
        };
      }
      return {
        mode: "TERMINAL",
        pillMod: "terminal",
        file: `agent://${s1.selectedSession}`,
        meta: "[PTY · live] [buf 2/4]",
        pos: "live",
      };
    }

    if (state.scenario === 2) {
      const openCount = state.s2.comments.filter((c) => !c.resolved).length;
      return {
        mode: "NORMAL",
        pillMod: "normal",
        file: "git://continuous-diff",
        meta: `[RO] [${openCount} open review]`,
        pos: "85:9",
      };
    }

    if (state.scenario === 3) {
      const activePath = state.s3.panes[state.s3.activeSplit];
      const cur = state.s3.cursors[state.s3.activeSplit] + 1;
      return {
        mode: state.s3.pickerOpen ? "COMMAND" : "NORMAL",
        pillMod: state.s3.pickerOpen ? "command" : "normal",
        file: activePath,
        meta: `[split ${state.s3.activeSplit + 1}/2]`,
        pos: `${cur}:1`,
      };
    }

    if (state.scenario === 4) {
      return {
        mode: "NORMAL",
        pillMod: "normal",
        file: "[Perf]",
        meta: "[RO] [buf 4/4]",
        pos: `${state.s4.cursorLine + 1}:1`,
      };
    }

    const snap = currentGrammarSnap();
    const modMap = { NORMAL: "normal", INSERT: "insert", VISUAL: "visual", COMMAND: "command" };
    return {
      mode: state.s5.showWelcome ? "NORMAL" : snap.mode,
      pillMod: state.s5.showWelcome ? "normal" : modMap[snap.mode] || "normal",
      file: state.s5.showWelcome ? "[No Name]" : "src/grammar_demo.rs [+]",
      meta: `[tx ${state.s5.histIdx + 1}/${state.s5.history.length}]`,
      pos: `${snap.cursorLine + 1}:${snap.cursorCol + 1}`,
    };
  }

  function renderFooterBars() {
    const st = getStatusDescriptor();
    const sc = SCENARIOS.find((s) => s.id === state.scenario) || SCENARIOS[0];
    const perfStats = perf.stats();

    statusbarEl.innerHTML = `
      <div class="vix-sim__status-left">
        <span class="vix-sim__mode-pill vix-sim__mode-pill--${st.pillMod}"> ${escapeHtml(st.mode)} </span>
        <span class="vix-sim__status-file">${escapeHtml(st.file)}</span>
        <span class="vix-sim__status-meta">${escapeHtml(st.meta)}</span>
      </div>
      <div class="vix-sim__status-right">
        <span>theme:${escapeHtml(state.theme)}</span>
        <span class="vix-sim__status-pos">${escapeHtml(st.pos)}</span>
      </div>
    `;

    cmdbarEl.innerHTML = `
      <span class="vix-sim__cmd-msg">${escapeHtml(state.cmdLineMsg)}</span>
      <span class="vix-sim__cmd-hint">${escapeHtml(sc.hint)}</span>
    `;

    busEl.innerHTML = `
      <div class="vix-sim__bus-flow">
        <span class="vix-sim__bus-actor ${state.bus.isAgent ? "vix-sim__bus-actor--agent" : ""}">
          ${escapeHtml(state.bus.actor)}
        </span>
        <span class="vix-sim__bus-arrow">→</span>
        <span class="vix-sim__bus-cmd">${escapeHtml(state.bus.cmd)}</span>
      </div>
      <div class="vix-sim__bus-metrics">
        <span>${state.bus.durationUs}µs · ${perfStats.slowDispatches} slow frames</span>
        <span class="vix-sim__bus-seq">#${state.bus.seq}</span>
      </div>
    `;
  }

  function renderWorkspace() {
    workspaceEl.className = `vix-sim__workspace vix-sim__workspace--s${state.scenario}`;
    if (state.scenario === 1) workspaceEl.innerHTML = renderScenario1();
    else if (state.scenario === 2) workspaceEl.innerHTML = renderScenario2();
    else if (state.scenario === 3) workspaceEl.innerHTML = renderScenario3();
    else if (state.scenario === 4) workspaceEl.innerHTML = renderScenario4();
    else workspaceEl.innerHTML = renderScenario5();

    if (state.scenario === 3 && state.s3.pickerOpen) {
      bindPickerInput();
    }
  }

  function bindPickerInput() {
    const input = workspaceEl.querySelector(".tui-picker-input");
    const listEl = workspaceEl.querySelector("[data-picker-list]");
    const titleEl = workspaceEl.querySelector("[data-picker-title]");
    if (!input || !listEl || !titleEl) return;

    input.addEventListener("input", () => {
      state.s3.pickerQuery = input.value;
      state.s3.pickerSel = 0;
      const filtered = getFilteredPickerFiles();
      titleEl.textContent = `╭─ Find Files (${filtered.length}/${FILE_PATHS.length}) ─╮`;
      listEl.innerHTML = renderPickerRowsHtml(filtered);

      const lastCh = input.value.slice(-1);
      const cmd = lastCh ? `PickerPushChar('${lastCh}')` : "PickerBackspace";
      const rec = perf.record(cmd, 11);
      state.bus = {
        actor: "ACTOR: HUMAN · CSI-u",
        isAgent: false,
        cmd: `Command::${cmd}`,
        durationUs: rec.durationUs,
        seq: rec.seq,
      };
      renderFooterBars();
      triggerBusFlash();
    });

    input.addEventListener("keydown", (e) => {
      const filtered = getFilteredPickerFiles();
      if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) {
        e.preventDefault();
        if (filtered.length) state.s3.pickerSel = (state.s3.pickerSel + 1) % filtered.length;
        listEl.innerHTML = renderPickerRowsHtml(filtered);
      } else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) {
        e.preventDefault();
        if (filtered.length) {
          state.s3.pickerSel = (state.s3.pickerSel - 1 + filtered.length) % filtered.length;
        }
        listEl.innerHTML = renderPickerRowsHtml(filtered);
      } else if (e.key === "Enter") {
        e.preventDefault();
        const chosen = filtered[state.s3.pickerSel];
        if (chosen) selectPickerFile(chosen.path);
      } else if (e.key === "Escape") {
        e.preventDefault();
        state.s3.pickerOpen = false;
        dispatchSim({
          cmd: "ClosePicker",
          durationUs: 9,
          msg: "Closed Find Files · click <leader>ff to reopen",
        });
      }
    });
  }

  function selectPickerFile(path) {
    state.s3.panes[state.s3.activeSplit] = path;
    state.s3.cursors[state.s3.activeSplit] = 0;
    state.s3.pickerOpen = false;
    dispatchSim({
      cmd: `PickerSelect { path: "${path}", split: None }`,
      durationUs: 26,
      msg: `"${path}" ${VIX_FILES[path].lines.length}L opened in split ${state.s3.activeSplit + 1}/2`,
    });
  }

  function renderAll() {
    renderControls();
    renderTabline();
    renderMobileBar();
    renderWorkspace();
    renderFooterBars();
  }

  /* ── Delegated Click Handling ────────────────────────────────────────── */

  simRoot.addEventListener("click", (e) => {
    const actionEl = e.target.closest("[data-action]");
    if (!actionEl) return;
    const action = actionEl.dataset.action;

    if (action === "select-scenario") {
      const id = Number(actionEl.dataset.scenario);
      state.scenario = id;
      state.mobileDockOpen = false;
      const cmds = {
        1: ['ToggleAgentsPanel', 'Switched to Agent Pairing (<leader>a + PTY + OSC 7501)'],
        2: ['ToggleGit', 'Opened Git Paired Workbench (<leader>g · Continuous Diff + vix review)'],
        3: ['OpenPicker(Files)', 'Opened Binary Splits & <leader>ff Fuzzy File Picker'],
        4: ['OpenPerf', ':perf — 512-sample microsecond latency telemetry'],
        5: ['FocusEditor', 'Interactive Composable Vim Grammar ([count][op][motion|obj])'],
      };
      const [cmd, msg] = cmds[id] || cmds[1];
      dispatchSim({ cmd, durationUs: 18, msg });
      if (id === 3 && state.s3.pickerOpen) {
        requestAnimationFrame(() => {
          const inp = workspaceEl.querySelector(".tui-picker-input");
          if (inp) inp.focus({ preventScroll: true });
        });
      }
      return;
    }

    if (action === "select-theme") {
      const theme = actionEl.dataset.theme;
      state.theme = theme;
      dispatchSim({
        cmd: `ExecuteExCommand("theme ${theme}")`,
        durationUs: 16,
        msg: `:theme ${theme}`,
      });
      return;
    }

    if (action === "toggle-tab-filter") {
      state.tabFilterAgents = !state.tabFilterAgents;
      dispatchSim({
        cmd: `SetTablineFilter(${state.tabFilterAgents ? "Agents" : "All"})`,
        durationUs: 11,
        msg: `:tabs ${state.tabFilterAgents ? "agents" : "all"}`,
      });
      return;
    }

    if (action === "select-tab") {
      const tab = actionEl.dataset.tab;
      state.scenario = 1;
      if (tab === "osc") {
        state.s1.focus = "editor";
        dispatchSim({
          cmd: "SelectBufferByIndex(1)",
          durationUs: 14,
          msg: '"crates/vix-core/src/osc.rs" 26L focused',
        });
      } else {
        state.s1.focus = "pty";
        state.s1.selectedSession = tab;
        dispatchSim({
          cmd: `SelectBufferByIndex(${tab === "claude" ? 2 : tab === "codex" ? 3 : 4})`,
          durationUs: 15,
          msg: `Focused live PTY buffer: ${tab}`,
        });
      }
      return;
    }

    if (action === "toggle-mobile-dock") {
      state.mobileDockOpen = !state.mobileDockOpen;
      renderAll();
      return;
    }

    if (action === "select-session") {
      const session = actionEl.dataset.session;
      state.s1.selectedSession = session;
      state.s1.focus = "pty";
      dispatchSim({
        cmd: `AgentsOpenSelected("${session}")`,
        durationUs: 17,
        msg: `Switched right PTY split to session "${session}"`,
      });
      return;
    }

    if (action === "click-line") {
      const line = Number(actionEl.dataset.line);
      const pane = actionEl.dataset.pane;
      if (pane === "s1-editor") {
        state.s1.focus = "editor";
        state.s1.cursorLine = line;
      } else if (pane === "s3-left") {
        state.s3.activeSplit = 0;
        state.s3.cursors[0] = line;
      } else if (pane === "s3-right") {
        state.s3.activeSplit = 1;
        state.s3.cursors[1] = line;
      } else if (pane === "s4-editor") {
        state.s4.cursorLine = line;
      } else if (pane === "s5-editor") {
        currentGrammarSnap().cursorLine = line;
      }
      dispatchSim({
        cmd: `Move { line: ${line + 1} }`,
        durationUs: 9,
        msg: `Cursor moved to line ${line + 1} (matching brackets highlighted)`,
      });
      return;
    }

    if (action === "focus-pty") {
      if (state.s1.focus !== "pty") {
        state.s1.focus = "pty";
        renderAll();
      }
      return;
    }

    if (action === "toggle-copy-mode") {
      state.s1.focus = "pty";
      state.s1.copyMode = !state.s1.copyMode;
      state.s1.copyVisual = true;
      dispatchSim({
        cmd: "ToggleTerminalViMode",
        durationUs: 18,
        msg: state.s1.copyMode
          ? "-- VI COPY MODE -- frozen alt-screen snapshot · v:visual · ]c:prompt · \"+y:yank"
          : "-- TERMINAL LIVE -- keys forwarded directly to PTY",
      });
      return;
    }

    if (action === "toggle-copy-submode") {
      state.s1.copyVisual = !state.s1.copyVisual;
      dispatchSim({
        cmd: state.s1.copyVisual ? "EnterVisualMode(Block)" : "ExitVisualMode",
        durationUs: 10,
        msg: state.s1.copyVisual ? "-- VISUAL BLOCK (PTY scrollback) --" : "-- NORMAL (PTY scrollback) --",
      });
      return;
    }

    if (action === "jump-prompt-zone") {
      state.s1.focus = "pty";
      state.s1.copyMode = true;
      state.s1.promptZoneIdx = (state.s1.promptZoneIdx + 1) % 3;
      dispatchSim({
        cmd: "JumpPromptZone { next: true }",
        durationUs: 13,
        msg: `Jumped to OSC 133 semantic prompt zone #${state.s1.promptZoneIdx + 1}/3`,
      });
      return;
    }

    if (action === "yank-pty") {
      state.s1.focus = "pty";
      const pty = getPtySessionData(state.s1.selectedSession, state.s1);
      copyText(pty.yankText, `OSC 52 yanked ${state.s1.selectedSession} output`);
      dispatchSim({
        cmd: "ApplyOperator { op: Yank, target: VisualSelection, register: Some('+') }",
        durationUs: 22,
        msg: '3 lines yanked to system clipboard via OSC 52 ("+y)',
      });
      return;
    }

    if (action === "allow-toast") {
      state.s1.claudeAllowed = true;
      state.s1.toastVisible = false;
      state.s1.selectedSession = "claude";
      state.s1.focus = "pty";
      dispatchSim({
        actor: "ACTOR: AGENT · OSC 7501",
        isAgent: true,
        cmd: 'OscEvent::AgentStatus { app: "claude", state: Working, progress: Some(92) }',
        durationUs: 19,
        msg: "Approved claude bash permission → running `cargo test --workspace`",
      });
      return;
    }

    if (action === "dismiss-toast") {
      state.s1.toastVisible = false;
      dispatchSim({
        cmd: "DismissAttentionToast",
        durationUs: 10,
        msg: "Dismissed attention toast (click ⚡ Emit OSC 7501 to test again)",
      });
      return;
    }

    if (action === "retrigger-toast") {
      state.s1.claudeAllowed = false;
      state.s1.toastVisible = true;
      state.s1.selectedSession = "claude";
      dispatchSim({
        actor: "ACTOR: AGENT · OSC 7501",
        isAgent: true,
        cmd: 'OscEvent::AgentStatus { app: "claude", state: Blocked, kind: Permission }',
        durationUs: 18,
        msg: "⚠ claude emitted OSC 7501 permission attention event",
      });
      return;
    }

    if (action === "git-toggle-view") {
      state.s2.view = state.s2.view === "changes" ? "commits" : "changes";
      dispatchSim({
        cmd: "GitToggleView",
        durationUs: 15,
        msg: `Switched Git sidebar to ${state.s2.view === "changes" ? "Working Tree Changes" : "Commit History"}`,
      });
      return;
    }

    if (action === "git-select-commit") {
      const idx = Number(actionEl.dataset.commit);
      state.s2.selectedCommit = idx;
      const c = COMMITS[idx];
      dispatchSim({
        cmd: "GitOpenSelected",
        durationUs: 21,
        msg: `Inspecting commit ${c.hash}: "${c.title}" (${c.stats})`,
      });
      return;
    }

    if (action === "git-select-file") {
      const f = actionEl.dataset.file;
      dispatchSim({
        cmd: "GitJumpFile { next: true }",
        durationUs: 12,
        msg: `Jumped Continuous Diff to ${f}`,
      });
      return;
    }

    if (action === "git-toggle-stage") {
      state.s2.hunkStaged = !state.s2.hunkStaged;
      dispatchSim({
        cmd: state.s2.hunkStaged ? "GitStage" : "GitUnstage",
        durationUs: 29,
        msg: state.s2.hunkStaged
          ? "Staged hunk @@ -84,6 +84,19 @@ in crates/vix-core/src/osc.rs"
          : "Unstaged hunk in crates/vix-core/src/osc.rs",
      });
      return;
    }

    if (action === "git-toggle-resolve") {
      const id = Number(actionEl.dataset.id);
      const target = state.s2.comments.find((c) => c.id === id);
      if (target) {
        target.resolved = !target.resolved;
        dispatchSim({
          cmd: "GitToggleCommentResolved",
          durationUs: 20,
          msg: `Comment #${id} marked ${target.resolved ? "resolved ✓" : "open 💬"} in .git/vix-review.json`,
        });
      }
      return;
    }

    if (action === "git-add-comment") {
      const preset = COMMENT_PRESETS[state.s2.presetIdx % COMMENT_PRESETS.length];
      state.s2.presetIdx += 1;
      const id = state.s2.nextCommentId;
      state.s2.nextCommentId += 1;
      state.s2.comments.push({
        id,
        file: "crates/vix-core/src/osc.rs",
        line: preset.line,
        side: "new",
        author: preset.author,
        body: preset.body,
        resolved: false,
      });
      dispatchSim({
        actor: preset.author === "agent" ? "ACTOR: AGENT · vix review CLI" : "ACTOR: HUMAN · CSI-u",
        isAgent: preset.author === "agent",
        cmd: "GitStartComment",
        durationUs: 25,
        msg: `Added review comment #${id} [${preset.author}] → saved atomically to .git/vix-review.json`,
      });
      return;
    }

    if (action === "copy-review-json") {
      const jsonEl = workspaceEl.querySelector(".tui-review-drawer__json");
      if (jsonEl) copyText(jsonEl.textContent, ".git/vix-review.json copied");
      return;
    }

    if (action === "tree-open") {
      const path = actionEl.dataset.path;
      state.s3.panes[state.s3.activeSplit] = path;
      state.s3.cursors[state.s3.activeSplit] = 0;
      dispatchSim({
        cmd: `OpenFile { path: "${path}", force: false }`,
        durationUs: 21,
        msg: `"${path}" opened in active split ${state.s3.activeSplit + 1}/2`,
      });
      return;
    }

    if (action === "toggle-picker") {
      e.stopPropagation();
      state.s3.pickerOpen = !state.s3.pickerOpen;
      if (state.s3.pickerOpen) state.s3.pickerSel = 0;
      dispatchSim({
        cmd: state.s3.pickerOpen ? "OpenPicker(Files)" : "ClosePicker",
        durationUs: 14,
        msg: state.s3.pickerOpen
          ? "Find Files (<leader>ff) — type to fuzzy match across workspace"
          : "Closed Find Files picker",
      });
      if (state.s3.pickerOpen) {
        requestAnimationFrame(() => {
          const inp = workspaceEl.querySelector(".tui-picker-input");
          if (inp) inp.focus({ preventScroll: true });
        });
      }
      return;
    }

    if (action === "picker-backdrop") {
      if (e.target === actionEl) {
        state.s3.pickerOpen = false;
        dispatchSim({ cmd: "ClosePicker", durationUs: 9, msg: "Closed Find Files picker" });
      }
      return;
    }

    if (action === "picker-choose") {
      e.stopPropagation();
      selectPickerFile(actionEl.dataset.path);
      return;
    }

    if (action === "swap-split") {
      e.stopPropagation();
      state.s3.activeSplit = state.s3.activeSplit === 0 ? 1 : 0;
      dispatchSim({
        cmd: "FocusNextPane",
        durationUs: 10,
        msg: `Focused split ${state.s3.activeSplit + 1}/2 (${state.s3.panes[state.s3.activeSplit]})`,
      });
      return;
    }

    if (action === "focus-split") {
      const idx = Number(actionEl.dataset.split);
      if (state.s3.activeSplit !== idx) {
        state.s3.activeSplit = idx;
        dispatchSim({
          cmd: `FocusPane(${idx === 0 ? "Left" : "Right"})`,
          durationUs: 10,
          msg: `Focused split ${idx + 1}/2 (${state.s3.panes[idx]})`,
        });
      }
      return;
    }

    if (action === "perf-burst") {
      const burstPool = [
        ["Move { dir: Down, count: 1 }", 11],
        ["Move { dir: Up, count: 1 }", 12],
        ["JumpPromptZone { next: true }", 16],
        ["ApplyOperator { op: Yank, target: Line, count: 1 }", 22],
        ["ToggleTerminalViMode", 18],
        ["GitStage", 38],
        ["GitToggleCommentResolved", 24],
        ['OpenPicker(Files)', 19],
        ['PickerPushChar(\'o\')', 14],
        ['ExecuteExCommand("theme tokyo-night")', 29],
      ];
      for (let i = 0; i < 50; i += 1) {
        const [cmd, baseUs] = burstPool[i % burstPool.length];
        const jitter = (i * 7) % 19;
        perf.record(cmd, baseUs + jitter);
      }
      const st = perf.stats();
      state.bus = {
        actor: "ACTOR: BENCH · 50x DISPATCH",
        isAgent: false,
        cmd: `Burst(50 commands) → total=${st.totalDispatches}, p50=${st.dispatchP50}us, p99=${st.dispatchP99}us`,
        durationUs: st.dispatchP50,
        seq: st.totalDispatches,
      };
      state.cmdLineMsg = `Dispatched 50 commands in <1.2ms total · 0 slow frames (>16ms)`;
      renderAll();
      triggerBusFlash();
      return;
    }

    if (action === "perf-toggle-log") {
      state.s4.logEnabled = !state.s4.logEnabled;
      dispatchSim({
        cmd: `SetFlightRecorder(${state.s4.logEnabled ? 'Some("/tmp/vix_telemetry.jsonl")' : "None"})`,
        durationUs: 15,
        msg: state.s4.logEnabled
          ? "Flight Recorder streaming JSONL to /tmp/vix_telemetry.jsonl"
          : "Flight Recorder JSONL log disabled",
      });
      return;
    }

    if (action === "perf-copy") {
      copyText(buildPlainPerfReport(), ":perf telemetry report copied");
      return;
    }

    if (action === "vim-op") {
      applyVimAction(actionEl.dataset.op);
      return;
    }

    if (action === "toggle-welcome") {
      state.s5.showWelcome = !state.s5.showWelcome;
      dispatchSim({
        cmd: state.s5.showWelcome ? "ShowStartupWelcome" : "FocusEditor",
        durationUs: 11,
        msg: state.s5.showWelcome
          ? "Showing authentic Vi eXpress v0.3.0 startup screen"
          : "Returned to interactive Vim grammar buffer",
      });
    }
  });

  /* ── Scoped Keyboard Navigation (Only When Frame Focused & Not in Input) ─ */

  frameEl.addEventListener("keydown", (e) => {
    const tag = e.target && e.target.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || e.metaKey || e.ctrlKey || e.altKey) return;

    if (e.key >= "1" && e.key <= "5") {
      e.preventDefault();
      const id = Number(e.key);
      state.scenario = id;
      dispatchSim({
        cmd: `SwitchScenario(${id})`,
        durationUs: 15,
        msg: `Switched to scenario ${id}: ${SCENARIOS[id - 1].label}`,
      });
      return;
    }

    if (e.key === "j" || e.key === "k") {
      e.preventDefault();
      const delta = e.key === "j" ? 1 : -1;
      if (state.scenario === 1) {
        state.s1.focus = "editor";
        const max = VIX_FILES["crates/vix-core/src/osc.rs"].lines.length - 1;
        state.s1.cursorLine = Math.max(0, Math.min(max, state.s1.cursorLine + delta));
      } else if (state.scenario === 3) {
        const p = state.s3.panes[state.s3.activeSplit];
        const max = VIX_FILES[p].lines.length - 1;
        state.s3.cursors[state.s3.activeSplit] = Math.max(
          0,
          Math.min(max, state.s3.cursors[state.s3.activeSplit] + delta)
        );
      } else if (state.scenario === 4) {
        const max = VIX_FILES["crates/vix-core/src/telemetry.rs"].lines.length - 1;
        state.s4.cursorLine = Math.max(0, Math.min(max, state.s4.cursorLine + delta));
      } else if (state.scenario === 5 && !state.s5.showWelcome) {
        const snap = currentGrammarSnap();
        snap.cursorLine = Math.max(0, Math.min(snap.lines.length - 1, snap.cursorLine + delta));
      }
      dispatchSim({
        cmd: `Move { dir: ${delta > 0 ? "Down" : "Up"}, count: 1 }`,
        durationUs: 10,
      });
    }
  });

  renderAll();
  return { root: host, state, dispatchSim };
}

/* ── Auto-Init on DOMContentLoaded if #vix-simulator-root Exists ───────── */

function autoInitSimulator() {
  const el = document.getElementById("vix-simulator-root");
  if (el) mountSimulator(el);
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", autoInitSimulator);
  } else {
    autoInitSimulator();
  }
}
