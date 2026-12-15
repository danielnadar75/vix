/* ==========================================================================
   vix.run Flagship Landing Page Interactivity
   Powers Installer Tabs, Command Bus Diagram, Vi Copy Mode Toggle,
   OSC Telemetry Inspector, vix review Loop, Chord/Grammar Lab & Theme Preview
   ========================================================================== */

function bindArrowTabs(tabListEl, selector, onActivate) {
  if (!tabListEl) return;
  const tabs = () => Array.from(tabListEl.querySelectorAll(selector));

  tabListEl.addEventListener("keydown", (e) => {
    const list = tabs();
    const idx = list.indexOf(document.activeElement);
    if (idx === -1) return;

    let nextIdx = -1;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (idx + 1) % list.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (idx - 1 + list.length) % list.length;
    } else if (e.key === "Home") {
      nextIdx = 0;
    } else if (e.key === "End") {
      nextIdx = list.length - 1;
    }

    if (nextIdx !== -1) {
      e.preventDefault();
      list[nextIdx].focus();
      onActivate(list[nextIdx]);
    }
  });
}

/* ── 1. Hero Tabbed Installer Widget ───────────────────────────────────── */
function initInstallerWidget() {
  const root = document.querySelector("[data-installer]");
  if (!root) return;

  const MODES = {
    curl: {
      tabId: "inst-tab-curl",
      cmd: "curl -fsSL https://vix.run/install.sh | sh",
      copyLabel: "Quick install command copied",
      noteHtml:
        'Prebuilt SHA-256 verified binary + <code>man vix</code> for macOS &amp; Linux (<code>arm64</code> / <code>x86_64</code>)',
    },
    cargo: {
      tabId: "inst-tab-cargo",
      cmd: "cargo install --git https://github.com/danielnadar75/vix.git vix",
      copyLabel: "Cargo install command copied",
      noteHtml:
        "Builds <code>vix v0.3.0</code> from source with all 11 built-in Tree-sitter grammars (Rust 2024)",
    },
    pure: {
      tabId: "inst-tab-pure",
      cmd: "cargo install --git https://github.com/danielnadar75/vix.git --no-default-features vix",
      copyLabel: "Pure-Rust zero-C install copied",
      noteHtml:
        "Zero C toolchain &amp; zero <code>tree-sitter</code> dependencies — verified in CI via <code>cargo tree</code>",
    },
    update: {
      tabId: "inst-tab-update",
      cmd: "vix --update",
      copyLabel: "vix --update copied",
      noteHtml:
        "Zero-dependency in-place upgrade (<code>vix --update [version]</code>) with SHA-256 verification",
    },
  };

  const tabList = root.querySelector(".installer-tabs");
  const tabs = root.querySelectorAll("[data-install-tab]");
  const panel = root.querySelector("#installer-panel");
  const codeEl = root.querySelector("[data-install-code]");
  const copyBtn = root.querySelector("[data-install-copy]");
  const noteEl = root.querySelector("[data-install-note]");

  function selectTab(btn) {
    const key = btn.dataset.installTab;
    const data = MODES[key];
    if (!data) return;

    tabs.forEach((t) => {
      const active = t === btn;
      t.classList.toggle("is-active", active);
      t.setAttribute("aria-selected", String(active));
    });

    codeEl.textContent = data.cmd;
    copyBtn.setAttribute("data-copy", data.cmd);
    copyBtn.setAttribute("data-copy-label", data.copyLabel);
    noteEl.innerHTML = data.noteHtml;
    if (panel) panel.setAttribute("aria-labelledby", data.tabId);
  }

  tabs.forEach((btn) => btn.addEventListener("click", () => selectTab(btn)));
  bindArrowTabs(tabList, "[data-install-tab]", selectTab);
}

/* ── 2. Section 01: Interactive Command Bus Diagram ────────────────────── */
function initArchitectureBus() {
  const root = document.querySelector("[data-arch-bus]");
  if (!root) return;

  const LANES = {
    human: {
      color: "#64c8ff",
      path: "M 0 46 C 78 46, 82 170, 180 170",
      tag: "DISPATCH PAYLOAD · HUMAN (CSI-U)",
      code: `{
  "lane": "csi_u::KeyEvent",
  "chord": "2\\"adib",
  "command": {
    "OperatorMotion": {
      "count": 2,
      "register": "a",
      "op": "Delete",
      "target": { "TextObject": "InnerParen" }
    }
  }
}`,
    },
    agents: {
      color: "#d977ff",
      path: "M 0 128 C 78 128, 82 170, 180 170",
      tag: "DISPATCH PAYLOAD · AGENT PTY (OSC 7501)",
      code: `{
  "lane": "osc::OscInterceptor",
  "buffer_kind": "Agent",
  "event": {
    "AgentStatus": {
      "state": "Blocked",
      "kind": "Permission",
      "app": "claude",
      "msg": "Allow bash?"
    }
  }
}`,
    },
    review: {
      color: "#bb9af7",
      path: "M 0 212 C 78 212, 82 170, 180 170",
      tag: "SHARED STORE · .git/vix-review.json",
      code: `{
  "cli": "vix review add src/osc.rs:92 ... --author agent",
  "store": ".git/vix-review.json",
  "comment": {
    "id": 2,
    "side": "new",
    "author": "agent",
    "resolved": false
  }
}`,
    },
    daemon: {
      color: "#ffc800",
      path: "M 0 294 C 78 294, 82 170, 180 170",
      tag: "HORIZON M10 · UNIX SOCKET / MCP",
      code: `{
  "transport": "unix:///tmp/vix-1000/default.sock",
  "client": "vix ctl / mcp",
  "command": {
    "OpenSplit": {
      "axis": "Vertical",
      "file": "crates/vix-core/src/osc.rs",
      "line": 92
    }
  }
}`,
    },
  };

  const laneList = root.querySelector(".arch-lanes");
  const buttons = root.querySelectorAll("[data-bus-lane]");
  const activeWire = root.querySelector("[data-wire-active]");
  const dot = root.querySelector("[data-wire-dot]");
  const motion = root.querySelector("[data-wire-motion]");
  const tagEl = root.querySelector("[data-bus-packet-tag]");
  const codeEl = root.querySelector("[data-bus-packet-code]");

  function activateLane(btn) {
    const key = btn.dataset.busLane;
    const cfg = LANES[key];
    if (!cfg) return;

    buttons.forEach((b) => {
      const isSelected = b === btn;
      b.classList.toggle("is-active", isSelected);
      b.setAttribute("aria-selected", String(isSelected));
    });

    if (activeWire) {
      activeWire.setAttribute("d", cfg.path);
      activeWire.style.stroke = cfg.color;
    }
    if (dot) {
      dot.style.fill = cfg.color;
    }
    if (motion) {
      motion.setAttribute("path", cfg.path);
    }
    if (tagEl) {
      tagEl.textContent = cfg.tag;
      tagEl.style.color = cfg.color;
    }
    if (codeEl) {
      codeEl.textContent = cfg.code;
    }
  }

  buttons.forEach((btn) => btn.addEventListener("click", () => activateLane(btn)));
  bindArrowTabs(laneList, "[data-bus-lane]", activateLane);
}

/* ── 3. Section 02A: Vi Copy Mode vs Live PTY Toggle ───────────────────── */
function initCopyModeDemo() {
  const root = document.querySelector("[data-copy-mode-demo]");
  if (!root) return;

  const btns = root.querySelectorAll("[data-cm-state]");
  const copyView = root.querySelector('[data-cm-view="copy"]');
  const liveView = root.querySelector('[data-cm-view="live"]');
  const pill = root.querySelector("[data-cm-pill]");
  const msg = root.querySelector("[data-cm-msg]");
  const pos = root.querySelector("[data-cm-pos]");

  btns.forEach((btn) => {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.cmState;
      const isCopy = mode === "copy";

      btns.forEach((b) => {
        const active = b === btn;
        b.classList.toggle("is-active", active);
        b.setAttribute("aria-pressed", String(active));
      });

      copyView.hidden = !isCopy;
      liveView.hidden = isCopy;

      if (isCopy) {
        pill.textContent = "COPY · ALT SCREEN · i:live";
        pill.className = "tui-status-pill tui-status-pill--copy";
        msg.textContent = '3 lines selected (V-LINE) · "+y → OSC 52';
        pos.textContent = "/OscInterceptor [1/1] · 6:43";
      } else {
        pill.textContent = "TERMINAL";
        pill.className = "tui-status-pill tui-status-pill--live";
        msg.textContent = "agent:claude · Working 68% (Ctrl+Space: Vi Copy Mode)";
        pos.textContent = "pty · sgr-1006 · live";
      }
    });
  });
}

/* ── 4. Section 02B: Interactive OSC Telemetry Inspector ───────────────── */
function initOscInspector() {
  const root = document.querySelector("[data-osc-inspector]");
  if (!root) return;

  const PROTOCOLS = {
    "7501": {
      spec: "Structured Agent Status",
      raw: "\\x1b]7501;state=blocked:kind=permission:app=claude:title=claude:msg=QWxsb3cgYmFzaD8=\\x07",
      event: "OscEvent::AgentStatus",
      toastMuted: false,
      toastText: "claude: Allow bash?",
      highlightRow: "blocked",
      blockedMeta: 'permission · "Allow bash?"',
      explain:
        'Urgency-sorted <code>&lt;leader&gt;a</code> sidebar ranks <code>Blocked → Error → Working → Done → Idle</code>; background transitions trigger a non-blocking top-right toast.',
    },
    "9-4": {
      spec: "Progress Telemetry",
      raw: "\\x1b]9;4;1;42\\x07",
      event: "OscEvent::Progress { Normal, Some(42) }",
      toastMuted: true,
      toastText: "No interruption — silent progress update",
      highlightRow: "working",
      blockedMeta: 'permission · "Allow bash?"',
      explain:
        "<code>OSC 9;4;state;pct</code> renders live progress percentages on <code>Working</code> sessions in <code>&lt;leader&gt;a</code> across Normal, Error, Indeterminate, and Paused states.",
    },
    "133": {
      spec: "Semantic Shell Prompts",
      raw: "\\x1b]133;A\\x07 … \\x1b]133;C\\x07 … \\x1b]133;D;0\\x07",
      event: "OscEvent::PromptZone(CommandEnd { exit_code: Some(0) })",
      toastMuted: true,
      toastText: "Prompt zone indexed for ]c / [c",
      highlightRow: "done",
      blockedMeta: 'permission · "Allow bash?"',
      explain:
        "Indexes FinalTerm prompt boundaries (<code>133;A</code>..<code>133;D;exit</code>) so <kbd>]c</kbd> and <kbd>[c</kbd> jump cleanly between command outputs inside Vi Copy Mode.",
    },
    notify: {
      spec: "Desktop / TUI Notifications",
      raw: "\\x1b]777;notify;claude;Allow bash?\\x07   (also OSC 9 & Kitty OSC 99)",
      event: "OscEvent::Notification",
      toastMuted: false,
      toastText: "claude: Allow bash?",
      highlightRow: "blocked",
      blockedMeta: 'notification · "Allow bash?"',
      explain:
        "Intercepts <code>OSC 9</code>, Kitty <code>OSC 99</code>, and <code>OSC 777;notify</code> from background panes into a floating top-right toast with a <code>&lt;leader&gt;a</code> jump hint.",
    },
    "7": {
      spec: "Live Working Directory",
      raw: "\\x1b]7;file://macbook/Users/dev/vix\\x07",
      event: 'OscEvent::Cwd("/Users/dev/vix")',
      toastMuted: true,
      toastText: "Session CWD synced to ~/dev/vix",
      highlightRow: "done",
      blockedMeta: 'permission · "Allow bash?"',
      explain:
        "Percent-decodes <code>file://host/path</code> directory announcements as shells <code>cd</code>, keeping session labels and split context accurate.",
    },
  };

  const pillList = root.querySelector(".osc-pills");
  const pills = root.querySelectorAll("[data-osc-tab]");
  const specEl = root.querySelector("[data-osc-spec]");
  const rawEl = root.querySelector("[data-osc-raw]");
  const eventEl = root.querySelector("[data-osc-event]");
  const toastEl = root.querySelector("[data-osc-toast]");
  const toastTextEl = root.querySelector("[data-osc-toast-text]");
  const rows = root.querySelectorAll("[data-osc-row]");
  const blockedMetaEl = root.querySelector("[data-osc-row-meta]");
  const explainEl = root.querySelector("[data-osc-explain]");

  function selectOsc(btn) {
    const data = PROTOCOLS[btn.dataset.oscTab];
    if (!data) return;

    pills.forEach((p) => {
      const active = p === btn;
      p.classList.toggle("is-active", active);
      p.setAttribute("aria-selected", String(active));
    });

    specEl.textContent = data.spec;
    rawEl.textContent = data.raw;
    eventEl.textContent = data.event;
    toastEl.classList.toggle("is-muted", data.toastMuted);
    toastTextEl.textContent = data.toastText;
    blockedMetaEl.textContent = data.blockedMeta;
    explainEl.innerHTML = data.explain;

    rows.forEach((r) => {
      r.classList.toggle("is-highlighted", r.dataset.oscRow === data.highlightRow);
    });
  }

  pills.forEach((btn) => btn.addEventListener("click", () => selectOsc(btn)));
  bindArrowTabs(pillList, "[data-osc-tab]", selectOsc);
}

/* ── 5. Section 03: Synchronized Git Diff + vix review CLI Loop ────────── */
function initReviewWalkthrough() {
  const root = document.querySelector("[data-review-demo]");
  if (!root) return;

  const STEPS = {
    inspect: {
      title: "Agent queries open review comments as structured JSON",
      copyCmd: "vix review list --json",
      summary: "1 open · 0 resolved",
      showReply: false,
      resolved1: false,
      termOutput: `$ vix review list --json
[
  {
    "id": 1,
    "file": "crates/vix-core/src/osc.rs",
    "line": 92,
    "side": "new",
    "line_text": "        return None; // unpadded 2/3-byte tail valid",
    "author": "human",
    "body": "Verify 2-byte and 3-byte unpadded URL-safe base64 tails reject non-zero trailing pad bits, and add a regression test.",
    "resolved": false,
    "created_at": 1739642108
  }
]`,
    },
    reply: {
      title: "Agent patches code & attaches an inline reply to .git/vix-review.json",
      copyCmd:
        'vix review add crates/vix-core/src/osc.rs:92 "Added strict trailing-bit check + unit test." --side new --author agent',
      summary: "2 open · 0 resolved",
      showReply: true,
      resolved1: false,
      termOutput: `$ vix review add crates/vix-core/src/osc.rs:92 \\
  "Added strict trailing-bit check on 2/3-byte remainders + decode_base64_standard_url_safe_and_unpadded test." \\
  --side new --author agent

$ vix review list
#1 [open] crates/vix-core/src/osc.rs:92 (new) [human] — Verify 2-byte and 3-byte unpadded URL-safe base64 tails reject non-zero trailing pad bits, and add a regression test.
#2 [open] crates/vix-core/src/osc.rs:92 (new) [agent] — Added strict trailing-bit check on 2/3-byte remainders + decode_base64_standard_url_safe_and_unpadded test.`,
    },
    resolve: {
      title: "Resolve addressed threads from CLI or toggle with t in <leader>g",
      copyCmd: "vix review resolve 1",
      summary: "1 open · 1 resolved",
      showReply: true,
      resolved1: true,
      termOutput: `$ vix review resolve 1
Comment #1 resolved

$ vix review path
/Users/dev/vix/.git/vix-review.json

# Optional cleanup once verified in <leader>g:
$ vix review clear --resolved
Removed 1 comments`,
    },
  };

  const stepList = root.querySelector(".review-steps");
  const stepBtns = root.querySelectorAll("[data-review-step]");
  const cliTitle = root.querySelector("[data-review-cli-title]");
  const cliCopy = root.querySelector("[data-review-copy]");
  const cliOut = root.querySelector("[data-review-cli-output]");
  const bubble1 = root.querySelector("[data-review-bubble-1]");
  const b1Icon = root.querySelector("[data-review-b1-icon]");
  const b1State = root.querySelector("[data-review-b1-state]");
  const bubble2 = root.querySelector("[data-review-bubble-2]");
  const summary = root.querySelector("[data-review-summary]");

  function activateStep(btn) {
    const data = STEPS[btn.dataset.reviewStep];
    if (!data) return;

    stepBtns.forEach((b) => {
      const active = b === btn;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-selected", String(active));
    });

    cliTitle.textContent = data.title;
    cliCopy.setAttribute("data-copy", data.copyCmd);
    cliOut.textContent = data.termOutput;
    summary.textContent = data.summary;

    bubble2.hidden = !data.showReply;
    bubble1.classList.toggle("is-resolved", data.resolved1);
    b1Icon.textContent = data.resolved1 ? "✓" : "💬";
    b1State.textContent = data.resolved1 ? "[resolved]" : "[open]";
  }

  stepBtns.forEach((btn) => btn.addEventListener("click", () => activateStep(btn)));
  bindArrowTabs(stepList, "[data-review-step]", activateStep);
}

/* ── 6. Section 04A: Composable Vim Chord Lab ──────────────────────────── */
function initChordLab() {
  const root = document.querySelector("[data-chord-lab]");
  if (!root) return;

  const CHORDS = [
    {
      slots: [
        ["COUNT", "2"],
        ["REGISTER", '"a'],
        ["OPERATOR", "d (Delete)"],
        ["TEXT OBJECT", "ib (Inner ())"],
      ],
      summary:
        'Deletes across two nested parenthesized blocks into named register <code>"a</code>; repeatable anywhere with <code>.</code> and byte-exact across <code>u</code> / <code>Ctrl+r</code>.',
    },
    {
      slots: [
        ["VISUAL MODE", "Ctrl+v (Block)"],
        ["MOTION", "3j (4 rows)"],
        ["BLOCK INSERT", "I (Prepend col)"],
        ["COMMIT", '"// " + Esc'],
      ],
      summary:
        "Selects a 4-line rectangular column block and prepends <code>// </code> across every selected row atomically as a single invertible <code>Transaction</code>.",
    },
    {
      slots: [
        ["COUNT", "1 (implicit)"],
        ["REGISTER", '"+ (OSC 52)'],
        ["OPERATOR", "y (Yank)"],
        ["TEXT OBJECT", "i{ (Inner {})"],
      ],
      summary:
        "Yanks the inner brace body directly to your local host clipboard over native Ghostty/Kitty <code>OSC 52</code> — even inside remote SSH sessions.",
    },
    {
      slots: [
        ["KITTY CSI-U", "\\x1b[105;5u"],
        ["DECODED KEY", "Ctrl+i"],
        ["LEGACY ASCII", "0x09 (Tab) — bypassed"],
        ["ACTION", "JumpList::Forward"],
      ],
      summary:
        "Ghostty and Kitty encode <code>Ctrl+i</code> via <code>CSI u</code> so jumping forward in your jump list never collides with <code>Tab</code> bindings.",
    },
  ];

  const pillList = root.querySelector(".chord-pills");
  const pills = root.querySelectorAll("[data-chord]");
  const slotsEl = root.querySelector("[data-chord-slots]");
  const summaryEl = root.querySelector("[data-chord-summary]");

  function selectChord(btn) {
    const item = CHORDS[Number(btn.dataset.chord)];
    if (!item) return;

    pills.forEach((p) => {
      const active = p === btn;
      p.classList.toggle("is-active", active);
      p.setAttribute("aria-selected", String(active));
    });

    slotsEl.innerHTML = item.slots
      .map(
        ([k, v]) => `
        <div class="chord-slot">
          <span class="chord-slot__k">${k}</span>
          <code class="chord-slot__v">${v}</code>
        </div>`
      )
      .join("");
    summaryEl.innerHTML = item.summary;
  }

  pills.forEach((btn) => btn.addEventListener("click", () => selectChord(btn)));
  bindArrowTabs(pillList, "[data-chord]", selectChord);
}

/* ── 7. Section 04B: 11 Tree-Sitter Languages Lab ──────────────────────── */
function initLanguageLab() {
  const root = document.querySelector("[data-lang-lab]");
  if (!root) return;

  const LANGS = {
    rust: {
      detect: 'Detected via <code>.rs</code> · Override anytime with <code>:lang</code> / <code>:ft</code>',
      snippet: `<span class="kw">pub fn</span> <span class="fn">sync_viewport</span>(cursor: &amp;<span class="kw">mut</span> <span class="ty">QueryCursor</span>, range: <span class="ty">Range</span>&lt;<span class="ty">usize</span>&gt;) {
    cursor.<span class="fn">set_byte_range</span>(range); <span class="cm">// O(viewport), never whole-file</span>
}`,
    },
    ts: {
      detect: 'Detected via <code>.ts</code>, <code>.tsx</code>, <code>.mts</code>, <code>.cts</code>',
      snippet: `<span class="kw">export interface</span> <span class="ty">OscStatusPayload</span> {
  <span class="pr">readonly</span> state: <span class="str">"blocked"</span> | <span class="str">"working"</span> | <span class="str">"done"</span>;
  <span class="pr">readonly</span> progress?: <span class="ty">number</span>;
}`,
    },
    js: {
      detect: 'Detected via <code>.js</code>, <code>.jsx</code>, <code>.mjs</code>, <code>.cjs</code>',
      snippet: `<span class="kw">export function</span> <span class="fn">emitOsc7501</span>(state, msg) {
  process.stdout.<span class="fn">write</span>(<span class="str">\`\\x1b]7501;state=\${state}:msg=\${msg}\\x07\`</span>);
}`,
    },
    go: {
      detect: 'Detected via <code>.go</code>',
      snippet: `<span class="kw">func</span> <span class="fn">Dispatch</span>(state *<span class="ty">AppState</span>, cmd <span class="ty">Command</span>) <span class="ty">error</span> {
    <span class="kw">return</span> state.<span class="fn">Apply</span>(cmd) <span class="cm">// deterministic transition</span>
}`,
    },
    python: {
      detect: 'Detected via <code>.py</code>, <code>.pyi</code>, <code>.pyw</code> &amp; <code>#!/usr/bin/env python*</code> shebangs',
      snippet: `<span class="cm">#!/usr/bin/env python3</span>
<span class="kw">def</span> <span class="fn">open_reviews</span>(comments: <span class="ty">list</span>[<span class="ty">dict</span>]) -&gt; <span class="ty">list</span>[<span class="ty">dict</span>]:
    <span class="kw">return</span> [c <span class="kw">for</span> c <span class="kw">in</span> comments <span class="kw">if not</span> c[<span class="str">"resolved"</span>]]`,
    },
    c: {
      detect: 'Detected via <code>.c</code>, <code>.h</code>',
      snippet: `<span class="kw">int</span> <span class="fn">pty_resize_winsize</span>(<span class="kw">int</span> fd, <span class="ty">uint16_t</span> rows, <span class="ty">uint16_t</span> cols) {
    <span class="kw">struct</span> <span class="ty">winsize</span> ws = { .ws_row = rows, .ws_col = cols };
    <span class="kw">return</span> <span class="fn">ioctl</span>(fd, TIOCSWINSZ, &amp;ws);
}`,
    },
    bash: {
      detect: 'Detected via <code>.sh</code>, <code>.bash</code>, <code>.zsh</code>, dotfiles &amp; <code>#!/bin/sh</code> shebangs',
      snippet: `<span class="cm">#!/bin/sh</span>
<span class="kw">set</span> -eu
printf <span class="str">'%s\\n'</span> <span class="str">"$EXPECTED"</span> | <span class="fn">sha256sum</span> -c -`,
    },
    toml: {
      detect: 'Detected via <code>.toml</code>, <code>~/.vixrc</code> &amp; <code>vixrc.example</code>',
      snippet: `<span class="pr">leader</span> = <span class="str">" "</span>
<span class="pr">relative_number</span> = <span class="num">true</span>
<span class="pr">theme</span> = <span class="str">"tokyo-night"</span> <span class="cm"># Ctrl+s saves atomically</span>`,
    },
    json: {
      detect: 'Detected via <code>.json</code>, <code>.jsonc</code> (including <code>.git/vix-review.json</code>)',
      snippet: `{
  <span class="pr">"version"</span>: <span class="num">1</span>,
  <span class="pr">"next_id"</span>: <span class="num">2</span>,
  <span class="pr">"comments"</span>: [{ <span class="pr">"id"</span>: <span class="num">1</span>, <span class="pr">"side"</span>: <span class="str">"new"</span>, <span class="pr">"resolved"</span>: <span class="num">false</span> }]
}`,
    },
    yaml: {
      detect: 'Detected via <code>.yaml</code>, <code>.yml</code>',
      snippet: `<span class="pr">check_no_c_deps</span>:
  <span class="pr">run</span>: <span class="str">cargo test -p vix --no-default-features --locked</span>
  <span class="pr">timeout-minutes</span>: <span class="num">10</span>`,
    },
    md: {
      detect: 'Detected via <code>.md</code>, <code>.markdown</code>',
      snippet: `<span class="kw">## v0.3.0 — Agent &amp; Terminal PTY Workbench</span>
- Hit <span class="str">\`Ctrl+Space\`</span> for **24-bit colored Vi Copy Mode**.
- Run <span class="str">\`vix review list --json\`</span> from any agent shell.`,
    },
  };

  const chipList = root.querySelector(".lang-grid");
  const chips = root.querySelectorAll("[data-lang]");
  const detectEl = root.querySelector("[data-lang-detect]");
  const snippetEl = root.querySelector("[data-lang-snippet]");

  function selectLang(btn) {
    const data = LANGS[btn.dataset.lang];
    if (!data) return;

    chips.forEach((c) => {
      const active = c === btn;
      c.classList.toggle("is-active", active);
      c.setAttribute("aria-selected", String(active));
    });

    detectEl.innerHTML = data.detect;
    snippetEl.innerHTML = data.snippet;
  }

  chips.forEach((btn) => btn.addEventListener("click", () => selectLang(btn)));
  bindArrowTabs(chipList, "[data-lang]", selectLang);
}

/* ── 8. Section 04C: ~/.vixrc Live Theme Switcher ──────────────────────── */
function initVixrcThemeSwitcher() {
  const root = document.querySelector("[data-vixrc-demo]");
  if (!root) return;

  const group = root.querySelector(".theme-swatches");
  const swatches = root.querySelectorAll("[data-theme-pick]");
  const themeValEl = root.querySelector("[data-vixrc-theme-val]");
  const statusEl = root.querySelector("[data-vixrc-theme-status]");

  function pickTheme(btn) {
    const theme = btn.dataset.themePick;
    if (!theme) return;

    root.setAttribute("data-vix-theme", theme);
    swatches.forEach((s) => {
      const active = s === btn;
      s.classList.toggle("is-active", active);
      s.setAttribute("aria-checked", String(active));
    });

    themeValEl.textContent = `"${theme}"`;
    statusEl.textContent = `theme: ${theme} · toml`;
  }

  swatches.forEach((btn) => btn.addEventListener("click", () => pickTheme(btn)));
  bindArrowTabs(group, "[data-theme-pick]", pickTheme);
}

/* ── 9. Subtle Navigation Scroll-Spy for Hash Sections ─────────────────── */
function initNavScrollSpy() {
  const navLinks = Array.from(document.querySelectorAll(".site-nav__links .site-nav__link"));
  if (!navLinks.length || !("IntersectionObserver" in window)) return;

  const linkByHash = new Map();
  let overviewLink = null;

  for (const link of navLinks) {
    const href = link.getAttribute("href") || "";
    if (href === "index.html") {
      overviewLink = link;
    } else if (href.startsWith("#")) {
      linkByHash.set(href.slice(1), link);
    }
  }

  const trackedIds = ["agents", "git-review", "craft"];
  const sections = trackedIds.map((id) => document.getElementById(id)).filter(Boolean);
  if (!sections.length) return;

  function setActive(targetLink) {
    if (!targetLink) return;
    navLinks.forEach((l) => l.classList.toggle("is-active", l === targetLink));
  }

  const io = new IntersectionObserver(
    (entries) => {
      if (window.scrollY < 420) {
        setActive(overviewLink);
        return;
      }
      for (const entry of entries) {
        if (entry.isIntersecting) {
          const match = linkByHash.get(entry.target.id);
          if (match) setActive(match);
        }
      }
    },
    { rootMargin: "-25% 0px -55% 0px", threshold: 0 }
  );

  sections.forEach((sec) => io.observe(sec));
  window.addEventListener(
    "scroll",
    () => {
      if (window.scrollY < 320) setActive(overviewLink);
    },
    { passive: true }
  );
}

document.addEventListener("DOMContentLoaded", () => {
  initInstallerWidget();
  initArchitectureBus();
  initCopyModeDemo();
  initOscInspector();
  initReviewWalkthrough();
  initChordLab();
  initLanguageLab();
  initVixrcThemeSwitcher();
  initNavScrollSpy();
});
